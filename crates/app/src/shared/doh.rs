//! DNS-over-HTTPS (RFC 8484) resolver for Bun's local network router.
//!
//! CEF 156 does not expose Chromium's DoH preferences, so Bun resolves
//! destination hostnames itself (from the local SOCKS5/HTTP router) using
//! HTTPS requests to a DoH endpoint. Only A/AAAA records are queried; TTL
//! caching and negative caching keep browsing fast. When DoH fails and
//! strict mode is off, the resolver falls back to the system resolver and
//! records the fallback so the UI can warn the user.

use std::collections::HashMap;
use std::net::{IpAddr, ToSocketAddrs};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use bun_core::settings::{DohProvider, NetworkSettings};

const MAX_CACHE_ENTRIES: usize = 2048;
const MAX_TTL_SECS: u64 = 3600;
const MIN_TTL_SECS: u64 = 10;
const NEGATIVE_TTL_SECS: u64 = 60;

/// DoH endpoint for the selected provider. Presets use literal IP addresses
/// where the provider's certificate supports it (no bootstrap DNS leak of the
/// resolver hostname); Google uses its hostname (bootstrap only).
pub fn provider_url(provider: DohProvider, custom: &str) -> String {
    match provider {
        DohProvider::Quad9 => "https://9.9.9.9/dns-query".to_string(),
        DohProvider::Cloudflare => "https://1.1.1.1/dns-query".to_string(),
        DohProvider::Google => "https://dns.google/dns-query".to_string(),
        DohProvider::Custom => custom.trim().to_string(),
    }
}

/// Effective DoH endpoint. Test/automation builds started with
/// `--remote-debugging-port` may set `BUN_DOH_TEST_URL` to a local mock DoH
/// server (including plain `http://127.0.0.1`); normal release launches ignore
/// the variable.
fn resolver_url(cfg: &NetworkSettings) -> String {
    if super::dev_hooks_enabled() {
        if let Ok(value) = std::env::var("BUN_DOH_TEST_URL") {
            let text = value.trim();
            if text.starts_with("https://") || text.starts_with("http://") {
                return text.to_string();
            }
        }
    }
    provider_url(cfg.doh_provider, &cfg.doh_url)
}

#[derive(Debug, Clone)]
struct CacheEntry {
    ips: Vec<IpAddr>,
    expires: Instant,
    negative: bool,
}

#[derive(Debug, Default)]
struct Stats {
    /// Successful DoH lookups since start.
    doh_ok: u64,
    /// Lookups answered by the system DNS fallback.
    fallbacks: u64,
    /// Last outcome: "" (none yet), "doh", "fallback", "error".
    last_mode: String,
    /// Last error / fallback detail.
    last_detail: String,
}

fn system_resolve(host: &str) -> Result<Vec<IpAddr>, String> {
    let addrs = (host, 0u16)
        .to_socket_addrs()
        .map_err(|err| format!("system DNS failed: {err}"))?;
    let mut ips: Vec<IpAddr> = addrs.map(|addr| addr.ip()).collect();
    ips.dedup();
    if ips.is_empty() {
        return Err("system DNS returned no addresses".into());
    }
    Ok(ips)
}

/// Validates a hostname for DNS encoding (ASCII/punycode labels; IDNs must be
/// converted by the caller? Chromium sends already-punycoded hostnames).
fn encode_host(host: &str) -> Result<Vec<u8>, String> {
    let name = host.trim().trim_end_matches('.');
    if name.is_empty() || name.len() > 253 {
        return Err("invalid hostname".into());
    }
    let mut out = Vec::with_capacity(name.len() + 2);
    for label in name.split('.') {
        if label.is_empty() || label.len() > 63 {
            return Err("invalid hostname label".into());
        }
        out.push(label.len() as u8);
        out.extend_from_slice(label.as_bytes());
    }
    out.push(0);
    Ok(out)
}

fn build_query(host: &str, qtype: u16) -> Result<Vec<u8>, String> {
    let mut out = vec![
        0, 0, // ID 0 (recommended for DoH)
        0x01, 0x00, // RD
        0, 1, // QDCOUNT
        0, 0, // ANCOUNT
        0, 0, // NSCOUNT
        0, 0, // ARCOUNT
    ];
    out.extend(encode_host(host)?);
    out.extend_from_slice(&qtype.to_be_bytes());
    out.extend_from_slice(&1u16.to_be_bytes()); // IN
    Ok(out)
}

