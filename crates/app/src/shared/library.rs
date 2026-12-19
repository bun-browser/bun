//! Bookmarks, history and downloads: persistent stores, IPC handlers and
//! download bookkeeping shared with CEF's DownloadHandler in `host.rs`.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use bam_core::library::{
    append_history, clear_history, load_history, prune_history, remove_history_entry, Bookmarks,
    DownloadRecord, Downloads, HistoryEntry, HISTORY_KEEP_ENTRIES, HISTORY_MAX_BYTES,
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
    let bookmarks = Bookmarks::load(&bookmarks_path());
    bridge::broadcast(ShellEvent::BookmarksChanged {
        bookmarks: bookmarks
            .items
            .iter()
            .map(|bookmark| BookmarkInfo {
                id: bookmark.id,
                title: bookmark.title.clone(),
                url: bookmark.url.clone(),
                created_at: bookmark.created_at,
            })
            .collect(),
    });
}

/// Adds the active page of `window` to bookmarks or removes it if it is
/// already there.
pub fn toggle_bookmark_active(window: WindowId) {
    let Some((url, title)) = tabs::active_web_page(window) else {
        return;
    };
    let path = bookmarks_path();
    let mut bookmarks = Bookmarks::load(&path);
    let added = bookmarks.toggle(&url, &title, unix_now());
    if let Err(err) = bookmarks.save(&path) {
        host::host_log(&format!("bookmarks save failed: {err}"));
        return;
    }
    host::host_log(&format!(
        "bookmark {} {}",
        if added { "added" } else { "removed" },
        url
    ));
    emit_bookmarks();
}

pub fn remove_bookmark(id: u64) {
    let path = bookmarks_path();
    let mut bookmarks = Bookmarks::load(&path);
    if bookmarks.remove(id) {
        let _ = bookmarks.save(&path);
        emit_bookmarks();
    }
}

pub fn rename_bookmark(id: u64, title: &str) {
    let title = title.trim();
    if title.is_empty() {
        return;
    }
    let path = bookmarks_path();
    let mut bookmarks = Bookmarks::load(&path);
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
    let title = if title.is_empty() { url } else { title };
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

fn explorer_open(args_raw: String) {
    use std::os::windows::process::CommandExt;
    let mut command = Command::new("explorer.exe");
    command.raw_arg(args_raw);
    command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    if let Err(err) = command.spawn() {
        host::host_log(&format!("explorer failed: {err}"));
    }
}

pub fn open_download(id: u64) {
    let path = with_downloads(|downloads| downloads.get_mut(id).map(|record| record.path.clone()));
    if let Some(path) = path {
        if Path::new(&path).is_file() {
            explorer_open(format!("\"{path}\""));
        }
    }
}

pub fn show_download_in_folder(id: u64) {
    let path = with_downloads(|downloads| downloads.get_mut(id).map(|record| record.path.clone()));
    if let Some(path) = path {
        if Path::new(&path).exists() {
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
