//! Bookmarks, history and downloads: persistent stores, IPC handlers and
//! download bookkeeping shared with CEF's DownloadHandler in `host.rs`.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use cef::*;
use bam_core::library::{
    append_history, clear_history, load_history, prune_history, remove_history_entry, BookmarkIcons,
    Bookmarks, DownloadRecord, Downloads, HistoryEntry, BOOKMARK_ICONS_FILE, HISTORY_KEEP_ENTRIES,
    HISTORY_MAX_BYTES,
};
use bam_ipc::{BookmarkInfo, DownloadInfo, HistoryEntryInfo, ShellEvent};

use super::tabs::WindowId;
use super::{bridge, host, tabs, window};

const HISTORY_PAGE_LIMIT: usize = 1000;
const DOWNLOAD_EMIT_INTERVAL: Duration = Duration::from_millis(150);

static DOWNLOADS: Mutex<Option<Downloads>> = Mutex::new(None);
static LAST_DOWNLOAD_EMIT: Mutex<Option<Instant>> = Mutex::new(None);
static LAST_VISIT: Mutex<Option<(String, i64)>> = Mutex::new(None);

fn root() -> PathBuf {
    bam_core::ProfilePaths::active().root.clone()
}

pub fn bookmarks_path() -> PathBuf {
    root().join("bookmarks.json")
}

pub fn bookmark_icons_path() -> PathBuf {
    root().join(BOOKMARK_ICONS_FILE)
}

/// Loads bookmarks plus the separate icon cache, migrating legacy inline
/// icons out of `bookmarks.json` once (then rewriting the tiny titles file
/// without base64 payloads).
fn load_bookmarks_and_icons() -> (Bookmarks, BookmarkIcons) {
    let bpath = bookmarks_path();
    let ipath = bookmark_icons_path();
    let mut bookmarks = Bookmarks::load(&bpath);
    let mut icons = BookmarkIcons::load(&ipath);
    let mut icons_changed = false;
    for bookmark in &bookmarks.items {
        if let Some(icon) = bookmark.icon.as_deref() {
            if icons.get(&bookmark.url).is_none() && icons.set(&bookmark.url, Some(icon)) {
                icons_changed = true;
            }
        }
    }
    if icons_changed {
        if let Err(err) = icons.save(&ipath) {
            host::host_log(&format!("bookmark icons save failed: {err}"));
            // Keep inline legacy icons untouched if the cache couldn't be
            // persisted, so no icon is lost.
            return (bookmarks, BookmarkIcons::load(&ipath));
        }
    }
    if bookmarks.items.iter().any(|b| b.icon.is_some()) {
        for bookmark in &mut bookmarks.items {
            bookmark.icon = None;
        }
        if let Err(err) = bookmarks.save(&bpath) {
            host::host_log(&format!("bookmarks save failed: {err}"));
        }
    }
    (bookmarks, icons)
}

fn save_icons_if_changed(icons: &BookmarkIcons, changed: bool) {
    if !changed {
        return;
    }
    if let Err(err) = icons.save(&bookmark_icons_path()) {
        host::host_log(&format!("bookmark icons save failed: {err}"));
    }
}

pub fn history_path() -> PathBuf {
    root().join("history.jsonl")
}

pub fn downloads_path() -> PathBuf {
    root().join("downloads.json")
}

fn unix_now() -> i64 {
    bam_transfer::unix_now()
}

// ── Bookmarks ───────────────────────────────────────────────────────────

pub fn emit_bookmarks() {
    let (bookmarks, icons) = load_bookmarks_and_icons();
    bridge::broadcast(ShellEvent::BookmarksChanged {
        bookmarks: bookmarks
            .items
            .iter()
            .map(|bookmark| BookmarkInfo {
                id: bookmark.id,
                title: bookmark.title.clone(),
                url: bookmark.url.clone(),
                created_at: bookmark.created_at,
                icon: icons.get(&bookmark.url).map(str::to_string),
            })
            .collect(),
    });
}

