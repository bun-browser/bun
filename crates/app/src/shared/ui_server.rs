//! Serves the Svelte UI bundle over loopback HTTP.
//!
//! Why not a `bam://` custom scheme: in CEF 156/158 (tried both, sandbox and
//! non-sandbox builds) registering *any* custom scheme makes the network
//! service reject `NetworkContext` creation with
//! `VALIDATION_ERROR_DESERIALIZATION_FAILED`, which breaks every page load.
//! A loopback HTTP server avoids the issue entirely: the UI gets a normal
//! secure-ish origin (`http://127.0.0.1:<port>`), module scripts work without
//! any file:// flags, and no extra CEF configuration is needed.
//!
//! Hardening for a local server:
//! * binds to 127.0.0.1 on an ephemeral port (never reachable from the LAN);
//! * every asset lives under a random per-launch token prefix `/s/<token>/`,
//!   so other local processes cannot guess the URL;
//! * only `GET`/`HEAD` are answered and paths are validated in
//!   [`bam_core::assets::resolve_request_path`] (no traversal escapes).

use std::collections::VecDeque;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::Duration;

/// Fixed number of worker threads per loopback server and a bounded pending
/// connection queue: a burst of local requests can never spawn unbounded
/// threads. Excess connections are dropped immediately.
const SERVER_WORKERS: usize = 4;
const MAX_PENDING_CONNECTIONS: usize = 64;

struct ConnQueue {
    queue: Mutex<VecDeque<TcpStream>>,
    ready: Condvar,
}

impl ConnQueue {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            queue: Mutex::new(VecDeque::new()),
            ready: Condvar::new(),
        })
    }

    fn push(&self, stream: TcpStream) {
        let Ok(mut queue) = self.queue.lock() else {
            return;
        };
        if queue.len() >= MAX_PENDING_CONNECTIONS {
            return;
        }
        queue.push_back(stream);
        self.ready.notify_one();
    }

    fn pop(&self) -> Option<TcpStream> {
        let mut queue = self.queue.lock().ok()?;
        loop {
            if let Some(stream) = queue.pop_front() {
                return Some(stream);
            }
            queue = self.ready.wait(queue).ok()?;
        }
    }
}

/// Handle of the running UI server. Kept alive for the whole process life.
pub struct UiServer {
    /// URL of the UI entry point, e.g. `http://127.0.0.1:51234/s/<token>/index.html`.
    pub base_url: String,
}

/// Handle of the separate loopback server that hosts extension pages on a
/// different loopback address (different origin *and* different site, so
/// `process-per-site` puts extension pages in their own renderer process).
pub struct ExtServer {
    /// URL prefix of extension pages, e.g. `http://127.0.0.2:51235/s/<token>/`.
    pub base_prefix: String,
}

/// Starts the UI server on a background thread.
pub fn start(ui_dir: PathBuf) -> Result<UiServer, String> {
    let listener =
        TcpListener::bind(("127.0.0.1", 0)).map_err(|err| format!("bind failed: {err}"))?;
    let address = listener
        .local_addr()
        .map_err(|err| format!("local_addr failed: {err}"))?;
    let port = address.port();
    let token = random_token();
    let prefix = format!("/s/{token}/");
    let base_url = format!("http://127.0.0.1:{port}{prefix}index.html");

    let dir = Arc::new(ui_dir);
    let prefix = Arc::new(prefix);
    let host_header = Arc::new(format!("127.0.0.1:{port}"));
    let queue = ConnQueue::new();
    for worker in 0..SERVER_WORKERS {
        let queue = Arc::clone(&queue);
        let dir = Arc::clone(&dir);
        let prefix = Arc::clone(&prefix);
        let host_header = Arc::clone(&host_header);
        thread::Builder::new()
            .name(format!("bam-ui-worker-{worker}"))
            .spawn(move || {
                while let Some(stream) = queue.pop() {
                    let _ = handle_connection(stream, &dir, &prefix, &host_header);
                }
            })
            .map_err(|err| format!("failed to spawn UI worker: {err}"))?;
    }
    thread::Builder::new()
        .name("bam-ui-server".to_string())
        .spawn(move || {
            for stream in listener.incoming() {
                if let Ok(stream) = stream {
                    queue.push(stream);
                }
            }
        })
        .map_err(|err| format!("failed to spawn UI server thread: {err}"))?;

    Ok(UiServer { base_url })
}