fn read_name(buf: &[u8], pos: &mut usize) -> Result<String, String> {
    let mut labels: Vec<String> = Vec::new();
    let mut p = *pos;
    let mut end = p;
    let mut jumped = false;
    let mut hops = 0usize;
    loop {
        if p >= buf.len() {
            return Err("DNS name out of bounds".into());
        }
        let len = buf[p];
        if len & 0xC0 == 0xC0 {
            if p + 1 >= buf.len() {
                return Err("DNS compression pointer truncated".into());
            }
            let ptr = (((len & 0x3F) as usize) << 8) | buf[p + 1] as usize;
            if !jumped {
                end = p + 2;
                jumped = true;
            }
            p = ptr;
            hops += 1;
            if hops > 20 {
                return Err("DNS compression loop".into());
            }
        } else if len == 0 {
            if !jumped {
                end = p + 1;
            }
            *pos = end;
            return Ok(labels.join("."));
        } else if len & 0xC0 != 0 {
            return Err("unsupported DNS label type".into());
        } else {
            let l = len as usize;
            if p + 1 + l > buf.len() {
                return Err("DNS label out of bounds".into());
            }
            let label = std::str::from_utf8(&buf[p + 1..p + 1 + l])
                .map_err(|_| "non-UTF-8 DNS label".to_string())?;
            labels.push(label.to_ascii_lowercase());
            p += 1 + l;
        }
    }
}

#[derive(Debug, Clone, Default)]
struct DnsAnswer {
    ips: Vec<IpAddr>,
    cname: Option<String>,
    rcode: u8,
    ttl: u32,
}

fn parse_answer(buf: &[u8]) -> Result<DnsAnswer, String> {
    if buf.len() < 12 {
        return Err("DNS response too short".into());
    }
    let flags = u16::from_be_bytes([buf[2], buf[3]]);
    if flags & 0x8000 == 0 {
        return Err("not a DNS response".into());
    }
    let rcode = (flags & 0x000F) as u8;
    let qd = u16::from_be_bytes([buf[4], buf[5]]) as usize;
    let an = u16::from_be_bytes([buf[6], buf[7]]) as usize;
    let mut pos = 12usize;
    for _ in 0..qd {
        let _ = read_name(buf, &mut pos)?;
        if pos + 4 > buf.len() {
            return Err("DNS question truncated".into());
        }
        pos += 4;
    }
    let mut ans = DnsAnswer {
        rcode,
        ttl: u32::MAX,
        ..Default::default()
    };
    for _ in 0..an {
        let _owner = read_name(buf, &mut pos)?;
        if pos + 10 > buf.len() {
            return Err("DNS answer truncated".into());
        }
        let rtype = u16::from_be_bytes([buf[pos], buf[pos + 1]]);
        let class = u16::from_be_bytes([buf[pos + 2], buf[pos + 3]]);
        let ttl = u32::from_be_bytes([buf[pos + 4], buf[pos + 5], buf[pos + 6], buf[pos + 7]]);
        let rdlen = u16::from_be_bytes([buf[pos + 8], buf[pos + 9]]) as usize;
        pos += 10;
        if pos + rdlen > buf.len() {
            return Err("DNS rdata truncated".into());
        }
        let rdata_start = pos;
        if class == 1 {
            match rtype {
                1 if rdlen == 4 => {
                    let ip = IpAddr::V4(std::net::Ipv4Addr::new(
                        buf[pos],
                        buf[pos + 1],
                        buf[pos + 2],
                        buf[pos + 3],
                    ));
                    ans.ips.push(ip);
                    ans.ttl = ans.ttl.min(ttl);
                }
                28 if rdlen == 16 => {
                    let mut octets = [0u8; 16];
                    octets.copy_from_slice(&buf[pos..pos + 16]);
                    ans.ips.push(IpAddr::V6(std::net::Ipv6Addr::from(octets)));
                    ans.ttl = ans.ttl.min(ttl);
                }
                5 => {
                    let mut cp = rdata_start;
                    if let Ok(name) = read_name(buf, &mut cp) {
                        ans.cname = Some(name);
                    }
                    ans.ttl = ans.ttl.min(ttl);
                }
                _ => {}
            }
        }
        pos += rdlen;
    }
    if ans.ttl == u32::MAX {
        ans.ttl = 60;
    }
    Ok(ans)
}

