//! Transfer & Backup: settings key (light) and full snapshot (heavy) glue.
//!
//! Live operations (all on the UI thread):
//! * settings key export/import — pure file I/O, applied immediately;
//! * full snapshot export — cookies are collected through CEF's cookie
//!   manager, then the window is closed; the archive is written after CEF
//!   shut down (`run_pending_after_shutdown`) from consistent profile files
//!   and the app relaunches;
//! * full snapshot import — decrypt/preview live, then close, back up the
//!   current profile, apply the snapshot files and schedule the cookies to be
//!   imported on the next start (`process_pending_cookies_then`), relaunch.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use bam_core::session::Session;
use bam_core::settings::Settings;
use bam_ipc::{ShellEvent, TransferCounts, TransferPreview, TransferStatus};
use bam_transfer::{Manifest, SnapshotPayload, StoredCookie, TransferKind};
use cef::*;

use super::{bridge, host, tabs, window};

const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
const CEF_UNIX_EPOCH_OFFSET: i64 = bam_transfer::CEF_UNIX_EPOCH_OFFSET;
const MAX_KEPT_BACKUPS: usize = 3;
/// Refuse absurdly large user-selected `.bam` files before reading them into
/// memory (the archive reader itself caps uncompressed data at 1 GiB).
const MAX_TRANSFER_FILE_BYTES: u64 = 1024 * 1024 * 1024 + 32 * 1024 * 1024;
const MAX_PENDING_COOKIES_BYTES: u64 = 64 * 1024 * 1024;

fn read_limited_file(path: &Path, limit: u64, what: &str) -> Result<Vec<u8>, String> {
    let meta = std::fs::metadata(path).map_err(|err| format!("{what}: {err}"))?;
    if !meta.is_file() {
        return Err(format!("{what}: not a regular file"));
    }
    if meta.len() > limit {
        return Err(format!(
            "{what}: file is too large ({} MB limit)",
            limit / (1024 * 1024)
        ));
    }
    std::fs::read(path).map_err(|err| format!("{what}: {err}"))
}

struct PendingExport {
    path: PathBuf,
    password: Option<String>,
    settings_json: Vec<u8>,
    cookies: Vec<StoredCookie>,
}

struct PendingImport {
    payload: SnapshotPayload,
    backup_cookies: Vec<StoredCookie>,
}

static PENDING_EXPORT: Mutex<Option<PendingExport>> = Mutex::new(None);
static PENDING_IMPORT: Mutex<Option<PendingImport>> = Mutex::new(None);
/// Previewed settings key waiting for `ApplyKey`.
static LAST_KEY: Mutex<Option<bam_transfer::KeyBundle>> = Mutex::new(None);
/// Picked snapshot file waiting for a password (`DecryptSnapshot`).
static LAST_SNAPSHOT_FILE: Mutex<Option<(PathBuf, Vec<u8>)>> = Mutex::new(None);
/// Decrypted snapshot waiting for `ConfirmImportSnapshot`.
static LAST_SNAPSHOT: Mutex<Option<SnapshotPayload>> = Mutex::new(None);

// ── Small step queue (runs closures on the CEF UI thread) ───────────────

static STEP: Mutex<Option<Box<dyn FnOnce() + Send>>> = Mutex::new(None);

wrap_task! {
    struct RunStep;

    impl Task {
        fn execute(&self) {
            let step = STEP.lock().ok().and_then(|mut guard| guard.take());
            if let Some(step) = step {
                step();
            }
        }
    }
}

fn post_step(step: impl FnOnce() + Send + 'static) {
    if let Ok(mut guard) = STEP.lock() {
        *guard = Some(Box::new(step));
    }
    let mut task = RunStep::new();
    post_task(ThreadId::UI, Some(&mut task));
}

// ── Status banner (also persisted across the snapshot relaunch) ─────────

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct PersistedStatus {
    ok: bool,
    message: String,
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    at: i64,
}

fn status_path() -> PathBuf {
    bam_core::ProfilePaths::active().root.join("transfer-state.json")
}

