//! Local loopback network router for Bam.
//!
//! Two listeners on 127.0.0.1 (random ports):
//! * a SOCKS5 proxy used by CEF (`--proxy-server=socks5://...`);
//! * an HTTP CONNECT/forward proxy used by Bam's own Rust HTTP clients
//!   (favicons, filter lists, extension downloads) so they never bypass the
//!   active DNS mode via WinHTTP's automatic proxy.
//!
//! Destination hostnames are resolved by [`super::doh::DohResolver`] (DoH when
//! enabled, otherwise system DNS), or passed as-is when the target is an IP
//! literal.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::Duration;

use bam_core::settings::NetworkSettings;
use bam_ipc::NetworkStatus;

use super::doh::DohResolver;

const MAX_CONNECTIONS: usize = 512;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

struct Router {
    config: RwLock<NetworkSettings>,
    resolver: DohResolver,
    socks_port: u16,
    http_port: u16,
    active: AtomicUsize,
    /// Shutdown handles for live tunnels, so toggling Tor can drop every
    /// established connection instead of letting it leak around the exit node.
    tunnels: Mutex<HashMap<u64, (TcpStream, TcpStream)>>,
    next_tunnel: AtomicU64,
}

static ROUTER: OnceLock<Arc<Router>> = OnceLock::new();

/// Starts the local SOCKS5 + HTTP proxy listeners. Idempotent: returns the
/// existing ports if already running.
pub fn start(initial: NetworkSettings) -> Result<(u16, u16), String> {
    if let Some(router) = ROUTER.get() {
        return Ok((router.socks_port, router.http_port));
    }
    let socks_listener = TcpListener::bind(("127.0.0.1", 0)).map_err(|err| format!("socks bind: {err}"))?;
    let http_listener = TcpListener::bind(("127.0.0.1", 0)).map_err(|err| format!("http proxy bind: {err}"))?;
    let socks_port = socks_listener
        .local_addr()
        .map_err(|err| format!("socks addr: {err}"))?
        .port();
    let http_port = http_listener
        .local_addr()
        .map_err(|err| format!("http proxy addr: {err}"))?
        .port();
    let router = Arc::new(Router {
        config: RwLock::new(initial.sanitized()),
        resolver: DohResolver::new(),
        socks_port,
        http_port,
        active: AtomicUsize::new(0),
        tunnels: Mutex::new(HashMap::new()),
        next_tunnel: AtomicU64::new(1),
    });
    let socks_router = Arc::clone(&router);
    std::thread::Builder::new()
        .name("bam-socks5".into())
        .spawn(move || accept_loop(socks_listener, socks_router, handle_socks))
        .map_err(|err| format!("socks thread: {err}"))?;
    let http_router = Arc::clone(&router);
    std::thread::Builder::new()
        .name("bam-http-proxy".into())
        .spawn(move || accept_loop(http_listener, http_router, handle_http))
        .map_err(|err| format!("http proxy thread: {err}"))?;
    let _ = ROUTER.set(router);
    Ok((socks_port, http_port))
}

/// `(socks5_port, http_proxy_port)` if the router is running.
pub fn ports() -> Option<(u16, u16)> {
    ROUTER.get().map(|r| (r.socks_port, r.http_port))
}

/// HTTP proxy URL for WinHTTP (`http://127.0.0.1:<port>`).
pub fn http_proxy_url() -> Option<String> {
    ROUTER.get().map(|r| format!("http://127.0.0.1:{}", r.http_port))
}

pub fn current_config() -> NetworkSettings {
    ROUTER
        .get()
        .and_then(|r| r.config.read().ok().map(|cfg| cfg.clone()))
        .unwrap_or_default()
}

/// Applies new network settings live and drops cached DNS records. When Tor
/// mode is switched, all established tunnels are closed so keep-alive sockets
/// cannot keep bypassing (or using) Tor.
pub fn update_config(config: NetworkSettings) {
    let sanitized = config.sanitized();
    if let Some(router) = ROUTER.get() {
        let tor_changed = router
            .config
            .read()
            .map(|guard| guard.tor_enabled != sanitized.tor_enabled)
            .unwrap_or(false);
        if let Ok(mut guard) = router.config.write() {
            *guard = sanitized;
        }
        router.resolver.clear_cache();
        if tor_changed {
            close_all_tunnels(router);
        }
    }
}