/// Starts the extension server on its own loopback address/port.
///
/// Uses `127.0.0.2` (a different site from the UI's `127.0.0.1`) so that
/// extension pages do not share an origin or a `process-per-site` renderer
/// with the browser UI. Falls back to `127.0.0.1` only if the whole 127/8
/// loopback range is unavailable.
pub fn start_extensions() -> Result<ExtServer, String> {
    let (listener, bind_ip) = match TcpListener::bind(("127.0.0.2", 0)) {
        Ok(listener) => (listener, "127.0.0.2"),
        Err(_) => (
            TcpListener::bind(("127.0.0.1", 0))
                .map_err(|err| format!("bind failed: {err}"))?,
            "127.0.0.1",
        ),
    };
    let address = listener
        .local_addr()
        .map_err(|err| format!("local_addr failed: {err}"))?;
    let port = address.port();
    let token = random_token();
    let prefix = format!("/s/{token}/");
    let base_prefix = format!("http://{bind_ip}:{port}{prefix}");

    let prefix = Arc::new(prefix);
    let host_header = Arc::new(format!("{bind_ip}:{port}"));
    let queue = ConnQueue::new();
    for worker in 0..SERVER_WORKERS {
        let queue = Arc::clone(&queue);
        let prefix = Arc::clone(&prefix);
        let host_header = Arc::clone(&host_header);
        thread::Builder::new()
            .name(format!("bam-ext-worker-{worker}"))
            .spawn(move || {
                while let Some(stream) = queue.pop() {
                    let _ = handle_extension_connection(stream, &prefix, &host_header);
                }
            })
            .map_err(|err| format!("failed to spawn extension worker: {err}"))?;
    }
    thread::Builder::new()
        .name("bam-ext-server".to_string())
        .spawn(move || {
            for stream in listener.incoming() {
                if let Ok(stream) = stream {
                    queue.push(stream);
                }
            }
        })
        .map_err(|err| format!("failed to spawn extension server thread: {err}"))?;

    Ok(ExtServer { base_prefix })
}

struct RequestHead {
    method: String,
    raw_path: String,
    host: String,
}

fn read_request_head(stream: &mut TcpStream) -> std::io::Result<RequestHead> {
    let mut buf = Vec::with_capacity(1024);
    let mut chunk = [0u8; 1024];
    loop {
        let n = stream.read(&mut chunk)?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
        if buf.windows(4).any(|w| w == b"\r\n\r\n") || buf.len() > 16 * 1024 {
            break;
        }
    }
    let head = String::from_utf8_lossy(&buf).to_string();
    let mut lines = head.lines();
    let mut parts = lines.next().unwrap_or("").split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let raw_path = parts.next().unwrap_or("").to_string();
    let mut host = String::new();
    for line in lines {
        if let Some((name, value)) = line.split_once(':') {
            if name.eq_ignore_ascii_case("host") {
                host = value.trim().to_string();
                break;
            }
        }
    }
    Ok(RequestHead {
        method,
        raw_path,
        host,
    })
}

fn host_matches(host: &str, expected: &str) -> bool {
    host.eq_ignore_ascii_case(expected)
}

fn handle_connection(
    mut stream: TcpStream,
    ui_dir: &PathBuf,
    prefix: &str,
    host_header: &str,
) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;

    let request = read_request_head(&mut stream)?;
    let method = request.method.as_str();
    let raw_path = request.raw_path.as_str();
    let head_only = method == "HEAD";

    if !host_matches(&request.host, host_header) {
        return respond(&mut stream, 400, "Bad Request", "text/plain", b"Bad Request", head_only);
    }
    if method != "GET" && method != "HEAD" {
        return respond(&mut stream, 405, "Method Not Allowed", "text/plain", b"Method Not Allowed", head_only);
    }

    let Some(asset) = bam_core::assets::resolve_request_path(raw_path, prefix) else {
        return respond(&mut stream, 404, "Not Found", "text/plain", b"Not found", head_only);
    };

    match std::fs::read(ui_dir.join(&asset)) {
        Ok(bytes) => {
            let mime = bam_core::assets::mime_for(&asset);
            respond_ui(&mut stream, 200, "OK", mime, &bytes, head_only)
        }
        Err(_) => respond(&mut stream, 404, "Not Found", "text/plain", b"Not found", head_only),
    }
}

