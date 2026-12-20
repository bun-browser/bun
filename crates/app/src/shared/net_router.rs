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

use std::io::{Read, Write};
use std::net::{IpAddr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock, RwLock};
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

/// Applies new network settings live and drops cached DNS records.
pub fn update_config(config: NetworkSettings) {
    if let Some(router) = ROUTER.get() {
        if let Ok(mut guard) = router.config.write() {
            *guard = config.sanitized();
        }
        router.resolver.clear_cache();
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
    NetworkStatus {
        mode,
        provider: config.doh_provider.id().to_string(),
        detail,
        queries,
        fallbacks,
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

fn connect_target(router: &Router, host: &str, port: u16) -> Result<TcpStream, String> {
    let cfg = router
        .config
        .read()
        .map(|c| c.clone())
        .unwrap_or_default();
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

fn tunnel(a: TcpStream, b: TcpStream) {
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
            tunnel(stream, upstream);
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
                tunnel(stream, upstream);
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
