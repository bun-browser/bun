//! Minimal HTTP(S) GET client for the browser process.
//!
//! On Windows it uses WinHTTP (no extra crate dependencies, system TLS stack),
//! follows redirects manually, applies timeouts and enforces a size limit.
//! Used for custom Shield filter lists and extension downloads.

#[cfg(target_os = "windows")]
mod imp {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::sync::OnceLock;

    use windows_sys::Win32::Networking::WinHttp::{
        WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable,
        WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
        WinHttpSetOption, WINHTTP_ACCESS_TYPE_NAMED_PROXY, WINHTTP_ACCESS_TYPE_NO_PROXY,
        WINHTTP_FLAG_SECURE,
        WINHTTP_OPTION_CONNECT_TIMEOUT, WINHTTP_OPTION_RECEIVE_TIMEOUT, WINHTTP_QUERY_FLAG_NUMBER,
        WINHTTP_QUERY_LOCATION, WINHTTP_QUERY_STATUS_CODE,
    };

    fn wide(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
    }

    struct Handle(*mut core::ffi::c_void);

    impl Handle {
        fn new(raw: *mut core::ffi::c_void, what: &str) -> Result<Self, String> {
            if raw.is_null() {
                Err(format!(
                    "{what} failed: {}",
                    std::io::Error::last_os_error()
                ))
            } else {
                Ok(Self(raw))
            }
        }
    }