fn emit_status(ok: bool, message: &str, path: Option<&Path>, persist: bool) {
    host::host_log(&format!(
        "transfer: {} {}{}",
        if ok { "ok" } else { "error" },
        message,
        path.map(|p| format!(" -> {}", p.display())).unwrap_or_default()
    ));
    let path_string = path.map(|p| p.to_string_lossy().to_string());
    if persist {
        let state = PersistedStatus {
            ok,
            message: message.to_string(),
            path: path_string.clone(),
            at: bam_transfer::unix_now(),
        };
        if let Ok(bytes) = serde_json::to_vec_pretty(&state) {
            let _ = bam_transfer::write_file_atomic(&status_path(), &bytes);
        }
    }
    bridge::broadcast(ShellEvent::TransferStatus {
        status: TransferStatus {
            ok,
            message: message.to_string(),
            path: path_string,
        },
    });
}

/// Called on `Sync` so the UI shows the result of the last snapshot
/// export/import (which happened while the window was closed).
pub fn emit_last_status() {
    let Ok(bytes) = std::fs::read(status_path()) else {
        return;
    };
    let Ok(state) = serde_json::from_slice::<PersistedStatus>(&bytes) else {
        return;
    };
    bridge::broadcast(ShellEvent::TransferStatus {
        status: TransferStatus {
            ok: state.ok,
            message: state.message,
            path: state.path,
        },
    });
}

pub fn clear_status() {
    let _ = std::fs::remove_file(status_path());
}

// ── CEF cookie bridge ───────────────────────────────────────────────────

type CollectOut = Arc<Mutex<Vec<StoredCookie>>>;
type CollectDone = Arc<Mutex<Option<Box<dyn FnOnce(Vec<StoredCookie>) + Send>>>>;

wrap_cookie_visitor! {
    struct CollectCookies {
        out: CollectOut,
        done: CollectDone,
    }

    impl CookieVisitor {
        fn visit(
            &self,
            cookie: Option<&Cookie>,
            count: i32,
            total: i32,
            _delete: Option<&mut i32>,
        ) -> i32 {
            if let Some(cookie) = cookie {
                let stored = cookie_to_stored(cookie);
                let _ = count;
                let received = match self.out.lock() {
                    Ok(mut guard) => {
                        guard.push(stored);
                        guard.len()
                    }
                    Err(_) => 0,
                };
                // CEF normally sends a final visit with `cookie = None`, but
                // some builds stop right after the last cookie; finish as
                // soon as the advertised total has been received.
                if total > 0 && received as i32 >= total {
                    finish_collect_cookies(&self.out, &self.done);
                    return 0;
                }
                1
            } else {
                finish_collect_cookies(&self.out, &self.done);
                0
            }
        }
    }
}

fn finish_collect_cookies(out: &CollectOut, done: &CollectDone) {
    let items = out
        .lock()
        .map(|mut guard| std::mem::take(&mut *guard))
        .unwrap_or_default();
    let callback = done.lock().ok().and_then(|mut guard| guard.take());
    if let Ok(mut active) = ACTIVE_COLLECT.lock() {
        *active = None;
    }
    if let Some(callback) = callback {
        host::host_log(&format!("transfer: cookie visitor done ({} items)", items.len()));
        post_step(move || callback(items));
    }
}

/// Fallback for a cookie jar that yields no visitor calls at all (e.g. an
/// empty jar on a CEF build that skips the trailing NULL visit): after a
/// short delay the collection is finished with whatever was gathered.
static ACTIVE_COLLECT: Mutex<Option<(CollectOut, CollectDone)>> = Mutex::new(None);

wrap_task! {
    struct CollectFallback;

    impl Task {
        fn execute(&self) {
            let active = ACTIVE_COLLECT.lock().ok().and_then(|mut guard| guard.take());
            if let Some((out, done)) = active {
                finish_collect_cookies(&out, &done);
            }
        }
    }
}

/// Collects every cookie from the global CEF cookie jar (including HttpOnly).
fn collect_cookies(on_done: impl FnOnce(Vec<StoredCookie>) + Send + 'static) {
    let Some(manager) = cookie_manager_get_global_manager(None) else {
        host::host_log("transfer: no global cookie manager");
        on_done(Vec::new());
        return;
    };
    let out: CollectOut = Arc::new(Mutex::new(Vec::new()));
    let done: CollectDone = Arc::new(Mutex::new(Some(Box::new(on_done))));
    if let Ok(mut active) = ACTIVE_COLLECT.lock() {
        *active = Some((out.clone(), done.clone()));
    }
    let mut visitor = CollectCookies::new(out.clone(), done.clone());
    let ok = manager.visit_all_cookies(Some(&mut visitor));
    if ok == 0 {
        // The visitor never ran; deliver an empty list ourselves.
        finish_collect_cookies(&out, &done);
        return;
    }
    let mut fallback = CollectFallback::new();
    post_delayed_task(ThreadId::UI, Some(&mut fallback), 1500);
}