// ── Site icons (separate bookmark-icons.json cache, data: URLs) ─────────

/// Largest accepted favicon payload in raw bytes.
const MAX_ICON_BYTES: usize = 32 * 1024;
/// How many recently reported page icons are kept in memory.
const PAGE_ICON_LIMIT: usize = 128;

/// `(page url, icon url)` reported by content pages (`<link rel="icon">`).
static PAGE_ICONS: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());
/// `(bookmark id, url)` pairs we already attempted to fetch this session, so
/// broken sites are not retried on every popup open.
static ICON_ATTEMPTS: Mutex<Vec<(u64, String)>> = Mutex::new(Vec::new());

/// Remembers the icon URL declared by a loaded page (sent by the content-side
/// `pageIcon` query). Only http(s) and small `data:image/` URLs are accepted.
pub fn remember_page_icon(page_url: &str, icon_url: &str) {
    let icon_url = icon_url.trim();
    if page_url.is_empty() || icon_url.is_empty() || icon_url.len() > 2048 {
        return;
    }
    let valid = icon_url.starts_with("http://")
        || icon_url.starts_with("https://")
        || icon_url.starts_with("data:image/");
    if !valid {
        return;
    }
    if let Ok(mut guard) = PAGE_ICONS.lock() {
        guard.retain(|(url, _)| url != page_url);
        guard.push((page_url.to_string(), icon_url.to_string()));
        if guard.len() > PAGE_ICON_LIMIT {
            let overflow = guard.len() - PAGE_ICON_LIMIT;
            guard.drain(..overflow);
        }
    }
}

fn page_icon_for(page_url: &str) -> Option<String> {
    PAGE_ICONS.lock().ok().and_then(|guard| {
        guard
            .iter()
            .rev()
            .find(|(url, _)| url == page_url)
            .map(|(_, icon)| icon.clone())
    })
}

fn icon_origin(page_url: &str) -> Option<String> {
    let (scheme, rest) = page_url.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next()?;
    if authority.is_empty() {
        return None;
    }
    Some(format!("{scheme}://{authority}/"))
}

fn base64_encode(data: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((data.len() + 2) / 3 * 4);
    for chunk in data.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((n >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(n & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

/// Detects a supported image type from its leading bytes.
fn sniff_image_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.len() >= 8 && bytes[..8] == [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A] {
        return Some("image/png");
    }
    if bytes.len() >= 4 && bytes[..4] == [0x00, 0x00, 0x01, 0x00] {
        return Some("image/x-icon");
    }
    if bytes.len() >= 3 && bytes[..3] == [0xFF, 0xD8, 0xFF] {
        return Some("image/jpeg");
    }
    if bytes.len() >= 6 && (&bytes[..6] == b"GIF87a" || &bytes[..6] == b"GIF89a") {
        return Some("image/gif");
    }
    if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some("image/webp");
    }
    let head = &bytes[..bytes.len().min(512)];
    let text = String::from_utf8_lossy(head).trim_start().to_ascii_lowercase();
    if text.starts_with("<svg") || (text.starts_with("<?xml") && text.contains("<svg")) {
        return Some("image/svg+xml");
    }
    None
}

fn icon_data_url(bytes: &[u8]) -> Option<String> {
    if bytes.is_empty() || bytes.len() > MAX_ICON_BYTES {
        return None;
    }
    let mime = sniff_image_mime(bytes)?;
    Some(format!("data:{mime};base64,{}", base64_encode(bytes)))
}

fn url_authority(url: &str) -> Option<(String, String, String)> {
    let (scheme, rest) = url.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next()?;
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    let (host, port) = if let Some(stripped) = authority.strip_prefix('[') {
        let end = stripped.find(']')?;
        let host = format!("[{}]", &stripped[..end]);
        let port = stripped[end + 1..]
            .strip_prefix(':')
            .unwrap_or("")
            .to_string();
        (host, port)
    } else if let Some((h, p)) = authority.rsplit_once(':') {
        if !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()) {
            (h.to_string(), p.to_string())
        } else {
            (authority.to_string(), String::new())
        }
    } else {
        (authority.to_string(), String::new())
    };
    Some((scheme, host.to_ascii_lowercase(), port))
}

fn is_private_ip(ip: std::net::IpAddr) -> bool {
    use std::net::IpAddr;
    match ip {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_multicast()
                || v4.is_broadcast()
                || o[0] == 0
                || (o[0] == 100 && (o[1] & 0xc0) == 64) // 100.64.0.0/10 CGNAT
        }
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_private_ip(std::net::IpAddr::V4(v4));
            }
            let seg = v6.segments();
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || (seg[0] & 0xfe00) == 0xfc00 // ULA fc00::/7
                || (seg[0] & 0xffc0) == 0xfe80 // link-local fe80::/10
        }
    }
}