    impl Drop for Handle {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    WinHttpCloseHandle(self.0);
                }
            }
        }
    }

    /// `(secure, host, port, path_with_query)` of an http(s) URL.
    pub(super) fn parse_url(url: &str) -> Result<(bool, String, u16, String), String> {
        let (scheme, rest) = url
            .split_once("://")
            .ok_or("URL must start with http:// or https://")?;
        let secure = match scheme.to_ascii_lowercase().as_str() {
            "https" => true,
            "http" => false,
            other => return Err(format!("unsupported URL scheme: {other}")),
        };
        // Strip the fragment.
        let rest = rest.split('#').next().unwrap_or(rest);
        let split = rest
            .find('/')
            .or_else(|| rest.find('?'))
            .unwrap_or(rest.len());
        let (hostport, path) = rest.split_at(split);
        let path = if path.is_empty() {
            "/".to_string()
        } else if path.starts_with('?') {
            format!("/{path}")
        } else {
            path.to_string()
        };
        let (host, port) = match hostport.rsplit_once(':') {
            Some((h, p)) if !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()) => (
                h.to_string(),
                p.parse::<u16>()
                    .map_err(|_| format!("invalid port in URL: {url}"))?,
            ),
            _ => (hostport.to_string(), if secure { 443 } else { 80 }),
        };
        if host.is_empty() {
            return Err("empty host in URL".into());
        }
        Ok((secure, host, port, path))
    }

    fn host_port(host: &str, port: u16, secure: bool) -> String {
        let default = if secure { 443 } else { 80 };
        if port == default {
            host.to_string()
        } else {
            format!("{host}:{port}")
        }
    }

    /// Process-wide WinHTTP session, created once and reused by every request
    /// (favicons, filter lists, extension downloads, store CRX). The handle is
    /// intentionally kept for the process lifetime; Windows reclaims it on exit.
    static SESSION: OnceLock<usize> = OnceLock::new();

    fn shared_session() -> Result<*mut core::ffi::c_void, String> {
        let raw = *SESSION.get_or_init(|| unsafe {
            let agent = wide("Bam/0.1");
            // Internal fetches (favicons, filter lists, extension downloads)
            // must use Bam's local HTTP proxy so they resolve through DoH /
            // Tor and never bypass the browser's network privacy mode via
            // WinHTTP's automatic proxy / system DNS.
            let proxy = crate::shared::net_router::http_proxy_url();
            let proxy_w = proxy.as_deref().map(wide);
            let (access, proxy_ptr) = match proxy_w.as_ref() {
                Some(p) => (WINHTTP_ACCESS_TYPE_NAMED_PROXY, p.as_ptr()),
                None => (WINHTTP_ACCESS_TYPE_NO_PROXY, std::ptr::null()),
            };
            let session = WinHttpOpen(agent.as_ptr(), access, proxy_ptr, std::ptr::null(), 0);
            if session.is_null() {
                return 0;
            }
            let timeout: u32 = 15_000;
            WinHttpSetOption(
                session,
                WINHTTP_OPTION_CONNECT_TIMEOUT,
                &timeout as *const u32 as *const core::ffi::c_void,
                4,
            );
            WinHttpSetOption(
                session,
                WINHTTP_OPTION_RECEIVE_TIMEOUT,
                &timeout as *const u32 as *const core::ffi::c_void,
                4,
            );
            session as usize
        });
        if raw == 0 {
            Err(format!(
                "WinHttpOpen failed: {}",
                std::io::Error::last_os_error()
            ))
        } else {
            Ok(raw as *mut core::ffi::c_void)
        }
    }

    /// One HTTP exchange: returns `(status, location_header, body)`.
    fn request_once(
        secure: bool,
        host: &str,
        port: u16,
        path: &str,
        max_bytes: usize,
    ) -> Result<(u32, Option<String>, Vec<u8>), String> {
        unsafe {
            let session = shared_session()?;
            let host_w = wide(host);
            let connect = Handle::new(
                WinHttpConnect(session, host_w.as_ptr(), port, 0),
                "WinHttpConnect",
            )?;
            let verb = wide("GET");
            let path_w = wide(path);
            let flags = if secure { WINHTTP_FLAG_SECURE } else { 0 };
            let request = Handle::new(
                WinHttpOpenRequest(
                    connect.0,
                    verb.as_ptr(),
                    path_w.as_ptr(),
                    std::ptr::null(),
                    std::ptr::null(),
                    std::ptr::null(),
                    flags,
                ),
                "WinHttpOpenRequest",
            )?;
            if WinHttpSendRequest(
                request.0,
                std::ptr::null(),
                0,
                std::ptr::null(),
                0,
                0,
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
            let mut status_len: u32 = std::mem::size_of::<u32>() as u32;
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
                    "WinHttpQueryHeaders(status) failed: {}",
                    std::io::Error::last_os_error()
                ));
            }

            let mut location = None;
            if matches!(status, 301 | 302 | 303 | 307 | 308) {
                let mut buf = vec![0u16; 2048];
                let mut len = (buf.len() * 2) as u32;
                if WinHttpQueryHeaders(
                    request.0,
                    WINHTTP_QUERY_LOCATION,
                    std::ptr::null(),
                    buf.as_mut_ptr() as *mut core::ffi::c_void,
                    &mut len,
                    std::ptr::null_mut(),
                ) != 0
                {
                    // `len` is returned in bytes.
                    let chars = (len as usize / 2).min(buf.len());
                    let text: String = String::from_utf16_lossy(&buf[..chars]);
                    let text = text.trim_end_matches('\0').trim().to_string();
                    if !text.is_empty() {
                        location = Some(text);
                    }
                }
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
                let to_read = available.min(65_536);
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
                if body.len() + read as usize > max_bytes {
                    return Err(format!("response too large (limit {max_bytes} bytes)"));
                }
                body.extend_from_slice(&chunk[..read as usize]);
            }
            Ok((status, location, body))
        }
    }

    /// Resolves a redirect target. Never allows an HTTPS request to downgrade
    /// to plain HTTP (a MITM could otherwise tamper favicons, filter lists or
    /// extension downloads).
    pub(super) fn resolve_redirect(
        secure: bool,
        host: &str,
        port: u16,
        loc: &str,
    ) -> Result<String, String> {
        let loc = loc.trim();
        if loc.starts_with("https://") {
            Ok(loc.to_string())
        } else if loc.starts_with("http://") {
            if secure {
                Err("insecure redirect (https -> http) rejected".into())
            } else {
                Ok(loc.to_string())
            }
        } else if loc.starts_with('/') && !loc.starts_with("//") {
            Ok(format!(
                "{}://{}{}",
                if secure { "https" } else { "http" },
                host_port(host, port, secure),
                loc
            ))
        } else {
            Err(format!("unsupported redirect location: {loc}"))
        }
    }

    enum DownloadOutcome {
        Done(u64),
        Redirect(u32, Option<String>),
    }

    /// One streaming GET: writes a 2xx body directly to `dest` (no buffering
    /// of the whole file in memory) and reports bytes received.
    fn download_once(
        secure: bool,
        host: &str,
        port: u16,
        path: &str,
        max_bytes: u64,
        dest: &std::path::Path,
        progress: &mut dyn FnMut(u64),
    ) -> Result<DownloadOutcome, String> {
        use std::io::Write;
        unsafe {
            let session = shared_session()?;
            let host_w = wide(host);
            let connect = Handle::new(
                WinHttpConnect(session, host_w.as_ptr(), port, 0),
                "WinHttpConnect",
            )?;
            let verb = wide("GET");
            let path_w = wide(path);
            let flags = if secure { WINHTTP_FLAG_SECURE } else { 0 };
            let request = Handle::new(
                WinHttpOpenRequest(
                    connect.0,
                    verb.as_ptr(),
                    path_w.as_ptr(),
                    std::ptr::null(),
                    std::ptr::null(),
                    std::ptr::null(),
                    flags,
                ),
                "WinHttpOpenRequest",
            )?;
            if WinHttpSendRequest(
                request.0,
                std::ptr::null(),
                0,
                std::ptr::null(),
                0,
                0,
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
            let mut status_len: u32 = std::mem::size_of::<u32>() as u32;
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
                    "WinHttpQueryHeaders(status) failed: {}",
                    std::io::Error::last_os_error()
                ));
            }
            if matches!(status, 301 | 302 | 303 | 307 | 308) {
                let mut location = None;
                let mut buf = vec![0u16; 2048];
                let mut len = (buf.len() * 2) as u32;
                if WinHttpQueryHeaders(
                    request.0,
                    WINHTTP_QUERY_LOCATION,
                    std::ptr::null(),
                    buf.as_mut_ptr() as *mut core::ffi::c_void,
                    &mut len,
                    std::ptr::null_mut(),
                ) != 0
                {
                    let chars = (len as usize / 2).min(buf.len());
                    let text = String::from_utf16_lossy(&buf[..chars])
                        .trim_end_matches('\0')
                        .trim()
                        .to_string();
                    if !text.is_empty() {
                        location = Some(text);
                    }
                }
                return Ok(DownloadOutcome::Redirect(status, location));
            }
            if !(200..300).contains(&status) {
                return Err(format!("HTTP {status}"));
            }
            let mut file = std::fs::File::create(dest)
                .map_err(|err| format!("cannot create {}: {err}", dest.display()))?;
            let mut received: u64 = 0;
            progress(0);
            loop {
                let mut available: u32 = 0;
                if WinHttpQueryDataAvailable(request.0, &mut available) == 0 {
                    let _ = std::fs::remove_file(dest);
                    return Err(format!(
                        "WinHttpQueryDataAvailable failed: {}",
                        std::io::Error::last_os_error()
                    ));
                }
                if available == 0 {
                    break;
                }
                let to_read = available.min(65_536);
                let mut chunk = vec![0u8; to_read as usize];
                let mut read: u32 = 0;
                if WinHttpReadData(
                    request.0,
                    chunk.as_mut_ptr() as *mut core::ffi::c_void,
                    to_read,
                    &mut read,
                ) == 0
                {
                    let _ = std::fs::remove_file(dest);
                    return Err(format!(
                        "WinHttpReadData failed: {}",
                        std::io::Error::last_os_error()
                    ));
                }
                if read == 0 {
                    break;
                }
                received += read as u64;
                if received > max_bytes {
                    let _ = std::fs::remove_file(dest);
                    return Err(format!("download too large (limit {max_bytes} bytes)"));
                }
                if let Err(err) = file.write_all(&chunk[..read as usize]) {
                    let _ = std::fs::remove_file(dest);
                    return Err(format!("write failed: {err}"));
                }
                progress(received);
            }
            let _ = file.flush();
            Ok(DownloadOutcome::Done(received))
        }
    }

    /// Streaming download with redirect handling and the same URL policy as
    /// [`get_checked`]. Every URL must satisfy `allow`.
    pub fn download<F: Fn(&str) -> bool, P: FnMut(u64)>(
        url: &str,
        max_bytes: u64,
        allow: F,
        dest: &std::path::Path,
        mut progress: P,
    ) -> Result<u64, String> {
        let mut current = url.trim().to_string();
        if !allow(&current) {
            return Err("URL blocked by fetch policy".into());
        }
        for _ in 0..8 {
            let (secure, host, port, path) = parse_url(&current)?;
            match download_once(
                secure,
                &host,
                port,
                &path,
                max_bytes,
                dest,
                &mut progress,
            )? {
                DownloadOutcome::Done(bytes) => return Ok(bytes),
                DownloadOutcome::Redirect(status, location) => {
                    let Some(loc) = location else {
                        return Err(format!("HTTP {status} without Location header"));
                    };
                    current = resolve_redirect(secure, &host, port, &loc)?;
                    if !allow(&current) {
                        return Err("redirect blocked by fetch policy".into());
                    }
                }
            }
        }
        Err("too many redirects".into())
    }

    /// Fetches `url` with GET, following up to 8 redirects. Every URL
    /// (initial and redirected) must satisfy `allow`.
    pub fn get_checked<F: Fn(&str) -> bool>(
        url: &str,
        max_bytes: usize,
        allow: F,
    ) -> Result<Vec<u8>, String> {
        let mut current = url.trim().to_string();
        if !allow(&current) {
            return Err("URL blocked by fetch policy".into());
        }
        for _ in 0..8 {
            let (secure, host, port, path) = parse_url(&current)?;
            let (status, location, body) = request_once(secure, &host, port, &path, max_bytes)?;
            if matches!(status, 301 | 302 | 303 | 307 | 308) {
                let Some(loc) = location else {
                    return Err(format!("HTTP {status} without Location header"));
                };
                current = resolve_redirect(secure, &host, port, &loc)?;
                if !allow(&current) {
                    return Err("redirect blocked by fetch policy".into());
                }
                continue;
            }
            if !(200..300).contains(&status) {
                return Err(format!("HTTP {status}"));
            }
            return Ok(body);
        }
        Err("too many redirects".into())
    }

    /// Fetches `url` with GET, following up to 8 redirects.
    pub fn get(url: &str, max_bytes: usize) -> Result<Vec<u8>, String> {
        get_checked(url, max_bytes, |_| true)
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    use std::io::{Read, Write};
    use std::time::Duration;

    use reqwest::blocking::Client;
    use reqwest::redirect::Policy;

    fn client() -> Result<Client, String> {
        let mut builder = Client::builder()
            .redirect(Policy::none())
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(60))
            .user_agent("Bam/0.1");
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
        builder
            .build()
            .map_err(|err| format!("HTTP client init failed: {err}"))
    }

    fn resolve_next(current: &str, location: &str) -> Result<String, String> {
        let base = reqwest::Url::parse(current).map_err(|err| format!("bad URL: {err}"))?;
        let next = base
            .join(location)
            .map_err(|err| format!("bad redirect location: {err}"))?;
        if base.scheme() == "https" && next.scheme() != "https" {
            return Err("insecure redirect (https -> http) rejected".into());
        }
        Ok(next.to_string())
    }

    pub fn get_checked<F: Fn(&str) -> bool>(
        url: &str,
        max_bytes: usize,
        allow: F,
    ) -> Result<Vec<u8>, String> {
        let client = client()?;
        let mut current = url.trim().to_string();
        if !allow(&current) {
            return Err("URL blocked by fetch policy".into());
        }
        for _ in 0..8 {
            let resp = client
                .get(&current)
                .send()
                .map_err(|err| format!("HTTP request failed: {err}"))?;
            let status = resp.status();
            if status.is_redirection() {
                let location = resp
                    .headers()
                    .get(reqwest::header::LOCATION)
                    .and_then(|value| value.to_str().ok())
                    .ok_or_else(|| format!("HTTP {} without Location header", status.as_u16()))?;
                let next = resolve_next(&current, location)?;
                if !allow(&next) {
                    return Err("redirect blocked by fetch policy".into());
                }
                current = next;
                continue;
            }
            if !status.is_success() {
                return Err(format!("HTTP {}", status.as_u16()));
            }
            let mut limited = resp.take(max_bytes as u64 + 1);
            let mut body = Vec::new();
            limited
                .read_to_end(&mut body)
                .map_err(|err| format!("HTTP read failed: {err}"))?;
            if body.len() > max_bytes {
                return Err(format!("response too large (limit {max_bytes} bytes)"));
            }
            return Ok(body);
        }
        Err("too many redirects".into())
    }

    pub fn get(url: &str, max_bytes: usize) -> Result<Vec<u8>, String> {
        get_checked(url, max_bytes, |_| true)
    }

    pub fn download<F: Fn(&str) -> bool, P: FnMut(u64)>(
        url: &str,
        max_bytes: u64,
        allow: F,
        dest: &std::path::Path,
        mut progress: P,
    ) -> Result<u64, String> {
        let client = client()?;
        let mut current = url.trim().to_string();
        if !allow(&current) {
            return Err("URL blocked by fetch policy".into());
        }
        for _ in 0..8 {
            let mut resp = client
                .get(&current)
                .send()
                .map_err(|err| format!("HTTP request failed: {err}"))?;
            let status = resp.status();
            if status.is_redirection() {
                let location = resp
                    .headers()
                    .get(reqwest::header::LOCATION)
                    .and_then(|value| value.to_str().ok())
                    .ok_or_else(|| format!("HTTP {} without Location header", status.as_u16()))?;
                let next = resolve_next(&current, location)?;
                if !allow(&next) {
                    return Err("redirect blocked by fetch policy".into());
                }
                current = next;
                continue;
            }
            if !status.is_success() {
                return Err(format!("HTTP {}", status.as_u16()));
            }
            let mut file = std::fs::File::create(dest)
                .map_err(|err| format!("cannot create {}: {err}", dest.display()))?;
            let mut received: u64 = 0;
            let mut buf = [0u8; 64 * 1024];
            progress(0);
            loop {
                let read = resp
                    .read(&mut buf)
                    .map_err(|err| format!("download read failed: {err}"))?;
                if read == 0 {
                    break;
                }
                received += read as u64;
                if received > max_bytes {
                    let _ = std::fs::remove_file(dest);
                    return Err(format!("download too large (limit {max_bytes} bytes)"));
                }
                if let Err(err) = file.write_all(&buf[..read]) {
                    let _ = std::fs::remove_file(dest);
                    return Err(format!("write failed: {err}"));
                }
                progress(received);
            }
            let _ = file.flush();
            return Ok(received);
        }
        Err("too many redirects".into())
    }
}