#[cfg(target_os = "windows")]
mod http_client {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;

    use windows_sys::Win32::Networking::WinHttp::{
        WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable,
        WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
        WinHttpSetOption, WINHTTP_ACCESS_TYPE_NO_PROXY,
        WINHTTP_FLAG_SECURE, WINHTTP_OPTION_CONNECT_TIMEOUT, WINHTTP_OPTION_ENABLE_HTTP_PROTOCOL,
        WINHTTP_OPTION_RECEIVE_TIMEOUT, WINHTTP_OPTION_REDIRECT_POLICY,
        WINHTTP_OPTION_REDIRECT_POLICY_NEVER, WINHTTP_OPTION_RESOLVE_TIMEOUT,
        WINHTTP_PROTOCOL_FLAG_HTTP2, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
    };

    fn wide(text: &str) -> Vec<u16> {
        OsStr::new(text).encode_wide().chain(std::iter::once(0)).collect()
    }

    struct Handle(*mut core::ffi::c_void);
    impl Drop for Handle {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { WinHttpCloseHandle(self.0) };
            }
        }
    }

    fn parse_https_url(url: &str) -> Result<(bool, String, u16, String), String> {
        let (secure, rest) = if let Some(rest) = url.strip_prefix("https://") {
            (true, rest)
        } else if let Some(rest) = url.strip_prefix("http://") {
            // Plain HTTP DoH is only reachable through the dev/test override
            // (see `resolver_url`); reject it in normal operation.
            if !crate::shared::dev_hooks_enabled() {
                return Err("DoH URL must use https://".into());
            }
            (false, rest)
        } else {
            return Err("DoH URL must use https://".into());
        };
        let split = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let (authority, path_part) = rest.split_at(split);
        if authority.contains('@') || authority.is_empty() {
            return Err("invalid DoH URL".into());
        }
        let (host, port) = if let Some(stripped) = authority.strip_prefix('[') {
            let Some(end) = stripped.find(']') else {
                return Err("invalid IPv6 host in DoH URL".into());
            };
            let host = stripped[..end].to_string();
            let rest = &stripped[end + 1..];
            let default_port = if secure { 443 } else { 80 };
            let port = match rest.strip_prefix(':') {
                Some(p) => p.parse::<u16>().map_err(|_| "invalid DoH port".to_string())?,
                None => default_port,
            };
            (host, port)
        } else if let Some((h, p)) = authority.rsplit_once(':') {
            if !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()) {
                (h.to_string(), p.parse::<u16>().map_err(|_| "invalid DoH port".to_string())?)
            } else {
                (authority.to_string(), if secure { 443 } else { 80 })
            }
        } else {
            (authority.to_string(), if secure { 443 } else { 80 })
        };
        if host.is_empty() {
            return Err("invalid DoH host".into());
        }
        let path = if path_part.is_empty() {
            "/".to_string()
        } else if path_part.starts_with('?') {
            format!("/{path_part}")
        } else {
            path_part.to_string()
        };
        Ok((secure, host, port, path))
    }

    /// Posts a DNS wire message to `url` and returns the response body.
    pub fn post_dns(url: &str, wire: &[u8]) -> Result<Vec<u8>, String> {
        let (secure, host, port, path) = parse_https_url(url)?;
        unsafe {
            let agent = wide("Bun/1.0");
            let session = Handle(WinHttpOpen(
                agent.as_ptr(),
                WINHTTP_ACCESS_TYPE_NO_PROXY,
                std::ptr::null(),
                std::ptr::null(),
                0,
            ));
            if session.0.is_null() {
                return Err(format!("WinHttpOpen failed: {}", std::io::Error::last_os_error()));
            }
            let proto: u32 = WINHTTP_PROTOCOL_FLAG_HTTP2;
            let _ = WinHttpSetOption(
                session.0,
                WINHTTP_OPTION_ENABLE_HTTP_PROTOCOL,
                &proto as *const u32 as *const core::ffi::c_void,
                4,
            );
            let redirect: u32 = WINHTTP_OPTION_REDIRECT_POLICY_NEVER;
            let _ = WinHttpSetOption(
                session.0,
                WINHTTP_OPTION_REDIRECT_POLICY,
                &redirect as *const u32 as *const core::ffi::c_void,
                4,
            );
            let connect_timeout: u32 = 4000;
            let receive_timeout: u32 = 6000;
            let resolve_timeout: u32 = 3000;
            WinHttpSetOption(
                session.0,
                WINHTTP_OPTION_CONNECT_TIMEOUT,
                &connect_timeout as *const u32 as *const core::ffi::c_void,
                4,
            );
            WinHttpSetOption(
                session.0,
                WINHTTP_OPTION_RECEIVE_TIMEOUT,
                &receive_timeout as *const u32 as *const core::ffi::c_void,
                4,
            );
            let _ = WinHttpSetOption(
                session.0,
                WINHTTP_OPTION_RESOLVE_TIMEOUT,
                &resolve_timeout as *const u32 as *const core::ffi::c_void,
                4,
            );
            let host_w = wide(&host);
            let connect = Handle(WinHttpConnect(session.0, host_w.as_ptr(), port, 0));
            if connect.0.is_null() {
                return Err(format!("WinHttpConnect failed: {}", std::io::Error::last_os_error()));
            }
            let verb = wide("POST");
            let path_w = wide(&path);
            let request = Handle(WinHttpOpenRequest(
                connect.0,
                verb.as_ptr(),
                path_w.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                if secure { WINHTTP_FLAG_SECURE } else { 0 },
            ));
            if request.0.is_null() {
                return Err(format!(
                    "WinHttpOpenRequest failed: {}",
                    std::io::Error::last_os_error()
                ));
            }
            let headers = wide(
                "Content-Type: application/dns-message\r\nAccept: application/dns-message\r\n",
            );
            if WinHttpSendRequest(
                request.0,
                headers.as_ptr(),
                u32::MAX,
                wire.as_ptr() as *const core::ffi::c_void,
                wire.len() as u32,
                wire.len() as u32,
                0,
            ) == 0
            {
                return Err(format!(
                    "WinHttpSendRequest failed: {}",
                    std::io::Error::last_os_error()
                ));
            }
            if WinHttpReceiveResponse(request.0, std::ptr::null_mut()) == 0 {
                return Err(format!(
                    "WinHttpReceiveResponse failed: {}",
                    std::io::Error::last_os_error()
                ));
            }
            let mut status: u32 = 0;
            let mut status_len = std::mem::size_of::<u32>() as u32;
            if WinHttpQueryHeaders(
                request.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                std::ptr::null(),
                &mut status as *mut u32 as *mut core::ffi::c_void,
                &mut status_len,
                std::ptr::null_mut(),
            ) == 0
            {
                return Err(format!(
                    "WinHttpQueryHeaders failed: {}",
                    std::io::Error::last_os_error()
                ));
            }
            if status != 200 {
                return Err(format!("DoH HTTP status {status}"));
            }
            let mut body = Vec::new();
            loop {
                let mut available: u32 = 0;
                if WinHttpQueryDataAvailable(request.0, &mut available) == 0 {
                    return Err(format!(
                        "WinHttpQueryDataAvailable failed: {}",
                        std::io::Error::last_os_error()
                    ));
                }
                if available == 0 {
                    break;
                }
                let to_read = available.min(65536);
                if body.len() + to_read as usize > 65536 {
                    return Err("DoH response too large".into());
                }
                let mut chunk = vec![0u8; to_read as usize];
                let mut read: u32 = 0;
                if WinHttpReadData(
                    request.0,
                    chunk.as_mut_ptr() as *mut core::ffi::c_void,
                    to_read,
                    &mut read,
                ) == 0
                {
                    return Err(format!(
                        "WinHttpReadData failed: {}",
                        std::io::Error::last_os_error()
                    ));
                }
                if read == 0 {
                    break;
                }
                body.extend_from_slice(&chunk[..read as usize]);
            }
            Ok(body)
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod http_client {
    use std::io::Read;
    use std::time::Duration;

    use reqwest::blocking::Client;
    use reqwest::redirect::Policy;

    pub fn post_dns(url: &str, wire: &[u8]) -> Result<Vec<u8>, String> {
        if !url.starts_with("https://")
            && !(crate::shared::dev_hooks_enabled() && url.starts_with("http://"))
        {
            return Err("DoH URL must use https://".into());
        }
        let mut builder = Client::builder()
            .redirect(Policy::none())
            .connect_timeout(Duration::from_secs(4))
            .timeout(Duration::from_secs(6))
            .user_agent("Bun/1.0");
        match crate::shared::net_router::http_proxy_url() {
            Some(proxy) => {
                let proxy = reqwest::Proxy::all(&proxy)
                    .map_err(|err| format!("proxy config failed: {err}"))?;
                builder = builder.proxy(proxy);
            }
            None => {
                builder = builder.no_proxy();
            }
        }
        let client = builder
            .build()
            .map_err(|err| format!("DoH client init failed: {err}"))?;
        let resp = client
            .post(url)
            .header("Content-Type", "application/dns-message")
            .header("Accept", "application/dns-message")
            .body(wire.to_vec())
            .send()
            .map_err(|err| format!("DoH request failed: {err}"))?;
        let status = resp.status();
        if status.as_u16() != 200 {
            return Err(format!("DoH HTTP status {}", status.as_u16()));
        }
        let mut limited = resp.take(65537);
        let mut body = Vec::new();
        limited
            .read_to_end(&mut body)
            .map_err(|err| format!("DoH read failed: {err}"))?;
        if body.len() > 65536 {
            return Err("DoH response too large".into());
        }
        Ok(body)
    }
}

fn query_doh(name: &str, qtype: u16, url: &str) -> Result<DnsAnswer, String> {
    let wire = build_query(name, qtype)?;
    let body = http_client::post_dns(url, &wire)?;
    let ans = parse_answer(&body)?;
    match ans.rcode {
        0 => Ok(ans),
        3 => Err("NXDOMAIN".into()),
        other => Err(format!("DNS RCODE {other}")),
    }
}

fn query_both(name: &str, url: &str, depth: u8) -> Result<(Vec<IpAddr>, u32, bool), String> {
    let mut ips: Vec<IpAddr> = Vec::new();
    let mut min_ttl = u32::MAX;
    let mut cname: Option<String> = None;
    let mut last_err: Option<String> = None;
    let mut nxdomain = 0usize;
    let mut queried = 0usize;
    for qtype in [1u16, 28u16] {
        queried += 1;
        match query_doh(name, qtype, url) {
            Ok(ans) => {
                if !ans.ips.is_empty() {
                    min_ttl = min_ttl.min(ans.ttl);
                    ips.extend(ans.ips);
                }
                if ans.cname.is_some() {
                    cname = ans.cname;
                }
            }
            Err(err) => {
                if err == "NXDOMAIN" {
                    nxdomain += 1;
                } else {
                    last_err = Some(err);
                }
            }
        }
    }
    if !ips.is_empty() {
        ips.sort_by_key(|ip| matches!(ip, IpAddr::V6(_)));
        ips.dedup();
        return Ok((ips, min_ttl.max(MIN_TTL_SECS as u32), false));
    }
    if nxdomain == queried {
        return Err("NXDOMAIN".into());
    }
    if let Some(cname) = cname {
        if depth < 2 && !cname.eq_ignore_ascii_case(name) {
            return query_both(&cname, url, depth + 1);
        }
    }
    Err(last_err.unwrap_or_else(|| "no DNS addresses".into()))
}

pub struct DohResolver {
    cache: Mutex<HashMap<String, CacheEntry>>,
    stats: Mutex<Stats>,
}

impl Default for DohResolver {
    fn default() -> Self {
        Self::new()
    }
}

impl DohResolver {
    pub fn new() -> Self {
        Self {
            cache: Mutex::new(HashMap::new()),
            stats: Mutex::new(Stats::default()),
        }
    }

    pub fn clear_cache(&self) {
        if let Ok(mut cache) = self.cache.lock() {
            cache.clear();
        }
    }

    fn cache_get(&self, host: &str) -> Option<Result<Vec<IpAddr>, String>> {
        let Ok(mut cache) = self.cache.lock() else {
            return None;
        };
        let now = Instant::now();
        let entry = cache.get(host)?.clone();
        if entry.expires <= now {
            cache.remove(host);
            return None;
        }
        if entry.negative {
            Some(Err("domain not found (cached)".into()))
        } else {
            Some(Ok(entry.ips))
        }
    }

    fn cache_put(&self, host: &str, entry: CacheEntry) {
        let Ok(mut cache) = self.cache.lock() else {
            return;
        };
        if cache.len() >= MAX_CACHE_ENTRIES {
            let now = Instant::now();
            cache.retain(|_, v| v.expires > now);
            if cache.len() >= MAX_CACHE_ENTRIES {
                if let Some(key) = cache.keys().next().cloned() {
                    cache.remove(&key);
                }
            }
        }
        cache.insert(host.to_string(), entry);
    }

    /// Resolves `host` to one or more addresses according to `cfg`.
    pub fn resolve(&self, host: &str, cfg: &NetworkSettings) -> Result<Vec<IpAddr>, String> {
        let bare = host.trim().trim_start_matches('[').trim_end_matches(']');
        if let Ok(ip) = bare.parse::<IpAddr>() {
            return Ok(vec![ip]);
        }
        let key = bare.trim_end_matches('.').to_ascii_lowercase();
        if key.is_empty() {
            return Err("empty hostname".into());
        }
        if key == "localhost" {
            return Ok(vec![IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)]);
        }
        if !cfg.doh_enabled {
            let res = system_resolve(&key);
            let changed = if let Ok(mut st) = self.stats.lock() {
                let changed = st.last_mode != "system";
                st.last_mode = "system".into();
                st.last_detail.clear();
                changed
            } else {
                false
            };
            if changed {
                super::host::host_log("dns: system resolver (DoH disabled)");
                super::host::schedule_network_state_emit();
            }
            return res;
        }
        if let Some(cached) = self.cache_get(&key) {
            return cached;
        }
        let url = resolver_url(cfg);
        let doh_result = if url.is_empty() {
            Err("no DoH URL configured".into())
        } else {
            query_both(&key, &url, 0)
        };
        match doh_result {
            Ok((ips, ttl, _)) => {
                let ttl = ttl.clamp(MIN_TTL_SECS as u32, MAX_TTL_SECS as u32) as u64;
                self.cache_put(
                    &key,
                    CacheEntry {
                        ips: ips.clone(),
                        expires: Instant::now() + Duration::from_secs(ttl),
                        negative: false,
                    },
                );
                let changed = if let Ok(mut st) = self.stats.lock() {
                    st.doh_ok += 1;
                    let changed = st.last_mode != "doh";
                    st.last_mode = "doh".into();
                    st.last_detail.clear();
                    changed
                } else {
                    false
                };
                if changed {
                    super::host::host_log(&format!(
                        "dns: DoH active (provider={})",
                        cfg.doh_provider.id()
                    ));
                    super::host::schedule_network_state_emit();
                }
                Ok(ips)
            }
            Err(err) if err == "NXDOMAIN" => {
                self.cache_put(
                    &key,
                    CacheEntry {
                        ips: Vec::new(),
                        expires: Instant::now() + Duration::from_secs(NEGATIVE_TTL_SECS),
                        negative: true,
                    },
                );
                if let Ok(mut st) = self.stats.lock() {
                    st.last_mode = "doh".into();
                    st.last_detail.clear();
                }
                Err("domain not found".into())
            }
            Err(err) => {
                if cfg.doh_strict {
                    let changed = if let Ok(mut st) = self.stats.lock() {
                        let changed = st.last_mode != "error";
                        st.last_mode = "error".into();
                        st.last_detail = err.clone();
                        changed
                    } else {
                        false
                    };
                    if changed {
                        super::host::host_log(&format!("dns: DoH failed (strict): {err}"));
                        super::host::schedule_network_state_emit();
                    }
                    return Err(format!("DoH failed (strict): {err}"));
                }
                match system_resolve(&key) {
                    Ok(ips) => {
                        let changed = if let Ok(mut st) = self.stats.lock() {
                            st.fallbacks += 1;
                            let changed = st.last_mode != "fallback" || st.last_detail != err;
                            st.last_mode = "fallback".into();
                            st.last_detail = err.clone();
                            changed
                        } else {
                            false
                        };
                        if changed {
                            super::host::host_log(&format!(
                                "dns: DoH failed, fallback to system DNS: {err}"
                            ));
                            super::host::schedule_network_state_emit();
                        }
                        Ok(ips)
                    }
                    Err(sys_err) => {
                        let detail = format!("{err}; {sys_err}");
                        let changed = if let Ok(mut st) = self.stats.lock() {
                            let changed = st.last_mode != "error";
                            st.last_mode = "error".into();
                            st.last_detail = detail.clone();
                            changed
                        } else {
                            false
                        };
                        if changed {
                            super::host::host_log(&format!("dns: lookup failed: {detail}"));
                            super::host::schedule_network_state_emit();
                        }
                        Err(detail)
                    }
                }
            }
        }
    }

    /// `(mode, detail, doh_queries, fallbacks)` for the UI status line.
    pub fn status(&self, cfg: &NetworkSettings) -> (String, String, u64, u64) {
        let st = self.stats.lock().ok();
        let (doh_ok, fallbacks, last_mode, detail) = match st.as_deref() {
            Some(st) => (st.doh_ok, st.fallbacks, st.last_mode.clone(), st.last_detail.clone()),
            None => (0, 0, String::new(), String::new()),
        };
        if !cfg.doh_enabled {
            return ("system".into(), String::new(), doh_ok, fallbacks);
        }
        let mode = match last_mode.as_str() {
            "fallback" => "fallback",
            "error" => "error",
            _ => "doh",
        };
        (mode.into(), detail, doh_ok, fallbacks)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dns_query_and_answer_parsing() {
        let q = build_query("example.com", 1).unwrap();
        assert_eq!(&q[..2], &[0, 0]);
        assert_eq!(q[2], 0x01);
        assert!(q.windows(4).any(|w| w == [7, b'e', b'x', b'a']));
        // Minimal response with one A answer for example.com.
        let mut resp = vec![0u8; 12];
        resp[2] = 0x81;
        resp[3] = 0x80;
        resp[4..6].copy_from_slice(&1u16.to_be_bytes());
        resp[6..8].copy_from_slice(&1u16.to_be_bytes());
        resp.extend_from_slice(&[7, b'e', b'x', b'a', b'm', b'p', b'l', b'e', 3, b'c', b'o', b'm', 0]);
        resp.extend_from_slice(&[0, 1, 0, 1]);
        resp.extend_from_slice(&[0xC0, 0x0C]); // pointer to question name
        resp.extend_from_slice(&[0, 1, 0, 1, 0, 0, 0, 60, 0, 4, 93, 184, 216, 34]);
        let ans = parse_answer(&resp).unwrap();
        assert_eq!(ans.rcode, 0);
        assert_eq!(ans.ttl, 60);
        assert_eq!(ans.ips, vec![IpAddr::V4(std::net::Ipv4Addr::new(93, 184, 216, 34))]);
    }

    #[test]
    fn compression_pointer_loop_is_rejected() {
        // Header + answer whose owner name points to itself.
        let mut resp = vec![0u8; 12];
        resp[2] = 0x81;
        resp[3] = 0x80;
        resp[6..8].copy_from_slice(&1u16.to_be_bytes());
        resp.extend_from_slice(&[0xC0, 0x0C, 0, 1, 0, 1, 0, 0, 0, 1, 0, 4, 1, 2, 3, 4]);
        assert!(parse_answer(&resp).is_err());
    }

    #[test]
    fn provider_urls_and_cache() {
        assert!(provider_url(DohProvider::Quad9, "").starts_with("https://9.9.9.9/"));
        assert!(provider_url(DohProvider::Cloudflare, "").starts_with("https://1.1.1.1/"));
        assert_eq!(provider_url(DohProvider::Custom, " https://dns.example/q "), "https://dns.example/q");
        let r = DohResolver::new();
        r.cache_put(
            "example.test",
            CacheEntry {
                ips: vec![IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)],
                expires: Instant::now() + Duration::from_secs(60),
                negative: false,
            },
        );
        assert_eq!(r.cache_get("example.test").unwrap().unwrap().len(), 1);
        assert!(r.cache_get("missing.test").is_none());
    }
}