static SET_COOKIES: Mutex<Vec<StoredCookie>> = Mutex::new(Vec::new());
static AFTER_COOKIES: Mutex<Option<Box<dyn FnOnce() + Send>>> = Mutex::new(None);

wrap_delete_cookies_callback! {
    struct AfterDeleteCookies;

    impl DeleteCookiesCallback {
        fn on_complete(&self, _num_deleted: i32) {
            let cookies = SET_COOKIES
                .lock()
                .map(|mut guard| std::mem::take(&mut *guard))
                .unwrap_or_default();
            let Some(manager) = cookie_manager_get_global_manager(None) else {
                finish_cookie_import();
                return;
            };
            for cookie in &cookies {
                let url = CefString::from(cookie.host_url().as_str());
                let cef_cookie = stored_to_cef_cookie(cookie);
                manager.set_cookie(Some(&url), Some(&cef_cookie), None);
            }
            let mut callback = AfterFlushCookies::new();
            manager.flush_store(Some(&mut callback));
        }
    }
}

wrap_completion_callback! {
    struct AfterFlushCookies;

    impl CompletionCallback {
        fn on_complete(&self) {
            finish_cookie_import();
        }
    }
}

fn finish_cookie_import() {
    let next = AFTER_COOKIES.lock().ok().and_then(|mut guard| guard.take());
    if let Some(next) = next {
        post_step(next);
    }
}

/// Replaces the whole cookie jar with `cookies` (delete all -> set each ->
/// flush) and runs `next` on the UI thread afterwards.
fn import_cookies_then(cookies: Vec<StoredCookie>, next: impl FnOnce() + Send + 'static) {
    let Some(manager) = cookie_manager_get_global_manager(None) else {
        next();
        return;
    };
    if let Ok(mut guard) = SET_COOKIES.lock() {
        *guard = cookies;
    }
    if let Ok(mut guard) = AFTER_COOKIES.lock() {
        *guard = Some(Box::new(next));
    }
    let mut callback = AfterDeleteCookies::new();
    // NULL url + NULL name = delete every cookie.
    manager.delete_cookies(None, None, Some(&mut callback));
}

fn cookie_to_stored(cookie: &Cookie) -> StoredCookie {
    let expires = if cookie.has_expires != 0 && cookie.expires.val > 0 {
        Some((cookie.expires.val - CEF_UNIX_EPOCH_OFFSET).max(0))
    } else {
        None
    };
    let same_site = match cookie.same_site.get_raw() {
        1 => Some("noRestriction".to_string()),
        2 => Some("lax".to_string()),
        3 => Some("strict".to_string()),
        _ => None,
    };
    StoredCookie {
        name: cookie.name.to_string(),
        value: cookie.value.to_string(),
        domain: cookie.domain.to_string(),
        path: cookie.path.to_string(),
        secure: cookie.secure != 0,
        httponly: cookie.httponly != 0,
        expires,
        same_site,
    }
}

fn stored_to_cef_cookie(cookie: &StoredCookie) -> Cookie {
    let mut out = Cookie::default();
    out.name = CefString::from(cookie.name.as_str());
    out.value = CefString::from(cookie.value.as_str());
    out.domain = CefString::from(cookie.domain.as_str());
    out.path = CefString::from(if cookie.path.is_empty() {
        "/"
    } else {
        cookie.path.as_str()
    });
    out.secure = i32::from(cookie.secure);
    out.httponly = i32::from(cookie.httponly);
    if let Some(expires) = cookie.expires {
        if expires > 0 {
            out.has_expires = 1;
            out.expires = Basetime {
                val: expires.saturating_add(CEF_UNIX_EPOCH_OFFSET),
            };
        }
    }
    out.same_site = match cookie.same_site.as_deref() {
        Some("noRestriction") => CookieSameSite::NO_RESTRICTION,
        Some("lax") => CookieSameSite::LAX_MODE,
        Some("strict") => CookieSameSite::STRICT_MODE,
        _ => CookieSameSite::UNSPECIFIED,
    };
    let now = bam_transfer::unix_now().saturating_add(CEF_UNIX_EPOCH_OFFSET);
    out.creation = Basetime { val: now };
    out.last_access = Basetime { val: now };
    out
}