fn close_all_tunnels(router: &Router) {
    let entries: Vec<(TcpStream, TcpStream)> = match router.tunnels.lock() {
        Ok(mut guard) => guard.drain().map(|(_, pair)| pair).collect(),
        Err(_) => Vec::new(),
    };
    for (a, b) in entries {
        let _ = a.shutdown(Shutdown::Both);
        let _ = b.shutdown(Shutdown::Both);
    }
}

/// Live status for the UI.
pub fn status(config: &NetworkSettings) -> NetworkStatus {
    let (mode, detail, queries, fallbacks) = match ROUTER.get() {
        Some(router) => router.resolver.status(config),
        None => {
            if config.doh_enabled {
                ("error".into(), "network router not running".into(), 0, 0)
            } else {
                ("system".into(), String::new(), 0, 0)
            }
        }
    };
    let (tor_state, tor_progress, tor_detail) = super::tor::status();
    NetworkStatus {
        mode,
        provider: config.doh_provider.id().to_string(),
        detail,
        queries,
        fallbacks,
        tor_state,
        tor_progress,
        tor_detail,
    }
}

/// Resolves through the active resolver (used by SSRF policy checks in the
/// Rust HTTP helpers). Returns `None` if the router is not running.
pub fn resolve_host(host: &str) -> Option<Result<Vec<IpAddr>, String>> {
    let router = ROUTER.get()?;
    let cfg = router.config.read().ok()?.clone();
    Some(router.resolver.resolve(host, &cfg))
}

fn accept_loop<F>(listener: TcpListener, router: Arc<Router>, handler: F)
where
    F: Fn(Arc<Router>, TcpStream) + Send + Sync + 'static,
{
    let handler = Arc::new(handler);
    for incoming in listener.incoming() {
        let Ok(stream) = incoming else {
            continue;
        };
        if router.active.fetch_add(1, Ordering::SeqCst) >= MAX_CONNECTIONS {
            router.active.fetch_sub(1, Ordering::SeqCst);
            drop(stream);
            continue;
        }
        let r = Arc::clone(&router);
        let h = Arc::clone(&handler);
        let spawned = std::thread::Builder::new()
            .name("bam-proxy-conn".into())
            .spawn(move || {
                struct Guard(Arc<Router>);
                impl Drop for Guard {
                    fn drop(&mut self) {
                        self.0.active.fetch_sub(1, Ordering::SeqCst);
                    }
                }
                let _guard = Guard(r.clone());
                h(r, stream);
            });
        if spawned.is_err() {
            router.active.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

/// Opens a TCP tunnel through a local SOCKS5 proxy (the bundled Tor helper).
/// Destination hostnames are sent to the proxy as-is (`ATYP=3`) so no local
/// DNS lookup is made for the target.
fn connect_via_socks5(proxy_port: u16, host: &str, port: u16) -> Result<TcpStream, String> {
    let proxy_addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), proxy_port);
    let mut stream = TcpStream::connect_timeout(&proxy_addr, CONNECT_TIMEOUT)
        .map_err(|err| format!("tor socks connect: {err}"))?;
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(CONNECT_TIMEOUT));
    let _ = stream.set_write_timeout(Some(CONNECT_TIMEOUT));

    // Greeting: SOCKS5, one method, "no authentication".
    stream
        .write_all(&[5, 1, 0])
        .map_err(|err| format!("tor socks greeting: {err}"))?;
    let mut reply = [0u8; 2];
    stream
        .read_exact(&mut reply)
        .map_err(|err| format!("tor socks greeting reply: {err}"))?;
    if reply[0] != 5 || reply[1] != 0 {
        return Err(format!("tor socks rejected auth method: {}", reply[1]));
    }

    // CONNECT request.
    let trimmed = host.trim().trim_start_matches('[').trim_end_matches(']');
    let mut req = vec![5u8, 1, 0];
    if let Ok(ip) = trimmed.parse::<IpAddr>() {
        match ip {
            IpAddr::V4(v4) => {
                req.push(1);
                req.extend_from_slice(&v4.octets());
            }
            IpAddr::V6(v6) => {
                req.push(4);
                req.extend_from_slice(&v6.octets());
            }
        }
    } else {
        if trimmed.is_empty() || trimmed.len() > 255 {
            return Err("invalid destination host for Tor".into());
        }
        req.push(3);
        req.push(trimmed.len() as u8);
        req.extend_from_slice(trimmed.as_bytes());
    }
    req.extend_from_slice(&port.to_be_bytes());
    stream
        .write_all(&req)
        .map_err(|err| format!("tor socks request: {err}"))?;

    let mut head = [0u8; 4];
    stream
        .read_exact(&mut head)
        .map_err(|err| format!("tor socks reply: {err}"))?;
    if head[0] != 5 || head[1] != 0 {
        return Err(format!("tor socks connect failed (code {})", head[1]));
    }
    let addr_len = match head[3] {
        1 => 4,
        4 => 16,
        3 => {
            let mut len = [0u8; 1];
            stream
                .read_exact(&mut len)
                .map_err(|err| format!("tor socks bound addr: {err}"))?;
            len[0] as usize
        }
        other => return Err(format!("tor socks bad address type {other}")),
    };
    let mut skip = vec![0u8; addr_len + 2];
    stream
        .read_exact(&mut skip)
        .map_err(|err| format!("tor socks bound endpoint: {err}"))?;
    let _ = stream.set_read_timeout(None);
    let _ = stream.set_write_timeout(None);
    Ok(stream)
}