fn handle_extension_connection(
    mut stream: TcpStream,
    prefix: &str,
    host_header: &str,
) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;

    let request = read_request_head(&mut stream)?;
    let method = request.method.as_str();
    let head_only = method == "HEAD";
    if !host_matches(&request.host, host_header) {
        return respond(&mut stream, 400, "Bad Request", "text/plain", b"Bad Request", head_only);
    }
    if method != "GET" && method != "HEAD" {
        return respond(&mut stream, 405, "Method Not Allowed", "text/plain", b"Method Not Allowed", head_only);
    }
    if let Some((body, mime)) = super::extensions::serve(&request.raw_path, prefix) {
        return respond(&mut stream, 200, "OK", &mime, &body, head_only);
    }
    respond(&mut stream, 404, "Not Found", "text/plain", b"Not found", head_only)
}

/// Defense-in-depth for the trusted UI document on the loopback origin.
const UI_CSP: &str = "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src 'self'; connect-src 'self'; object-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

fn respond_ui(
    stream: &mut TcpStream,
    status: u16,
    reason: &str,
    mime: &str,
    body: &[u8],
    head_only: bool,
) -> std::io::Result<()> {
    respond_inner(stream, status, reason, mime, body, head_only, Some(UI_CSP))
}

fn respond(
    stream: &mut TcpStream,
    status: u16,
    reason: &str,
    mime: &str,
    body: &[u8],
    head_only: bool,
) -> std::io::Result<()> {
    respond_inner(stream, status, reason, mime, body, head_only, None)
}

fn respond_inner(
    stream: &mut TcpStream,
    status: u16,
    reason: &str,
    mime: &str,
    body: &[u8],
    head_only: bool,
    csp: Option<&str>,
) -> std::io::Result<()> {
    let content_type = if bam_core::assets::is_textual(mime) {
        format!("{mime}; charset=utf-8")
    } else {
        mime.to_string()
    };
    let csp_header = csp
        .map(|value| format!("Content-Security-Policy: {value}\r\nX-Frame-Options: DENY\r\n"))
        .unwrap_or_default();
    let header = format!(
        "HTTP/1.1 {status} {reason}\r\n\
         Content-Type: {content_type}\r\n\
         Content-Length: {}\r\n\
         Cache-Control: no-cache\r\n\
         X-Content-Type-Options: nosniff\r\n\
         Referrer-Policy: no-referrer\r\n\
         {csp_header}\
         Connection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(header.as_bytes())?;
    if !head_only {
        stream.write_all(body)?;
    }
    stream.flush()?;
    let _ = stream.shutdown(std::net::Shutdown::Both);
    Ok(())
}

/// 128-bit cryptographically random token for per-launch URL prefixes.
pub(crate) fn random_token() -> String {
    let mut bytes = [0u8; 16];
    if getrandom::getrandom(&mut bytes).is_err() {
        // Extremely unlikely; retain a non-zero fallback based on time/pid.
        use std::time::{SystemTime, UNIX_EPOCH};
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let pid = std::process::id() as u128;
        let mix = nanos ^ (pid << 64) ^ (pid.rotate_left(37));
        bytes.copy_from_slice(&mix.to_le_bytes());
    }
    let mut out = String::with_capacity(32);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// Public helper for other modules that need a random hex capability token.
pub(crate) fn random_hex(bytes_len: usize) -> String {
    let mut bytes = vec![0u8; bytes_len];
    if getrandom::getrandom(&mut bytes).is_err() {
        // Fallback to the non-crypto mix generator.
        let joined = random_token();
        let mut out = String::new();
        while out.len() < bytes_len * 2 {
            out.push_str(&joined);
        }
        out.truncate(bytes_len * 2);
        return out;
    }
    let mut out = String::with_capacity(bytes_len * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_are_hex_and_distinct() {
        let a = random_token();
        let b = random_token();
        assert_eq!(a.len(), 32);
        assert!(a.bytes().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, b);
        let c = random_hex(16);
        assert_eq!(c.len(), 32);
        assert!(c.bytes().all(|x| x.is_ascii_hexdigit()));
    }

    #[test]
    fn host_header_matching_is_case_insensitive() {
        assert!(host_matches("127.0.0.1:51234", "127.0.0.1:51234"));
        assert!(!host_matches("localhost:51234", "127.0.0.1:51234"));
        assert!(!host_matches("evil.example", "127.0.0.1:51234"));
        assert!(!host_matches("", "127.0.0.1:51234"));
    }
}