// ── Pending cookie import across the snapshot restart ───────────────────

fn pending_cookies_path() -> PathBuf {
    bam_core::ProfilePaths::active()
        .root
        .join("pending-cookies.json")
}

/// Called once right after the UI browser exists, before the start URL is
/// opened: if the previous run imported a snapshot, replace the cookie jar
/// first and only then continue with `next`.
pub fn process_pending_cookies_then(next: impl FnOnce() + Send + 'static) {
    let path = pending_cookies_path();
    if !path.exists() {
        next();
        return;
    }
    let bytes = match read_limited_file(&path, MAX_PENDING_COOKIES_BYTES, "pending cookies") {
        Ok(bytes) => bytes,
        Err(err) => {
            host::host_log(&format!("transfer: bad pending cookies file: {err}"));
            let _ = std::fs::remove_file(&path);
            next();
            return;
        }
    };
    match serde_json::from_slice::<Vec<StoredCookie>>(&bytes) {
        Ok(cookies) => {
            host::host_log(&format!("transfer: importing {} pending cookies", cookies.len()));
            let path_for_done = path.clone();
            import_cookies_then(cookies, move || {
                let _ = std::fs::remove_file(&path_for_done);
                next();
            });
        }
        Err(err) => {
            host::host_log(&format!("transfer: bad pending cookies file: {err}"));
            let _ = std::fs::remove_file(&path);
            next();
        }
    }
}

// ── Preview helpers ─────────────────────────────────────────────────────

fn empty_session() -> Session {
    Session {
        version: Session::VERSION,
        windows: Vec::new(),
    }
}