/// True if `host` is a local/private target (literal IP, common local name,
/// or a hostname resolving to a private address).
pub(crate) fn host_is_local_or_private(host: &str) -> bool {
    let bare = host.trim_start_matches('[').trim_end_matches(']').to_ascii_lowercase();
    if bare == "localhost"
        || bare.ends_with(".localhost")
        || bare.ends_with(".local")
        || bare.ends_with(".internal")
    {
        return true;
    }
    if let Ok(ip) = bare.parse::<std::net::IpAddr>() {
        return is_private_ip(ip);
    }
    // Resolve through Bam's active resolver (DoH / system) instead of the
    // system DNS directly: a `to_socket_addrs()` here would leak the queried
    // hostname into the OS resolver even when DoH is enabled.
    match super::net_router::resolve_host(&bare) {
        Some(Ok(ips)) => ips.into_iter().any(is_private_ip),
        _ => false,
    }
}

/// A page may point its favicon to a third-party CDN, but a public site must
/// not be able to make Bam issue requests to localhost/private-network hosts.
fn icon_url_allowed(page_url: &str, icon_url: &str) -> bool {
    let Some((_, icon_host, _)) = url_authority(icon_url) else {
        return false;
    };
    if let Some((_, page_host, _)) = url_authority(page_url) {
        if icon_host == page_host {
            return true;
        }
    }
    !host_is_local_or_private(&icon_host)
}

/// Resolves the icon for `page_url`: remembered page icon first, then
/// `<origin>/favicon.ico`. Runs on a background worker thread.
fn fetch_icon(page_url: &str) -> Option<String> {
    let mut candidates: Vec<String> = Vec::new();
    if let Some(icon) = page_icon_for(page_url) {
        if icon.starts_with("data:image/") {
            if icon.len() <= MAX_ICON_BYTES * 2 {
                return Some(icon);
            }
        } else if icon.starts_with("http://") || icon.starts_with("https://") {
            if icon_url_allowed(page_url, &icon) {
                candidates.push(icon);
            }
        }
    }
    if let Some(origin) = icon_origin(page_url) {
        let fallback = format!("{origin}favicon.ico");
        if !candidates.contains(&fallback) && icon_url_allowed(page_url, &fallback) {
            candidates.push(fallback);
        }
    }
    for candidate in candidates {
        if let Ok(bytes) = super::http::get_checked(&candidate, MAX_ICON_BYTES, |target| {
            icon_url_allowed(page_url, target)
        }) {
            if let Some(url) = icon_data_url(&bytes) {
                return Some(url);
            }
        }
    }
    None
}

wrap_task! {
    struct SetBookmarkIconTask {
        id: u64,
        url: String,
        icon: Option<String>,
    }

    impl Task {
        fn execute(&self) {
            let Some(icon) = &self.icon else {
                return;
            };
            let bookmarks = Bookmarks::load(&bookmarks_path());
            let Some(bookmark) = bookmarks.items.iter().find(|b| b.id == self.id) else {
                return;
            };
            if bookmark.url != self.url {
                return;
            }
            // Only the small icon cache is rewritten, never bookmarks.json.
            let mut icons = BookmarkIcons::load(&bookmark_icons_path());
            if icons.set(&self.url, Some(icon)) {
                if let Err(err) = icons.save(&bookmark_icons_path()) {
                    host::host_log(&format!("bookmark icons save failed: {err}"));
                    return;
                }
                host::host_log("bookmark icon cached");
                emit_bookmarks();
            }
        }
    }
}