#[cfg(target_os = "windows")]
pub use imp::{download, get, get_checked};
#[cfg(not(target_os = "windows"))]
pub use imp::{download, get, get_checked};

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "windows")]
    #[test]
    fn parse_url_accepts_http_and_https() {
        let (secure, host, port, path) =
            imp::parse_url("https://example.com/a/b?x=1#frag").unwrap();
        assert!(secure);
        assert_eq!(host, "example.com");
        assert_eq!(port, 443);
        assert_eq!(path, "/a/b?x=1");
        let (secure, host, port, path) = imp::parse_url("http://127.0.0.1:8765").unwrap();
        assert!(!secure);
        assert_eq!(host, "127.0.0.1");
        assert_eq!(port, 8765);
        assert_eq!(path, "/");
        assert!(imp::parse_url("ftp://example.com").is_err());
        assert!(imp::parse_url("not a url").is_err());
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn redirects_never_downgrade_https() {
        assert!(imp::resolve_redirect(true, "example.com", 443, "http://example.com/x").is_err());
        assert_eq!(
            imp::resolve_redirect(true, "example.com", 443, "https://cdn.example.com/x").unwrap(),
            "https://cdn.example.com/x"
        );
        assert_eq!(
            imp::resolve_redirect(true, "example.com", 443, "/relative").unwrap(),
            "https://example.com/relative"
        );
        assert_eq!(
            imp::resolve_redirect(false, "127.0.0.1", 8765, "http://127.0.0.1:8765/x").unwrap(),
            "http://127.0.0.1:8765/x"
        );
        assert_eq!(
            imp::resolve_redirect(false, "127.0.0.1", 8765, "https://example.com/x").unwrap(),
            "https://example.com/x"
        );
        assert!(imp::resolve_redirect(true, "example.com", 443, "//evil.com/x").is_err());
    }
}
