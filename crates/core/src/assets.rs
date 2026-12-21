//! Mapping from UI server request paths to files inside the UI bundle.
//!
//! Pure string logic (no filesystem access) so it can be unit-tested
//! everywhere; the shell turns the returned relative path into bytes.

/// Resolves a request path against the per-launch [`prefix`] (for example
/// `/s/3f9a.../`) and returns the relative asset path.
///
/// * `<prefix>` and `<prefix>index.html` map to `index.html`.
/// * Query strings and fragments are ignored.
/// * Paths that could escape the UI directory (`..`, backslashes, drive
///   letters, empty segments) are rejected with `None`.
pub fn resolve_request_path(request_path: &str, prefix: &str) -> Option<String> {
    let path = request_path.split(['?', '#']).next().unwrap_or("");
    let rest = path.strip_prefix(prefix)?;
    let decoded = percent_decode(rest);
    if decoded.is_empty() {
        return Some("index.html".to_string());
    }
    let valid = decoded.split('/').all(|seg| {
        !seg.is_empty()
                && seg != "."
                && seg != ".."
                // Windows strips trailing dots/spaces from path components;
                // reject them so `.. ` can never be normalised into `..`.
                && !seg.ends_with('.')
                && !seg.ends_with(' ')
    }) && !decoded.contains(['\\', ':', '\0']);
    if !valid {
        return None;
    }
    Some(decoded)
}

/// MIME type for a file in the UI bundle, based on its extension.
pub fn mime_for(path: &str) -> &'static str {
    let ext = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "html" | "htm" => "text/html",
        "js" | "mjs" => "text/javascript",
        "css" => "text/css",
        "json" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "txt" => "text/plain",
        _ => "application/octet-stream",
    }
}

/// True if the MIME type is textual and should be served with `charset=utf-8`.
pub fn is_textual(mime: &str) -> bool {
    mime.starts_with("text/") || matches!(mime, "application/json" | "image/svg+xml")
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_value(bytes[i + 1]), hex_value(bytes[i + 2])) {
                out.push(hi * 16 + lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PREFIX: &str = "/s/secret-token/";

    #[test]
    fn root_maps_to_index() {
        assert_eq!(
            resolve_request_path(PREFIX, PREFIX).as_deref(),
            Some("index.html")
        );
        assert_eq!(
            resolve_request_path("/s/secret-token/index.html", PREFIX).as_deref(),
            Some("index.html")
        );
        assert_eq!(
            resolve_request_path("/s/secret-token/?v=1", PREFIX).as_deref(),
            Some("index.html")
        );
    }

    #[test]
    fn nested_assets_are_resolved() {
        assert_eq!(
            resolve_request_path("/s/secret-token/assets/index-B9Vnq8Bt.js", PREFIX).as_deref(),
            Some("assets/index-B9Vnq8Bt.js")
        );
        assert_eq!(
            resolve_request_path("/s/secret-token/assets/app.css?v=2#top", PREFIX).as_deref(),
            Some("assets/app.css")
        );
    }

    #[test]
    fn percent_encoding_is_decoded() {
        assert_eq!(
            resolve_request_path("/s/secret-token/my%20file.txt", PREFIX).as_deref(),
            Some("my file.txt")
        );
    }

    #[test]
    fn wrong_token_or_prefix_is_rejected() {
        assert_eq!(
            resolve_request_path("/s/other-token/index.html", PREFIX),
            None
        );
        assert_eq!(resolve_request_path("/index.html", PREFIX), None);
        assert_eq!(resolve_request_path("/s/secret-token", PREFIX), None);
        assert_eq!(resolve_request_path("", PREFIX), None);
    }

    #[test]
    fn traversal_is_rejected() {
        assert_eq!(
            resolve_request_path("/s/secret-token/../secret.txt", PREFIX),
            None
        );
        assert_eq!(
            resolve_request_path("/s/secret-token/assets/../../x", PREFIX),
            None
        );
        assert_eq!(
            resolve_request_path("/s/secret-token/%2e%2e/x", PREFIX),
            None
        );
        assert_eq!(
            resolve_request_path("/s/secret-token/a//b.js", PREFIX),
            None
        );
        assert_eq!(
            resolve_request_path("/s/secret-token/C:/Windows/win.ini", PREFIX),
            None
        );
        assert_eq!(
            resolve_request_path("/s/secret-token/a\\b.js", PREFIX),
            None
        );
        assert_eq!(
            resolve_request_path("/s/secret-token/..%20/x", PREFIX),
            None
        );
        assert_eq!(resolve_request_path("/s/secret-token/.../x", PREFIX), None);
        assert_eq!(resolve_request_path("/s/secret-token/a./x", PREFIX), None);
    }

    #[test]
    fn mime_types() {
        assert_eq!(mime_for("index.html"), "text/html");
        assert_eq!(mime_for("assets/index-abc.js"), "text/javascript");
        assert_eq!(mime_for("assets/index-abc.css"), "text/css");
        assert_eq!(mime_for("favicon.svg"), "image/svg+xml");
        assert_eq!(mime_for("unknown.bin"), "application/octet-stream");
        assert_eq!(mime_for("noext"), "application/octet-stream");
    }

    #[test]
    fn textual_types() {
        assert!(is_textual("text/html"));
        assert!(is_textual("text/javascript"));
        assert!(is_textual("application/json"));
        assert!(!is_textual("image/png"));
    }
}