/// Starts background favicon lookups for the given `(id, url)` pairs that have
/// not been attempted yet this session.
fn schedule_icon_fetches(targets: Vec<(u64, String)>) {
    let mut todo = Vec::new();
    for (id, url) in targets {
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            continue;
        }
        let attempt = {
            let Ok(mut guard) = ICON_ATTEMPTS.lock() else {
                return;
            };
            if guard.iter().any(|(bid, burl)| *bid == id && *burl == url) {
                false
            } else {
                guard.push((id, url.clone()));
                true
            }
        };
        if attempt {
            todo.push((id, url));
        }
    }
    if todo.is_empty() {
        return;
    }
    let spawn = std::thread::Builder::new()
        .name("bam-bookmark-icons".to_string())
        .spawn(move || {
            // Fetch several bookmarks at once (bounded fan-out) using the
            // shared WinHTTP session, then deliver each icon to the UI thread.
            let workers = todo.len().clamp(1, 4);
            std::thread::scope(|scope| {
                for worker in 0..workers {
                    let chunk: Vec<(u64, String)> = todo
                        .iter()
                        .skip(worker)
                        .step_by(workers)
                        .cloned()
                        .collect();
                    scope.spawn(move || {
                        for (id, url) in chunk {
                            let icon = fetch_icon(&url);
                            let mut task = SetBookmarkIconTask::new(id, url, icon);
                            post_task(ThreadId::UI, Some(&mut task));
                        }
                    });
                }
            });
        });
    if let Err(err) = spawn {
        host::host_log(&format!("bookmark icon worker failed: {err}"));
    }
}

/// Fetches icons for existing bookmarks that were saved before icons were
/// cached (or by an older Bam version). Called when the bookmarks window opens.
pub fn ensure_bookmark_icons() {
    let (bookmarks, icons) = load_bookmarks_and_icons();
    let targets: Vec<(u64, String)> = bookmarks
        .items
        .iter()
        .filter(|b| icons.get(&b.url).is_none())
        .map(|b| (b.id, b.url.clone()))
        .collect();
    schedule_icon_fetches(targets);
}

/// Adds the active page of `window` to bookmarks or removes it if it is
/// already there.
pub fn toggle_bookmark_active(window: WindowId) {
    let Some((url, title)) = tabs::active_web_page(window) else {
        return;
    };
    let path = bookmarks_path();
    let (mut bookmarks, mut icons) = load_bookmarks_and_icons();
    let added = bookmarks.toggle(&url, &title, unix_now());
    if let Err(err) = bookmarks.save(&path) {
        host::host_log(&format!("bookmarks save failed: {err}"));
        return;
    }
    if !added {
        let changed = icons.set(&url, None);
        save_icons_if_changed(&icons, changed);
    }
    host::host_log(&format!(
        "bookmark {}",
        if added { "added" } else { "removed" }
    ));
    emit_bookmarks();
    if added {
        if let Some(bookmark) = bookmarks.find_by_url(&url) {
            schedule_icon_fetches(vec![(bookmark.id, bookmark.url.clone())]);
        }
    }
}

pub fn remove_bookmark(id: u64) {
    let path = bookmarks_path();
    let (mut bookmarks, mut icons) = load_bookmarks_and_icons();
    let removed_url = bookmarks
        .items
        .iter()
        .find(|b| b.id == id)
        .map(|b| b.url.clone());
    if bookmarks.remove(id) {
        let _ = bookmarks.save(&path);
        if let Some(url) = removed_url {
            let changed = icons.set(&url, None);
            save_icons_if_changed(&icons, changed);
        }
        emit_bookmarks();
    }
}