fn connect_target(router: &Router, host: &str, port: u16) -> Result<TcpStream, String> {
    let cfg = router
        .config
        .read()
        .map(|c| c.clone())
        .unwrap_or_default();
    if cfg.tor_enabled {
        // Kill switch: never fall back to a direct connection while Tor mode
        // is enabled; fail closed if the helper is not running.
        let Some(proxy_port) = super::tor::socks_port() else {
            return Err("Tor is not ready (kill switch active)".into());
        };
        return connect_via_socks5(proxy_port, host, port);
    }
    let ips: Vec<IpAddr> = if let Ok(ip) = host
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .parse::<IpAddr>()
    {
        vec![ip]
    } else {
        router.resolver.resolve(host, &cfg)?
    };
    let mut last_err = String::from("no addresses");
    for ip in ips {
        let addr = SocketAddr::new(ip, port);
        match TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT) {
            Ok(stream) => {
                let _ = stream.set_nodelay(true);
                return Ok(stream);
            }
            Err(err) => last_err = err.to_string(),
        }
    }
    Err(last_err)
}

fn tunnel(router: &Router, a: TcpStream, b: TcpStream) {
    let _ = a.set_read_timeout(None);
    let _ = b.set_read_timeout(None);
    let (a_read, a_write) = match (a.try_clone(), a.try_clone()) {
        (Ok(r), Ok(w)) => (r, w),
        _ => return,
    };
    let (b_read, b_write) = match (b.try_clone(), b.try_clone()) {
        (Ok(r), Ok(w)) => (r, w),
        _ => return,
    };
    let id = router.next_tunnel.fetch_add(1, Ordering::SeqCst);
    if let (Ok(reg_a), Ok(reg_b)) = (a.try_clone(), b.try_clone()) {
        if let Ok(mut guard) = router.tunnels.lock() {
            guard.insert(id, (reg_a, reg_b));
        }
    }
    let forward = std::thread::Builder::new()
        .name("bam-proxy-fwd".into())
        .spawn(move || {
            let mut r = &a_read;
            let mut w = &b_write;
            let _ = std::io::copy(&mut r, &mut w);
            let _ = b_write.shutdown(Shutdown::Write);
        });
    let mut r = &b_read;
    let mut w = &a_write;
    let _ = std::io::copy(&mut r, &mut w);
    let _ = a_write.shutdown(Shutdown::Write);
    if let Ok(handle) = forward {
        let _ = handle.join();
    }
    if let Ok(mut guard) = router.tunnels.lock() {
        guard.remove(&id);
    }
}

