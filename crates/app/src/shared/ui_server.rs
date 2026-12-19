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

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

/// Handle of the running UI server. Kept alive for the whole process life.
pub struct UiServer {
    /// URL of the UI entry point, e.g. `http://127.0.0.1:51234/s/<token>/index.html`.
    pub base_url: String,
}

/// Starts the UI server on a background thread.
pub fn start(ui_dir: PathBuf) -> Result<UiServer, String> {
    let listener =
        TcpListener::bind(("127.0.0.1", 0)).map_err(|err| format!("bind failed: {err}"))?;
    let port = listener
        .local_addr()
        .map_err(|err| format!("local_addr failed: {err}"))?
        .port();
    let token = random_token();
    let prefix = format!("/s/{token}/");
    let base_url = format!("http://127.0.0.1:{port}{prefix}index.html");

    let dir = Arc::new(ui_dir);
    let prefix = Arc::new(prefix);
    thread::Builder::new()
        .name("bam-ui-server".to_string())
        .spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else {
                    continue;
                };
                let dir = Arc::clone(&dir);
                let prefix = Arc::clone(&prefix);
                // One short-lived thread per request: the UI loads only a
                // handful of assets, and this keeps the accept loop simple.
                let _ = thread::Builder::new()
                    .name("bam-ui-conn".to_string())
                    .spawn(move || {
                        let _ = handle_connection(stream, &dir, &prefix);
                    });
            }
        })
        .map_err(|err| format!("failed to spawn UI server thread: {err}"))?;

    Ok(UiServer { base_url })
}

fn handle_connection(
    mut stream: TcpStream,
    ui_dir: &PathBuf,
    prefix: &str,
) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;

    // Read the request head (we never need a body for GET/HEAD).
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

    let head = String::from_utf8_lossy(&buf);
    let mut parts = head.lines().next().unwrap_or("").split_whitespace();
    let method = parts.next().unwrap_or("");
    let raw_path = parts.next().unwrap_or("");

    if method != "GET" && method != "HEAD" {
        return respond(&mut stream, 405, "Method Not Allowed", "text/plain", b"Method Not Allowed", method == "HEAD");
    }

    // Extension pages and assets (shim, metadata, popups, background pages,
    // content script files) are served from the profile's extensions folder.
    let path_only = raw_path.split('?').next().unwrap_or(raw_path);
    if let Some((body, mime)) = super::extensions::serve(path_only, prefix) {
        return respond(&mut stream, 200, "OK", &mime, &body, method == "HEAD");
    }

    let Some(asset) = bam_core::assets::resolve_request_path(raw_path, prefix) else {
        return respond(&mut stream, 404, "Not Found", "text/plain", b"Not found", method == "HEAD");
    };

    match std::fs::read(ui_dir.join(&asset)) {
        Ok(bytes) => {
            let mime = bam_core::assets::mime_for(&asset);
            respond(&mut stream, 200, "OK", mime, &bytes, method == "HEAD")
        }
        Err(_) => respond(&mut stream, 404, "Not Found", "text/plain", b"Not found", method == "HEAD"),
    }
}

fn respond(
    stream: &mut TcpStream,
    status: u16,
    reason: &str,
    mime: &str,
    body: &[u8],
    head_only: bool,
) -> std::io::Result<()> {
    let content_type = if bam_core::assets::is_textual(mime) {
        format!("{mime}; charset=utf-8")
    } else {
        mime.to_string()
    };
    let header = format!(
        "HTTP/1.1 {status} {reason}\r\n\
         Content-Type: {content_type}\r\n\
         Content-Length: {}\r\n\
         Cache-Control: no-cache\r\n\
         X-Content-Type-Options: nosniff\r\n\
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

/// 128 random-ish bits from the per-process `RandomState` keys plus a
/// time/pid/counter mix. Good enough to keep other local processes from
/// guessing the UI URL (it is not a cryptographic secret).
fn random_token() -> String {
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};
    use std::time::{SystemTime, UNIX_EPOCH};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let pid = std::process::id() as u64;
    let seq = COUNTER.fetch_add(1, Ordering::SeqCst);

    let mut out = String::with_capacity(32);
    for round in 0u64..2 {
        let state = RandomState::new();
        let mut hasher = state.build_hasher();
        hasher.write_u64(nanos ^ round.rotate_left(19));
        hasher.write_u64(pid.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ seq);
        hasher.write_u128(std::time::UNIX_EPOCH.elapsed().map(|d| d.as_nanos()).unwrap_or(0));
        out.push_str(&format!("{:016x}", hasher.finish()));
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
    }
}