pub fn rename_bookmark(id: u64, title: &str) {
    let title = title.trim();
    if title.is_empty() {
        return;
    }
    let path = bookmarks_path();
    let (mut bookmarks, _icons) = load_bookmarks_and_icons();
    if bookmarks.rename(id, title) {
        let _ = bookmarks.save(&path);
        emit_bookmarks();
    }
}

// ── History ─────────────────────────────────────────────────────────────

pub fn emit_history() {
    let entries = load_history(&history_path(), HISTORY_PAGE_LIMIT);
    bridge::broadcast(ShellEvent::HistoryChanged {
        entries: entries
            .into_iter()
            .map(|entry| HistoryEntryInfo {
                url: entry.url,
                title: entry.title,
                visited_at: entry.visited_at,
            })
            .collect(),
    });
}

/// Records a finished page visit (web pages only, deduplicated per URL within
/// a short window so redirects/title updates do not flood the log).
pub fn record_visit(url: &str, title: &str) {
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return;
    }
    let title = title.trim();
    let page_title = title;
    let title = if title.is_empty() { url } else { title };
    // Keep automatically-titled bookmarks in sync with the visited page and
    // lazily fetch missing icons for bookmarked sites.
    if !page_title.is_empty() {
        let path = bookmarks_path();
        let raw = Bookmarks::load(&path);
        // Avoid reading the (potentially larger) icon cache on every ordinary
        // page visit: only bookmarked URLs or legacy inline icons need it.
        let needs_icons =
            raw.find_by_url(url).is_some() || raw.items.iter().any(|b| b.icon.is_some());
        let (mut bookmarks, icons) = if needs_icons {
            load_bookmarks_and_icons()
        } else {
            (raw, BookmarkIcons::default())
        };
        let changed = bookmarks.update_auto_title(url, page_title);
        let missing_icon = bookmarks
            .find_by_url(url)
            .filter(|b| icons.get(&b.url).is_none())
            .map(|b| (b.id, b.url.clone()));
        if changed {
            if let Err(err) = bookmarks.save(&path) {
                host::host_log(&format!("bookmarks save failed: {err}"));
            } else {
                emit_bookmarks();
            }
        }
        if let Some(target) = missing_icon {
            schedule_icon_fetches(vec![target]);
        }
    }
    let now = unix_now();
    if let Ok(mut last) = LAST_VISIT.lock() {
        if let Some((last_url, last_at)) = last.as_ref() {
            if last_url == url && now - *last_at <= 10 {
                return;
            }
        }
        *last = Some((url.to_string(), now));
    }
    let path = history_path();
    let entry = HistoryEntry {
        url: url.to_string(),
        title: title.to_string(),
        visited_at: now,
    };
    if let Err(err) = append_history(&path, &entry) {
        host::host_log(&format!("history append failed: {err}"));
        return;
    }
    let _ = prune_history(&path, HISTORY_MAX_BYTES, HISTORY_KEEP_ENTRIES);
}

pub fn remove_history_entry_cmd(url: &str, visited_at: i64) {
    if let Err(err) = remove_history_entry(&history_path(), url, visited_at) {
        host::host_log(&format!("history remove failed: {err}"));
    }
    emit_history();
}

pub fn clear_history_cmd() {
    if let Err(err) = clear_history(&history_path()) {
        host::host_log(&format!("history clear failed: {err}"));
    }
    emit_history();
}

// ── Downloads ───────────────────────────────────────────────────────────

fn with_downloads<R>(f: impl FnOnce(&mut Downloads) -> R) -> R {
    let mut guard = DOWNLOADS.lock().unwrap_or_else(|p| p.into_inner());
    if guard.is_none() {
        *guard = Some(Downloads::load(&downloads_path()));
    }
    f(guard.as_mut().expect("downloads initialised"))
}

fn save_downloads(downloads: &Downloads) {
    if let Err(err) = downloads.save(&downloads_path()) {
        host::host_log(&format!("downloads save failed: {err}"));
    }
}