fn socks_reply(stream: &mut TcpStream, code: u8) {
    let _ = stream.write_all(&[5, code, 0, 1, 0, 0, 0, 0, 0, 0]);
}

fn handle_socks(router: Arc<Router>, mut stream: TcpStream) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(20)));
    let mut head = [0u8; 2];
    if stream.read_exact(&mut head).is_err() || head[0] != 5 {
        return;
    }
    let mut methods = vec![0u8; head[1] as usize];
    if stream.read_exact(&mut methods).is_err() {
        return;
    }
    if !methods.contains(&0) {
        let _ = stream.write_all(&[5, 0xFF]);
        return;
    }
    if stream.write_all(&[5, 0]).is_err() {
        return;
    }
    let mut req = [0u8; 4];
    if stream.read_exact(&mut req).is_err() || req[0] != 5 {
        return;
    }
    if req[1] != 1 {
        // Only CONNECT (TCP) is supported; UDP ASSOCIATE is intentionally
        // refused so WebRTC/QUIC cannot bypass the proxy.
        socks_reply(&mut stream, 7);
        return;
    }
    let host = match req[3] {
        1 => {
            let mut ip = [0u8; 4];
            if stream.read_exact(&mut ip).is_err() {
                return;
            }
            std::net::Ipv4Addr::from(ip).to_string()
        }
        3 => {
            let mut len = [0u8; 1];
            if stream.read_exact(&mut len).is_err() {
                return;
            }
            let mut name = vec![0u8; len[0] as usize];
            if stream.read_exact(&mut name).is_err() {
                return;
            }
            match String::from_utf8(name) {
                Ok(s) if !s.is_empty() => s,
                _ => {
                    socks_reply(&mut stream, 4);
                    return;
                }
            }
        }
        4 => {
            let mut ip = [0u8; 16];
            if stream.read_exact(&mut ip).is_err() {
                return;
            }
            std::net::Ipv6Addr::from(ip).to_string()
        }
        _ => {
            socks_reply(&mut stream, 8);
            return;
        }
    };
    let mut port_bytes = [0u8; 2];
    if stream.read_exact(&mut port_bytes).is_err() {
        return;
    }
    let port = u16::from_be_bytes(port_bytes);
    match connect_target(&router, &host, port) {
        Ok(upstream) => {
            if stream.write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0]).is_err() {
                return;
            }
            tunnel(router.as_ref(), stream, upstream);
        }
        Err(_) => {
            // 0x04 = host unreachable, 0x05 = connection refused (generic 4 is
            // sufficient for CONNECT failures).
            socks_reply(&mut stream, 4);
        }
    }
}

fn read_http_head(stream: &mut TcpStream) -> Result<(Vec<u8>, Vec<u8>), String> {
    let mut data = Vec::with_capacity(1024);
    let mut buf = [0u8; 1024];
    loop {
        let n = stream.read(&mut buf).map_err(|err| err.to_string())?;
        if n == 0 {
            return Err("connection closed".into());
        }
        data.extend_from_slice(&buf[..n]);
        if let Some(pos) = data.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = data[..pos + 4].to_vec();
            let rest = data[pos + 4..].to_vec();
            return Ok((head, rest));
        }
        if data.len() > 32 * 1024 {
            return Err("HTTP proxy header too large".into());
        }
    }
}

fn parse_authority(authority: &str, default_port: u16) -> Result<(String, u16), String> {
    let authority = authority.trim();
    if authority.is_empty() {
        return Err("empty authority".into());
    }
    if let Some(rest) = authority.strip_prefix('[') {
        let Some(end) = rest.find(']') else {
            return Err("invalid IPv6 authority".into());
        };
        let host = rest[..end].to_string();
        let after = &rest[end + 1..];
        let port = if let Some(p) = after.strip_prefix(':') {
            p.parse::<u16>().map_err(|_| "invalid port".to_string())?
        } else if after.is_empty() {
            default_port
        } else {
            return Err("invalid authority".into());
        };
        return Ok((host, port));
    }
    match authority.rsplit_once(':') {
        Some((h, p)) if !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()) => {
            let port = p.parse::<u16>().map_err(|_| "invalid port".to_string())?;
            if h.is_empty() {
                Err("empty host".into())
            } else {
                Ok((h.to_string(), port))
            }
        }
        Some(_) => Ok((authority.to_string(), default_port)),
        None => Ok((authority.to_string(), default_port)),
    }
}

