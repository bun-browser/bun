//! Omnibox input interpretation: search query vs. URL.

use std::fmt::Write as _;

use crate::settings::SearchEngine;

/// Internal URL of the new-tab page (rendered by the UI browser, no content
/// browser is attached to such a tab).
pub const NEWTAB_URL: &str = "bun://newtab";

/// Internal URL of the support/donate page (rendered by the UI browser, no
/// content browser is attached to such a tab).
pub const DONATE_URL: &str = "bun://donate";

/// Search URL prefix of the default engine (Google; see [`SearchEngine`]).
pub const SEARCH_URL: &str = SearchEngine::Google.search_prefix();

/// Turns whatever the user typed in the omnibox into a URL to load, searching
/// with the default engine ([`SearchEngine::Google`]). See
/// [`normalize_input_with`] for the engine-aware variant.
pub fn normalize_input(input: &str) -> Option<String> {
    normalize_input_with(input, SearchEngine::default())
}

/// Turns whatever the user typed in the omnibox into a URL to load.
///
/// * `bun://newtab` (and a few spellings) maps to [`NEWTAB_URL`].
/// * Explicit `http`, `https`, `bun` and `file` schemes are kept (scheme is
///   lower-cased). Any other scheme is treated as a search query, so
///   `javascript:...` never reaches the network stack as a URL.
/// * `localhost`, loopback / IPv4 hosts get `http://`.
/// * Host-like tokens (`example.com/path`) get `https://`.
/// * Everything else is a web search through `engine`.
///
/// Returns `None` only for blank input.
pub fn normalize_input_with(input: &str, engine: SearchEngine) -> Option<String> {
    let s = input.trim();
    if s.is_empty() {
        return None;
    }

    let lower = s.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "bun://newtab" | "bun://new-tab" | "bun://newtab/" | "bun://"
    ) {
        return Some(NEWTAB_URL.to_string());
    }
    if matches!(lower.as_str(), "bun://donate" | "bun://donate/") {
        return Some(DONATE_URL.to_string());
    }

    if let Some(pos) = s.find("://") {
        let scheme = &lower[..pos];
        if is_valid_scheme(scheme) {
            return Some(match scheme {
                "http" | "https" | "bun" | "file" => format!("{scheme}{}", &s[pos..]),
                _ => search_url(s, engine),
            });
        }
    }

    if !s.chars().any(char::is_whitespace) {
        let authority = s.split(['/', '?', '#']).next().unwrap_or("");
        let host_port = authority.rsplit('@').next().unwrap_or(authority);
        let host = host_port.split(':').next().unwrap_or(host_port);

        if host.eq_ignore_ascii_case("localhost") || is_ipv4(host) {
            return Some(format!("http://{s}"));
        }

        if is_hostname_like(host) {
            return Some(format!("https://{s}"));
        }
    }

    Some(search_url(s, engine))
}

/// Lower-cased hostname of an http(s) URL (without port or user info);
/// `None` for other schemes and malformed input. IPv6 literals keep brackets.
pub fn host_of(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host_port = authority.rsplit('@').next().unwrap_or(authority);
    let host = if host_port.starts_with('[') {
        match host_port.find(']') {
            Some(end) => &host_port[..=end],
            None => host_port,
        }
    } else {
        host_port.split(':').next().unwrap_or(host_port)
    };
    if host.is_empty() {
        None
    } else {
        Some(host.to_ascii_lowercase())
    }
}

/// Registrable-domain approximation used as the per-site shield key:
/// `www.example.com` and `news.example.com` -> `example.com`,
/// `news.bbc.co.uk` -> `bbc.co.uk`. IP literals and single-label hosts
/// (localhost) are returned unchanged.
pub fn site_key_of(url: &str) -> Option<String> {
    host_of(url).map(|host| site_key_from_host(&host))
}

/// See [`site_key_of`].
pub fn site_key_from_host(host: &str) -> String {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if host.starts_with('[') || is_ipv4(&host) || !host.contains('.') {
        return host;
    }
    let labels: Vec<&str> = host.split('.').collect();
    if labels.len() <= 2 {
        return host;
    }
    // Common two-level public suffixes: take three labels instead of two.
    const SECOND_LEVEL: &[&str] = &[
        "co", "com", "net", "org", "gov", "ac", "edu", "or", "ne", "go", "gob", "nic", "mil", "sch",
    ];
    let last = labels[labels.len() - 1];
    let second_last = labels[labels.len() - 2];
    let take = if last.len() == 2 && SECOND_LEVEL.contains(&second_last) {
        3
    } else {
        2
    };
    let take = take.min(labels.len());
    labels[labels.len() - take..].join(".")
}