fn download_info(record: &DownloadRecord) -> DownloadInfo {
    let percent = if record.state == "completed" {
        100
    } else if record.total_bytes > 0 {
        ((record.received_bytes.min(record.total_bytes) as f64 / record.total_bytes as f64) * 100.0)
            .round() as i32
    } else {
        0
    };
    DownloadInfo {
        id: record.id,
        url: record.url.clone(),
        filename: record.filename.clone(),
        path: record.path.clone(),
        total_bytes: record.total_bytes,
        received_bytes: record.received_bytes,
        percent,
        state: record.state.clone(),
        started_at: record.started_at,
        finished_at: record.finished_at,
    }
}

pub fn emit_downloads() {
    let items = with_downloads(|downloads| downloads.items.iter().map(download_info).collect());
    bridge::broadcast(ShellEvent::DownloadsChanged { downloads: items });
}

fn downloads_dir() -> PathBuf {
    #[cfg(not(target_os = "windows"))]
    {
        // XDG user dirs: `user-dirs.dirs` maps XDG_DOWNLOAD_DIR to a path.
        if let Ok(home) = std::env::var("HOME") {
            let config = std::env::var("XDG_CONFIG_HOME")
                .map(PathBuf::from)
                .unwrap_or_else(|_| PathBuf::from(&home).join(".config"));
            if let Ok(text) = std::fs::read_to_string(config.join("user-dirs.dirs")) {
                for line in text.lines() {
                    let line = line.trim();
                    if let Some(rest) = line.strip_prefix("XDG_DOWNLOAD_DIR=") {
                        let value = rest.trim().trim_matches('"');
                        let path = value
                            .strip_prefix("$HOME/")
                            .map(|sub| PathBuf::from(&home).join(sub))
                            .unwrap_or_else(|| PathBuf::from(value));
                        if path.is_dir() {
                            return path;
                        }
                    }
                }
            }
            let dir = PathBuf::from(&home).join("Downloads");
            if dir.is_dir() {
                return dir;
            }
            return PathBuf::from(home);
        }
    }
    let home = std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let dir = home.join("Downloads");
    if dir.is_dir() {
        dir
    } else {
        home
    }
}

fn sanitize_filename(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.').to_string();
    if trimmed.is_empty() {
        "download".to_string()
    } else {
        trimmed
    }
}

fn unique_filename_in(dir: &Path, name: &str) -> String {
    if !dir.join(name).exists() {
        return name.to_string();
    }
    let (stem, ext) = match name.rfind('.') {
        Some(pos) if pos > 0 => (&name[..pos], &name[pos..]),
        _ => (name, ""),
    };
    for index in 1..2000 {
        let candidate = format!("{stem} ({index}){ext}");
        if !dir.join(&candidate).exists() {
            return candidate;
        }
    }
    name.to_string()
}

/// Called from CEF's `on_before_download` on the UI thread: picks the target
/// path (native Save dialog or auto-save into Downloads), registers the
/// download and returns the path for `BeforeDownloadCallback::cont`.
pub fn prepare_download(id: u32, url: &str, suggested_name: &str) -> Option<PathBuf> {
    let safe_name = sanitize_filename(suggested_name);
    let dir = downloads_dir();
    let path = if tabs::downloads_ask() {
        let default_name = unique_filename_in(&dir, &safe_name);
        let default_full = dir.join(&default_name);
        window::save_file_dialog(
            host::active_hwnd(),
            "Save file",
            &default_full.to_string_lossy(),
            "All files",
            "*.*",
        )?
    } else {
        dir.join(unique_filename_in(&dir, &safe_name))
    };
    let filename = path
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| safe_name.clone());
    let record = DownloadRecord {
        id: id as u64,
        url: url.to_string(),
        filename,
        path: path.to_string_lossy().to_string(),
        total_bytes: 0,
        received_bytes: 0,
        state: "progress".to_string(),
        started_at: unix_now(),
        finished_at: None,
    };
    with_downloads(|downloads| {
        downloads.items.retain(|item| item.id != record.id);
        downloads.items.insert(0, record);
        save_downloads(downloads);
    });
    host::host_log(&format!(
        "download started: {} -> {}",
        safe_name,
        path.display()
    ));
    emit_downloads();
    Some(path)
}