fn parse_http_absolute_url(target: &str) -> Result<(String, u16, String), String> {
    let rest = target
        .strip_prefix("http://")
        .ok_or("only http:// absolute URLs and CONNECT are supported")?;
    let split = rest.find('/').unwrap_or(rest.len());
    let (authority, path) = rest.split_at(split);
    let (host, port) = parse_authority(authority, 80)?;
    let path = if path.is_empty() { "/" } else { path };
    Ok((host, port, path.to_string()))
}

fn http_error(stream: &mut TcpStream, status: &str, body: &str) {
    let resp = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(resp.as_bytes());
}

fn handle_http(router: Arc<Router>, mut stream: TcpStream) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(20)));
    let (head, mut rest) = match read_http_head(&mut stream) {
        Ok(v) => v,
        Err(_) => return,
    };
    let head_text = String::from_utf8_lossy(&head);
    let request_line = head_text.lines().next().unwrap_or("");
    let mut parts = request_line.split_whitespace();
    let (Some(method), Some(target), Some(_version)) = (parts.next(), parts.next(), parts.next()) else {
        http_error(&mut stream, "400 Bad Request", "bad request");
        return;
    };
    if method.eq_ignore_ascii_case("CONNECT") {
        let Ok((host, port)) = parse_authority(target, 443) else {
            http_error(&mut stream, "400 Bad Request", "bad target");
            return;
        };
        match connect_target(&router, &host, port) {
            Ok(upstream) => {
                if stream
                    .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
                    .is_err()
                {
                    return;
                }
                if !rest.is_empty() {
                    let mut up = match upstream.try_clone() {
                        Ok(s) => s,
                        Err(_) => return,
                    };
                    if up.write_all(&rest).is_err() {
                        return;
                    }
                    rest.clear();
                }
                tunnel(router.as_ref(), stream, upstream);
            }
            Err(_) => {
                http_error(&mut stream, "502 Bad Gateway", "upstream connect failed");
            }
        }
        return;
    }
    if !method.eq_ignore_ascii_case("GET") && !method.eq_ignore_ascii_case("HEAD") {
        http_error(&mut stream, "405 Method Not Allowed", "method not allowed");
        return;
    }
    let Ok((host, port, path)) = parse_http_absolute_url(target) else {
        http_error(&mut stream, "400 Bad Request", "absolute http:// URL required");
        return;
    };
    let upstream = match connect_target(&router, &host, port) {
        Ok(s) => s,
        Err(_) => {
            http_error(&mut stream, "502 Bad Gateway", "upstream connect failed");
            return;
        }
    };
    let mut out = Vec::new();
    out.extend_from_slice(format!("{method} {path} HTTP/1.1\r\n").as_bytes());
    for line in head_text.lines().skip(1) {
        if line.is_empty() {
            break;
        }
        let lower = line.to_ascii_lowercase();
        if lower.starts_with("proxy-connection:")
            || lower.starts_with("proxy-authorization:")
            || lower.starts_with("connection:")
        {
            continue;
        }
        out.extend_from_slice(line.as_bytes());
        out.extend_from_slice(b"\r\n");
    }
    out.extend_from_slice(b"Connection: close\r\n\r\n");
    out.extend_from_slice(&rest);
    let mut up_write = match upstream.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    };
    if up_write.write_all(&out).is_err() {
        return;
    }
    let _ = up_write.set_read_timeout(None);
    let _ = stream.set_read_timeout(None);
    let mut down_read = upstream;
    let _ = std::io::copy(&mut down_read, &mut stream);
    let _ = stream.shutdown(Shutdown::Write);
    rest.clear();
}