fn search_url(query: &str, engine: SearchEngine) -> String {
    let mut out = String::from(engine.search_prefix());
    for byte in query.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            b' ' => out.push('+'),
            _ => {
                let _ = write!(out, "%{byte:02X}");
            }
        }
    }
    out
}

fn is_valid_scheme(scheme: &str) -> bool {
    let mut chars = scheme.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}

fn is_ipv4(host: &str) -> bool {
    let mut parts = host.split('.');
    let mut count = 0;
    for part in parts.by_ref() {
        count += 1;
        if part.is_empty() || part.len() > 3 || !part.bytes().all(|b| b.is_ascii_digit()) {
            return false;
        }
        if part.parse::<u16>().map(|n| n > 255).unwrap_or(true) {
            return false;
        }
    }
    count == 4
}

/// `example.com`, `sub.example.co.uk`: a dot-separated name whose last label
/// looks like a TLD (at least two characters, not purely numeric).
fn is_hostname_like(host: &str) -> bool {
    if host.len() > 253 || !host.contains('.') || host.starts_with('.') || host.ends_with('.') {
        return false;
    }
    let labels: Vec<&str> = host.split('.').collect();
    if labels.iter().any(|l| l.is_empty() || l.len() > 63) {
        return false;
    }
    let tld = labels[labels.len() - 1];
    let tld_ok = (tld.len() >= 2 && tld.bytes().all(|b| b.is_ascii_alphabetic()))
        || (tld.starts_with("xn--") && tld.len() > 4);
    if !tld_ok {
        return false;
    }
    // Reject things like "1.5" or "3.14.15" where every label is numeric.
    !labels.iter().all(|l| l.bytes().all(|b| b.is_ascii_digit()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blank_input_is_ignored() {
        assert_eq!(normalize_input(""), None);
        assert_eq!(normalize_input("   \t\n "), None);
    }

    #[test]
    fn newtab_spellings() {
        for input in ["bun://newtab", "  BUN://NewTab ", "bun://new-tab", "bun://"] {
            assert_eq!(
                normalize_input(input).as_deref(),
                Some(NEWTAB_URL),
                "{input}"
            );
        }
    }

    #[test]
    fn donate_spellings() {
        for input in ["bun://donate", "  BUN://Donate ", "bun://donate/"] {
            assert_eq!(
                normalize_input(input).as_deref(),
                Some(DONATE_URL),
                "{input}"
            );
        }
    }

    #[test]
    fn explicit_schemes_are_kept() {
        assert_eq!(
            normalize_input("https://example.com/a?b=1").unwrap(),
            "https://example.com/a?b=1"
        );
        assert_eq!(
            normalize_input("HTTP://Example.com/Path").unwrap(),
            "http://Example.com/Path"
        );
        assert_eq!(
            normalize_input("file:///C:/tmp/a.html").unwrap(),
            "file:///C:/tmp/a.html"
        );
    }

    #[test]
    fn dangerous_schemes_become_searches() {
        let out = normalize_input("javascript:alert(1)").unwrap();
        assert!(out.starts_with(SEARCH_URL), "{out}");
        let out = normalize_input("data:text/html,<h1>x</h1>").unwrap();
        assert!(out.starts_with(SEARCH_URL), "{out}");
    }

    #[test]
    fn bare_host_gets_https() {
        assert_eq!(
            normalize_input("example.com").unwrap(),
            "https://example.com"
        );
        assert_eq!(
            normalize_input("example.com/path?q=1").unwrap(),
            "https://example.com/path?q=1"
        );
        assert_eq!(
            normalize_input("rust-lang.org/book").unwrap(),
            "https://rust-lang.org/book"
        );
        assert_eq!(
            normalize_input("sub.example.co.uk").unwrap(),
            "https://sub.example.co.uk"
        );
    }

    #[test]
    fn local_hosts_get_http() {
        assert_eq!(normalize_input("localhost").unwrap(), "http://localhost");
        assert_eq!(
            normalize_input("localhost:3000").unwrap(),
            "http://localhost:3000"
        );
        assert_eq!(
            normalize_input("localhost/api/v1").unwrap(),
            "http://localhost/api/v1"
        );
        assert_eq!(
            normalize_input("127.0.0.1:8080/x").unwrap(),
            "http://127.0.0.1:8080/x"
        );
        assert_eq!(
            normalize_input("192.168.1.1").unwrap(),
            "http://192.168.1.1"
        );
    }

    #[test]
    fn paths_on_localhost_are_not_treated_as_hosts() {
        // "user" is a path, not userinfo: host is still localhost.
        assert_eq!(
            normalize_input("localhost/user@example.com").unwrap(),
            "http://localhost/user@example.com"
        );
    }

    #[test]
    fn search_queries() {
        assert_eq!(
            normalize_input("hello world").unwrap(),
            "https://www.google.com/search?q=hello+world"
        );
        assert_eq!(
            normalize_input("what is rust?").unwrap(),
            "https://www.google.com/search?q=what+is+rust%3F"
        );
        assert!(normalize_input("1.5").unwrap().starts_with(SEARCH_URL));
        assert!(normalize_input("c++").unwrap().starts_with(SEARCH_URL));
        assert!(normalize_input("a.1").unwrap().starts_with(SEARCH_URL));
        assert!(normalize_input("foo.").unwrap().starts_with(SEARCH_URL));
        assert!(normalize_input(".foo").unwrap().starts_with(SEARCH_URL));
    }

    #[test]
    fn every_search_engine_builds_its_own_url() {
        let cases = [
            (
                SearchEngine::Google,
                "https://www.google.com/search?q=hello+world",
            ),
            (
                SearchEngine::DuckDuckGo,
                "https://duckduckgo.com/?q=hello+world",
            ),
            (
                SearchEngine::Startpage,
                "https://www.startpage.com/sp/search?query=hello+world",
            ),
            (
                SearchEngine::Swisscows,
                "https://swisscows.com/en/web?query=hello+world",
            ),
            (
                SearchEngine::Perplexity,
                "https://www.perplexity.ai/search?q=hello+world",
            ),
            (
                SearchEngine::YahooJapan,
                "https://search.yahoo.co.jp/search?p=hello+world",
            ),
        ];
        for (engine, expected) in cases {
            assert_eq!(
                normalize_input_with("hello world", engine).as_deref(),
                Some(expected)
            );
            // URLs are never turned into searches, whichever engine is active.
            assert_eq!(
                normalize_input_with("example.com/x", engine).as_deref(),
                Some("https://example.com/x")
            );
        }
        // Dangerous schemes are searched with the chosen engine too.
        let out = normalize_input_with("javascript:alert(1)", SearchEngine::Startpage).unwrap();
        assert!(
            out.starts_with(SearchEngine::Startpage.search_prefix()),
            "{out}"
        );
    }

    #[test]
    fn long_or_invalid_hostnames_are_searches() {
        assert!(normalize_input("a".repeat(260).as_str())
            .unwrap()
            .starts_with(SEARCH_URL));
        assert!(normalize_input("exa mple.com")
            .unwrap()
            .starts_with(SEARCH_URL));
    }

    #[test]
    fn host_extraction() {
        assert_eq!(
            host_of("https://www.Example.com:8443/path?x=1").as_deref(),
            Some("www.example.com")
        );
        assert_eq!(
            host_of("http://user@sub.example.org/a").as_deref(),
            Some("sub.example.org")
        );
        assert_eq!(host_of("https://[::1]:8080/x").as_deref(), Some("[::1]"));
        assert_eq!(
            host_of("https://example.com").as_deref(),
            Some("example.com")
        );
        assert_eq!(host_of("bun://newtab"), None);
        assert_eq!(host_of("file:///C:/x.html"), None);
        assert_eq!(host_of("not a url"), None);
    }

    #[test]
    fn site_keys_strip_subdomains_and_handle_two_level_suffixes() {
        assert_eq!(
            site_key_of("https://www.example.com/x").as_deref(),
            Some("example.com")
        );
        assert_eq!(
            site_key_of("https://news.example.com/").as_deref(),
            Some("example.com")
        );
        assert_eq!(
            site_key_of("https://news.bbc.co.uk/story").as_deref(),
            Some("bbc.co.uk")
        );
        assert_eq!(
            site_key_of("https://example.com/").as_deref(),
            Some("example.com")
        );
        assert_eq!(
            site_key_of("http://localhost:3000/").as_deref(),
            Some("localhost")
        );
        assert_eq!(
            site_key_of("http://127.0.0.1:8080/").as_deref(),
            Some("127.0.0.1")
        );
        assert_eq!(
            site_key_of("http://192.168.1.20/").as_deref(),
            Some("192.168.1.20")
        );
        assert_eq!(site_key_of("bun://newtab"), None);
    }

    #[test]
    fn unicode_search_is_percent_encoded_utf8() {
        let out = normalize_input("привет").unwrap();
        assert!(out.starts_with(SEARCH_URL));
        assert!(out.contains("%D0%BF"), "{out}");
    }
}