/// Called from CEF's `on_download_updated`. Progress updates are throttled;
/// state changes and terminal states are persisted and pushed immediately.
#[allow(clippy::too_many_arguments)]
pub fn download_updated(
    id: u32,
    url: &str,
    path: &str,
    total: i64,
    received: i64,
    state: &str,
) {
    let now = unix_now();
    let mut state_changed = false;
    with_downloads(|downloads| {
        if let Some(record) = downloads.get_mut(id as u64) {
            if record.state != state {
                state_changed = true;
            }
            record.state = state.to_string();
            record.total_bytes = total.max(0);
            record.received_bytes = received.max(0);
            if !path.is_empty() {
                record.path = path.to_string();
            }
            if matches!(state, "completed" | "cancelled" | "interrupted") && record.finished_at.is_none() {
                record.finished_at = Some(now);
            }
        } else {
            let filename = Path::new(path)
                .file_name()
                .map(|name| name.to_string_lossy().to_string())
                .unwrap_or_else(|| sanitize_filename(url));
            downloads.items.insert(
                0,
                DownloadRecord {
                    id: id as u64,
                    url: url.to_string(),
                    filename,
                    path: path.to_string(),
                    total_bytes: total.max(0),
                    received_bytes: received.max(0),
                    state: state.to_string(),
                    started_at: now,
                    finished_at: if matches!(state, "progress" | "paused") {
                        None
                    } else {
                        Some(now)
                    },
                },
            );
            state_changed = true;
        }
    });
    let terminal = matches!(state, "completed" | "cancelled" | "interrupted");
    let mut should_emit = state_changed || terminal;
    if !should_emit {
        if let Ok(mut last) = LAST_DOWNLOAD_EMIT.lock() {
            let now_i = Instant::now();
            match *last {
                Some(prev) if now_i.duration_since(prev) < DOWNLOAD_EMIT_INTERVAL => {}
                _ => {
                    *last = Some(now_i);
                    should_emit = true;
                }
            }
        }
    }
    if should_emit {
        if terminal {
            host::host_log(&format!("download {state}: {path}"));
        }
        with_downloads(|downloads| save_downloads(downloads));
        emit_downloads();
    }
}

pub fn set_downloads_ask_cmd(ask: bool) {
    let _ = tabs::set_downloads_ask(ask);
}

pub fn pause_download(id: u64) {
    host::download_pause(id as u32);
}

pub fn resume_download(id: u64) {
    host::download_resume(id as u32);
}

pub fn cancel_download(id: u64) {
    host::download_cancel(id as u32);
}

pub fn retry_download(id: u64) {
    let url = with_downloads(|downloads| {
        downloads.get_mut(id).map(|record| {
            record.state = "interrupted".to_string();
            record.received_bytes = 0;
            record.url.clone()
        })
    });
    if let Some(url) = url {
        if !url.is_empty() {
            tabs::new_tab(tabs::active_window(), Some(&url));
        }
    }
}

fn explorer_open(arg: String) {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        let mut command = Command::new("explorer.exe");
        command.arg(arg);
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        if let Err(err) = command.spawn() {
            host::host_log(&format!("explorer failed: {err}"));
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        // `arg` is either a quoted path (open) or `/select,"path"` (reveal).
        let reveal = arg.starts_with("/select,");
        let path = arg
            .trim_start_matches("/select,")
            .trim_matches('"')
            .to_string();
        let target = if reveal {
            Path::new(&path)
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| PathBuf::from(&path))
        } else {
            PathBuf::from(&path)
        };
        let _ = Command::new("xdg-open").arg(target).spawn();
    }
}

fn safe_shell_path(path: &str) -> bool {
    !path.is_empty()
        && !path.contains('"')
        && !path.contains('\r')
        && !path.contains('\n')
        && !path.contains('\0')
}