fn build_preview(
    path: &Path,
    manifest: &Manifest,
    settings: Option<&Settings>,
    session: Option<&Session>,
    needs_password: bool,
) -> TransferPreview {
    let file_name = path
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_default();
    let tab_titles = session
        .map(|session| {
            session
                .all_tabs()
                .iter()
                .take(24)
                .map(|tab| {
                    if tab.title.is_empty() || tab.title == tab.url {
                        tab.url.clone()
                    } else {
                        tab.title.clone()
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    let layout = settings
        .map(|settings| {
            serde_json::to_value(settings.ui.sidebar_side)
                .ok()
                .and_then(|value| value.as_str().map(|s| s.to_string()))
                .unwrap_or_default()
        })
        .unwrap_or_default();
    TransferPreview {
        kind: manifest.kind.as_str().to_string(),
        file_name,
        path: path.to_string_lossy().to_string(),
        created_at: manifest.created_at,
        app_version: manifest.app_version.clone(),
        encrypted: manifest.encrypted,
        needs_password,
        contents: manifest.contents.clone(),
        counts: TransferCounts {
            tabs: manifest.counts.tabs,
            paused_sites: manifest.counts.paused_sites,
            cookies: manifest.counts.cookies,
            storage_files: manifest.counts.storage_files,
            history: manifest.counts.history,
        },
        tab_titles,
        layout,
    }
}

fn clear_previews() {
    if let Ok(mut guard) = LAST_KEY.lock() {
        *guard = None;
    }
    if let Ok(mut guard) = LAST_SNAPSHOT_FILE.lock() {
        *guard = None;
    }
    if let Ok(mut guard) = LAST_SNAPSHOT.lock() {
        *guard = None;
    }
}

pub fn cancel_transfer() {
    clear_previews();
}

// ── Settings key (light) ────────────────────────────────────────────────

pub fn pick_export_key() {
    let default_name = format!("Bam-Key-{}.bam", bam_transfer::date_stamp(bam_transfer::unix_now()));
    let Some(path) = window::save_file_dialog(
        host::active_hwnd(),
        "Export settings key",
        &default_name,
        "Bam key",
        "*.bam",
    ) else {
        return;
    };
    let settings = tabs::settings_snapshot().unwrap_or_default();
    let session = tabs::session_snapshot().unwrap_or_else(empty_session);
    // The light key also carries the bookmarks list when there is one.
    let bookmarks_path = bam_core::ProfilePaths::active().root.join("bookmarks.json");
    let bookmarks_bytes = std::fs::read(&bookmarks_path)
        .ok()
        .filter(|bytes| !bytes.is_empty());
    let bookmarks_count = bookmarks_bytes
        .as_deref()
        .and_then(|bytes| serde_json::from_slice::<bam_core::library::Bookmarks>(bytes).ok())
        .map(|bookmarks| bookmarks.items.len())
        .unwrap_or(0);
    let bytes = match bam_transfer::export_key_with_bookmarks(
        &settings,
        &session,
        bookmarks_bytes.as_deref(),
        APP_VERSION,
        bam_transfer::unix_now(),
    ) {
        Ok(bytes) => bytes,
        Err(err) => {
            emit_status(false, &format!("Could not build the key: {err}"), None, false);
            return;
        }
    };
    match bam_transfer::write_file_atomic(&path, &bytes) {
        Ok(()) => emit_status(
            true,
            &format!(
                "Settings key saved: {} tabs, {} paused sites, {} bookmarks",
                session.tabs_len(),
                settings.disabled_sites.len(),
                bookmarks_count
            ),
            Some(&path),
            true,
        ),
        Err(err) => emit_status(false, &format!("Could not save the key: {err}"), Some(&path), false),
    }
}

pub fn pick_import_key() {
    let Some(path) = window::open_file_dialog(
        host::active_hwnd(),
        "Import settings key",
        "Bam key",
        "*.bam",
    ) else {
        return;
    };
    let bytes = match read_limited_file(&path, MAX_TRANSFER_FILE_BYTES, "Could not read the file") {
        Ok(bytes) => bytes,
        Err(err) => {
            emit_status(false, &err, Some(&path), false);
            return;
        }
    };
    match bam_transfer::read_key(&bytes) {
        Ok(bundle) => {
            let preview = build_preview(
                &path,
                &bundle.manifest,
                Some(&bundle.settings),
                Some(&bundle.session),
                false,
            );
            if let Ok(mut guard) = LAST_SNAPSHOT.lock() {
                *guard = None;
            }
            if let Ok(mut guard) = LAST_KEY.lock() {
                *guard = Some(bundle);
            }
            bridge::broadcast(ShellEvent::TransferPreview { preview });
        }
        Err(err) => emit_status(false, &format!("Cannot import this key: {err}"), Some(&path), false),
    }
}

pub fn apply_key(
    apply_settings: bool,
    open_tabs: bool,
    replace_tabs: bool,
    apply_bookmarks: bool,
) {
    let bundle = LAST_KEY.lock().ok().and_then(|mut guard| guard.take());
    let Some(bundle) = bundle else {
        emit_status(false, "No settings key is waiting to be applied", None, false);
        return;
    };
    let mut parts: Vec<String> = Vec::new();
    if apply_settings {
        if let Err(err) = tabs::apply_imported_settings(bundle.settings.clone()) {
            emit_status(false, &err, None, false);
            return;
        }
        parts.push("settings applied".to_string());
    }
    if apply_bookmarks {
        if let Some(bytes) = bundle.bookmarks.as_deref() {
            let imported = (|| -> Result<usize, String> {
                let bookmarks: bam_core::library::Bookmarks = serde_json::from_slice(bytes)
                    .map_err(|e| format!("bookmarks: {e}"))?;
                let path = bam_core::ProfilePaths::active().root.join("bookmarks.json");
                bam_transfer::write_file_atomic(&path, bytes)?;
                Ok(bookmarks.items.len())
            })();
            match imported {
                Ok(count) => {
                    super::library::emit_bookmarks();
                    parts.push(format!(
                        "{count} {} imported",
                        if count == 1 { "bookmark" } else { "bookmarks" }
                    ));
                }
                Err(err) => {
                    emit_status(false, &err, None, false);
                    return;
                }
            }
        }
    }
    if open_tabs {
        match tabs::import_tabs(&bundle.session, replace_tabs) {
            Ok(count) => parts.push(if replace_tabs {
                format!("{count} tabs restored")
            } else {
                format!("{count} tabs added")
            }),
            Err(err) => {
                emit_status(false, &err, None, false);
                return;
            }
        }
    }
    if parts.is_empty() {
        emit_status(false, "Nothing was selected to apply", None, false);
        return;
    }
    emit_status(true, &format!("Key applied: {}", parts.join(", ")), None, true);
}

// ── Full snapshot ───────────────────────────────────────────────────────

pub fn pick_export_snapshot(password: Option<String>) {
    if host::is_ephemeral() {
        emit_status(false, "Full snapshots are disabled in ephemeral mode", None, false);
        return;
    }
    let Some(password) = password.filter(|value| !value.is_empty()) else {
        emit_status(false, "A password is required to export a full snapshot", None, false);
        return;
    };
    let default_name = format!(
        "Bam-Snapshot-{}.bam",
        bam_transfer::date_stamp(bam_transfer::unix_now())
    );
    let Some(path) = window::save_file_dialog(
        host::active_hwnd(),
        "Export full snapshot",
        &default_name,
        "Bam snapshot",
        "*.bam",
    ) else {
        return;
    };
    let settings = tabs::settings_snapshot().unwrap_or_default();
    let Ok(settings_json) = serde_json::to_vec_pretty(&settings) else {
        emit_status(false, "Could not serialise settings", None, false);
        return;
    };
    host::host_log("transfer: collecting cookies for snapshot export");
    collect_cookies(move |cookies| {
        host::host_log(&format!(
            "transfer: collected {} cookies for export, closing",
            cookies.len()
        ));
        if let Ok(mut guard) = PENDING_EXPORT.lock() {
            *guard = Some(PendingExport {
                path,
                password: Some(password),
                settings_json,
                cookies,
            });
        }
        // Saves the session, closes the window; the archive is written after
        // CEF shut down and the app relaunches.
        host::close_all_windows();
    });
}

pub fn pick_import_snapshot() {
    if host::is_ephemeral() {
        emit_status(false, "Full snapshots are disabled in ephemeral mode", None, false);
        return;
    }
    let Some(path) = window::open_file_dialog(
        host::active_hwnd(),
        "Import full snapshot",
        "Bam snapshot",
        "*.bam",
    ) else {
        return;
    };
    let bytes = match read_limited_file(&path, MAX_TRANSFER_FILE_BYTES, "Could not read the file") {
        Ok(bytes) => bytes,
        Err(err) => {
            emit_status(false, &err, Some(&path), false);
            return;
        }
    };
    let manifest = match bam_transfer::read_manifest(&bytes) {
        Ok(manifest) => manifest,
        Err(err) => {
            emit_status(false, &format!("Cannot read this file: {err}"), Some(&path), false);
            return;
        }
    };
    if manifest.kind != TransferKind::Snapshot {
        emit_status(
            false,
            "This is a settings key; import it from the Settings key section",
            Some(&path),
            false,
        );
        return;
    }
    if let Ok(mut guard) = LAST_KEY.lock() {
        *guard = None;
    }
    if let Ok(mut guard) = LAST_SNAPSHOT.lock() {
        *guard = None;
    }
    if let Ok(mut guard) = LAST_SNAPSHOT_FILE.lock() {
        *guard = Some((path.clone(), bytes.clone()));
    }
    if manifest.encrypted {
        let preview = build_preview(&path, &manifest, None, None, true);
        bridge::broadcast(ShellEvent::TransferPreview { preview });
        return;
    }
    finish_snapshot_preview(&path, &bytes, None);
}

fn finish_snapshot_preview(path: &Path, bytes: &[u8], password: Option<&str>) {
    match bam_transfer::read_snapshot(bytes, password) {
        Ok(payload) => {
            let preview = build_preview(
                path,
                &payload.manifest,
                Some(&payload.settings),
                Some(&payload.session),
                false,
            );
            if let Ok(mut guard) = LAST_SNAPSHOT.lock() {
                *guard = Some(payload);
            }
            bridge::broadcast(ShellEvent::TransferPreview { preview });
        }
        Err(err) => {
            if password.is_some() {
                emit_status(false, "Wrong password or corrupted snapshot", Some(path), false);
            } else {
                emit_status(false, &format!("Cannot open snapshot: {err}"), Some(path), false);
            }
        }
    }
}

pub fn decrypt_snapshot(password: String) {
    let file = LAST_SNAPSHOT_FILE
        .lock()
        .ok()
        .and_then(|guard| guard.clone());
    let Some((path, bytes)) = file else {
        emit_status(false, "Pick a snapshot first", None, false);
        return;
    };
    if password.is_empty() {
        emit_status(false, "Enter the snapshot password", Some(&path), false);
        return;
    }
    finish_snapshot_preview(&path, &bytes, Some(&password));
}

pub fn confirm_import_snapshot() {
    let payload = LAST_SNAPSHOT.lock().ok().and_then(|mut guard| guard.take());
    let Some(payload) = payload else {
        emit_status(false, "Nothing to import", None, false);
        return;
    };
    if host::is_ephemeral() {
        emit_status(false, "Full snapshots are disabled in ephemeral mode", None, false);
        return;
    }
    if let Ok(mut guard) = LAST_SNAPSHOT_FILE.lock() {
        *guard = None;
    }
    host::host_log("transfer: preparing snapshot import (collecting backup cookies)");
    collect_cookies(move |backup_cookies| {
        if let Ok(mut guard) = PENDING_IMPORT.lock() {
            *guard = Some(PendingImport {
                payload,
                backup_cookies,
            });
        }
        host::close_all_windows();
    });
}

// ── Post-shutdown work (runs after CEF `shutdown()` in `run_main`) ──────

/// Executes a pending snapshot export/import after CEF has shut down (so
/// SQLite/LevelDB files are consistent) and relaunches the app.
pub fn run_pending_after_shutdown() {
    let export = PENDING_EXPORT.lock().ok().and_then(|mut guard| guard.take());
    let export_active = export.is_some();
    if let Some(job) = export {
        finish_export(job);
    }
    let import = PENDING_IMPORT.lock().ok().and_then(|mut guard| guard.take());
    let import_active = import.is_some();
    if let Some(job) = import {
        finish_import(job);
    }
    if export_active || import_active {
        relaunch();
    }
}

fn finish_export(job: PendingExport) {
    let profile = bam_core::ProfilePaths::active().clone();
    let result = (|| -> Result<String, String> {
        let session_bytes = match std::fs::read(profile.session_file()) {
            Ok(bytes) => bytes,
            Err(_) => {
                let session = tabs::session_snapshot().unwrap_or_else(empty_session);
                serde_json::to_vec_pretty(&session).map_err(|e| format!("session: {e}"))?
            }
        };
        let default_dir = bam_transfer::cef_default_dir(&profile.data);
        let mut storage = bam_transfer::collect_profile_data(&default_dir)?;
        storage.extend(bam_transfer::collect_library_files(&profile.root)?);
        let bytes = bam_transfer::export_snapshot(
            &job.settings_json,
            &session_bytes,
            &job.cookies,
            &storage,
            job.password.as_deref(),
            APP_VERSION,
            bam_transfer::unix_now(),
        )?;
        bam_transfer::write_file_atomic(&job.path, &bytes)?;
        Ok(format!(
            "Full snapshot saved: {} cookies, {} storage files{}",
            job.cookies.len(),
            storage.len(),
            if job.password.is_some() { " (encrypted)" } else { "" }
        ))
    })();
    match result {
        Ok(message) => emit_status(true, &message, Some(&job.path), true),
        Err(err) => emit_status(
            false,
            &format!("Snapshot export failed: {err}"),
            Some(&job.path),
            true,
        ),
    }
}

fn backup_dir_name(now: i64) -> String {
    format!(
        "before-import-{}-{:02}",
        bam_transfer::date_stamp(now),
        now.rem_euclid(60)
    )
}

fn write_backup_dir(
    dir: &Path,
    profile: &bam_core::ProfilePaths,
    cookies: &[StoredCookie],
) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("create backup dir: {e}"))?;
    for (name, source) in [
        ("settings.json", profile.settings_file()),
        ("session.json", profile.session_file()),
        ("bookmarks.json", profile.root.join("bookmarks.json")),
        ("history.jsonl", profile.root.join("history.jsonl")),
        ("downloads.json", profile.root.join("downloads.json")),
    ] {
        if source.is_file() {
            std::fs::copy(&source, dir.join(name)).map_err(|e| format!("backup {name}: {e}"))?;
        }
    }
    let cookies_json =
        serde_json::to_vec_pretty(cookies).map_err(|e| format!("backup cookies: {e}"))?;
    std::fs::write(dir.join("cookies.json"), cookies_json)
        .map_err(|e| format!("backup cookies: {e}"))?;
    let storage =
        bam_transfer::collect_profile_data(&bam_transfer::cef_default_dir(&profile.data))?;
    for file in &storage {
        let path = dir.join("storage").join(file.path.replace('/', std::path::MAIN_SEPARATOR_STR));
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("backup storage dir: {e}"))?;
        }
        std::fs::write(&path, &file.bytes).map_err(|e| format!("backup storage file: {e}"))?;
    }
    Ok(())
}

/// Keeps only the `keep` newest `before-import-*` backup folders.
fn rotate_backups(backups_dir: &Path, keep: usize) {
    let Ok(reader) = std::fs::read_dir(backups_dir) else {
        return;
    };
    let mut names: Vec<String> = reader
        .filter_map(|item| item.ok())
        .filter(|item| item.path().is_dir())
        .map(|item| item.file_name().to_string_lossy().to_string())
        .filter(|name| name.starts_with("before-import-"))
        .collect();
    names.sort();
    names.reverse();
    for old in names.into_iter().skip(keep) {
        let _ = std::fs::remove_dir_all(backups_dir.join(old));
    }
}

fn finish_import(job: PendingImport) {
    let profile = bam_core::ProfilePaths::active().clone();
    let result = (|| -> Result<String, String> {
        let default_dir = bam_transfer::cef_default_dir(&profile.data);
        let backups_dir = profile.root.join("backups");
        let backup_dir = backups_dir.join(backup_dir_name(bam_transfer::unix_now()));
        write_backup_dir(&backup_dir, &profile, &job.backup_cookies)?;

        let settings = tabs::sanitize_imported_settings(job.payload.settings.clone());
        let settings_json =
            serde_json::to_vec_pretty(&settings).map_err(|e| format!("settings: {e}"))?;
        bam_transfer::write_file_atomic(&profile.settings_file(), &settings_json)?;
        let session_json = serde_json::to_vec_pretty(&job.payload.session)
            .map_err(|e| format!("session: {e}"))?;
        bam_transfer::write_file_atomic(&profile.session_file(), &session_json)?;

        let (library_files, data_files): (Vec<_>, Vec<_>) = job
            .payload
            .storage
            .iter()
            .cloned()
            .partition(|file| file.path.starts_with(&format!("{}/", bam_transfer::LIBRARY_DIR)));
        bam_transfer::apply_profile_data(&default_dir, &data_files)?;
        // Do not trust the unauthenticated manifest flag here: apply library
        // files only when the (authenticated, when encrypted) storage section
        // actually contains them. A tampered manifest can no longer clear the
        // user's bookmarks/history/downloads.
        if !library_files.is_empty() {
            bam_transfer::apply_library_files(&profile.root, &library_files)?;
        }
        let cookies_json = serde_json::to_vec_pretty(&job.payload.cookies)
            .map_err(|e| format!("cookies: {e}"))?;
        bam_transfer::write_file_atomic(&pending_cookies_path(), &cookies_json)?;
        rotate_backups(&backups_dir, MAX_KEPT_BACKUPS);

        Ok(format!(
            "Snapshot imported: {} tabs, {} cookies (backup kept in {})",
            job.payload.session.tabs_len(),
            job.payload.cookies.len(),
            backup_dir.display()
        ))
    })();
    match result {
        Ok(message) => emit_status(true, &message, None, true),
        Err(err) => emit_status(false, &format!("Snapshot import failed: {err}"), None, true),
    }
}

/// Starts a fresh Bam process (without `--url` / `--ephemeral`, which would
/// skip session restore) so the exported/imported state is loaded from disk.
fn relaunch() {
    let Ok(exe) = std::env::current_exe() else {
        host::host_log("relaunch: current_exe unavailable");
        return;
    };
    let mut command = std::process::Command::new(&exe);
    if let Some(dir) = exe.parent() {
        command.current_dir(dir);
    }
    for arg in std::env::args().skip(1) {
        if arg.starts_with("--url=") || arg == "--ephemeral" || arg == "--private" {
            continue;
        }
        command.arg(arg);
    }
    match command.spawn() {
        Ok(_) => host::host_log("relaunch: spawned"),
        Err(err) => host::host_log(&format!("relaunch failed: {err}")),
    }
}