pub fn open_download(id: u64) {
    let path = with_downloads(|downloads| downloads.get_mut(id).map(|record| record.path.clone()));
    if let Some(path) = path {
        if safe_shell_path(&path) && Path::new(&path).is_file() {
            explorer_open(format!("\"{path}\""));
        }
    }
}

pub fn show_download_in_folder(id: u64) {
    let path = with_downloads(|downloads| downloads.get_mut(id).map(|record| record.path.clone()));
    if let Some(path) = path {
        if safe_shell_path(&path) && Path::new(&path).exists() {
            explorer_open(format!("/select,\"{path}\""));
        }
    }
}

pub fn remove_download(id: u64) {
    with_downloads(|downloads| {
        if downloads.remove(id) {
            save_downloads(downloads);
        }
    });
    emit_downloads();
}

pub fn clear_finished_downloads() {
    with_downloads(|downloads| {
        downloads
            .items
            .retain(|record| matches!(record.state.as_str(), "progress" | "paused"));
        save_downloads(downloads);
    });
    emit_downloads();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_helpers_sniff_and_encode() {
        let png = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 0];
        assert_eq!(sniff_image_mime(&png), Some("image/png"));
        let url = icon_data_url(&png).unwrap();
        assert!(url.starts_with("data:image/png;base64,"), "{url}");
        assert_eq!(base64_encode(b"hello"), "aGVsbG8=");
        assert_eq!(sniff_image_mime(b"<html>not an icon</html>"), None);
        assert_eq!(icon_data_url(b"<html>"), None);
        let big = vec![0u8; MAX_ICON_BYTES + 1];
        assert_eq!(icon_data_url(&big), None);
        let svg = b"<svg xmlns='http://www.w3.org/2000/svg'/>";
        assert_eq!(sniff_image_mime(svg), Some("image/svg+xml"));
        let ico = [0x00, 0x00, 0x01, 0x00];
        assert_eq!(sniff_image_mime(&ico), Some("image/x-icon"));
    }

    #[test]
    fn icon_origin_and_page_icon_cache() {
        assert_eq!(
            icon_origin("https://example.com/a/b?x=1").as_deref(),
            Some("https://example.com/")
        );
        assert_eq!(
            icon_origin("http://127.0.0.1:8765/page.html").as_deref(),
            Some("http://127.0.0.1:8765/")
        );
        assert_eq!(icon_origin("bam://newtab"), None);
        assert_eq!(icon_origin("file:///C:/x.html"), None);
        remember_page_icon(
            "https://icons-test.example/page",
            "https://icons-test.example/i.png",
        );
        assert_eq!(
            page_icon_for("https://icons-test.example/page").as_deref(),
            Some("https://icons-test.example/i.png")
        );
        remember_page_icon("https://icons-test.example/bad", "javascript:alert(1)");
        assert_eq!(page_icon_for("https://icons-test.example/bad"), None);
    }

    #[test]
    fn icon_url_policy_blocks_private_targets_for_public_pages() {
        assert!(icon_url_allowed(
            "https://example.com/page",
            "https://example.com/favicon.ico"
        ));
        assert!(!icon_url_allowed(
            "https://example.com/page",
            "http://127.0.0.1:8765/favicon.ico"
        ));
        assert!(!icon_url_allowed(
            "https://example.com/page",
            "http://localhost:8765/favicon.ico"
        ));
        assert!(!icon_url_allowed(
            "https://example.com/page",
            "http://192.168.1.1/favicon.ico"
        ));
        assert!(!icon_url_allowed(
            "https://example.com/page",
            "http://[::1]/favicon.ico"
        ));
        assert!(icon_url_allowed(
            "http://127.0.0.1:8765/page",
            "http://127.0.0.1:8765/favicon.ico"
        ));
        assert!(!icon_url_allowed(
            "https://example.com/page",
            "javascript:alert(1)"
        ));
    }
}
