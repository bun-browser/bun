//! In-browser updater.
//!
//! Fetches a small platform manifest (`latest-windows.json` / `latest-linux.json`),
//! compares semantic versions and — on request — downloads the new installer,
//! verifies its SHA-256, launches the installer silently and relaunches Bun afterwards.
//! All network I/O goes through Bun's local HTTP router (so Tor/DoH settings
//! apply); the browser UI never blocks: checks and downloads run on a
//! background thread and report progress via `UpdateStatus` events.

use std::io::Read;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use bun_ipc::{ShellEvent, UpdateStatus};
use cef::*;
use serde::Deserialize;

/// Release feed compiled into the browser (platform-specific manifest).
/// Manifests live on the dedicated `updates` branch, not among the download
/// assets on the public Releases page.
/// Release builds can override it via `settings.json` → `updates.feedUrl`;
/// dev/test runs can use `BUN_UPDATE_FEED`.
#[cfg(target_os = "windows")]
pub const BUILTIN_UPDATE_FEED: &str =
    "https://raw.githubusercontent.com/bun-browser/bun/updates/latest-windows.json";
#[cfg(not(target_os = "windows"))]
pub const BUILTIN_UPDATE_FEED: &str =
    "https://raw.githubusercontent.com/bun-browser/bun/updates/latest-linux.json";

const MAX_MANIFEST_BYTES: usize = 256 * 1024;
const MAX_INSTALLER_BYTES: u64 = 512 * 1024 * 1024;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Manifest {
    version: String,
    url: String,
    sha256: String,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    notes: String,
    #[serde(default)]
    #[allow(dead_code)]
    mandatory: bool,
}

static STATUS: Mutex<Option<UpdateStatus>> = Mutex::new(None);
static BUSY: AtomicBool = AtomicBool::new(false);
static PENDING: Mutex<Option<Manifest>> = Mutex::new(None);

wrap_task! {
    struct EmitUpdateStatusTask {
        status: UpdateStatus,
    }

    impl Task {
        fn execute(&self) {
            super::bridge::broadcast(ShellEvent::UpdateStatus {
                status: self.status.clone(),
            });
        }
    }
}

fn current_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

fn base_status(state: &str) -> UpdateStatus {
    UpdateStatus {
        state: state.to_string(),
        current_version: current_version().to_string(),
        latest_version: String::new(),
        notes: String::new(),
        progress: 0,
        error: String::new(),
    }
}

fn set_status(status: UpdateStatus) {
    if let Ok(mut guard) = STATUS.lock() {
        *guard = Some(status.clone());
    }
    let mut task = EmitUpdateStatusTask::new(status);
    post_task(ThreadId::UI, Some(&mut task));
}

/// Last known updater status (used for late UI syncs).
pub fn last_status() -> UpdateStatus {
    STATUS
        .lock()
        .ok()
        .and_then(|guard| guard.clone())
        .unwrap_or_else(|| base_status("idle"))
}

/// Current status for UI `Sync`.
pub fn emit_status() {
    set_status(last_status());
}

fn feed_url() -> String {
    if super::dev_hooks_enabled() {
        if let Some(url) = std::env::var_os("BUN_UPDATE_FEED") {
            let text = url.to_string_lossy().trim().to_string();
            if !text.is_empty() {
                return text;
            }
        }
    }
    let configured = super::tabs::update_feed_url();
    if !configured.is_empty() {
        configured
    } else {
        BUILTIN_UPDATE_FEED.to_string()
    }
}

/// HTTPS everywhere; plain HTTP only for loopback in dev/test builds.
fn url_allowed(url: &str) -> bool {
    if url.starts_with("https://") {
        return true;
    }
    super::dev_hooks_enabled()
        && (url.starts_with("http://127.0.0.1:") || url.starts_with("http://localhost:"))
}

fn parse_version(text: &str) -> Option<[u64; 4]> {
    let text = text.trim().trim_start_matches(['v', 'V']);
    let core = text
        .split(['-', '+'])
        .next()
        .unwrap_or(text)
        .trim();
    if core.is_empty() {
        return None;
    }
    let mut parts = [0u64; 4];
    let mut count = 0;
    for piece in core.split('.') {
        if count >= 4 {
            return None;
        }
        parts[count] = piece.parse::<u64>().ok()?;
        count += 1;
    }
    (count > 0).then_some(parts)
}

/// Whether `latest` is newer than `current` (numeric dotted versions).
pub fn is_newer(latest: &str, current: &str) -> bool {
    match (parse_version(latest), parse_version(current)) {
        (Some(a), Some(b)) => a > b,
        _ => false,
    }
}

fn valid_sha256(text: &str) -> bool {
    text.len() == 64 && text.chars().all(|c| c.is_ascii_hexdigit())
}

fn sanitize_version_for_path(version: &str) -> String {
    version
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        .collect()
}

fn sha256_file(path: &std::path::Path) -> Result<String, String> {
    let mut file = std::fs::File::open(path).map_err(|e| format!("open download: {e}"))?;
    let mut ctx = ring::digest::Context::new(&ring::digest::SHA256);
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf).map_err(|e| format!("read download: {e}"))?;
        if n == 0 {
            break;
        }
        ctx.update(&buf[..n]);
    }
    let digest = ctx.finish();
    let mut hex = String::with_capacity(64);
    for byte in digest.as_ref() {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{byte:02x}");
    }
    Ok(hex)
}

/// Starts an asynchronous update check.
pub fn check_for_updates() {
    if BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    set_status(base_status("checking"));
    std::thread::Builder::new()
        .name("bun-update-check".into())
        .spawn(|| {
            let result = run_check();
            match result {
                Ok((manifest, newer)) => {
                    super::host::host_log(&format!(
                        "updater: latest={} current={} newer={newer}",
                        manifest.version,
                        current_version()
                    ));
                    if newer {
                        set_status(UpdateStatus {
                            state: "available".into(),
                            current_version: current_version().to_string(),
                            latest_version: manifest.version.clone(),
                            notes: manifest.notes.clone(),
                            progress: 0,
                            error: String::new(),
                        });
                        if let Ok(mut guard) = PENDING.lock() {
                            *guard = Some(manifest);
                        }
                    } else {
                        set_status(UpdateStatus {
                            state: "uptodate".into(),
                            current_version: current_version().to_string(),
                            latest_version: manifest.version.clone(),
                            notes: String::new(),
                            progress: 0,
                            error: String::new(),
                        });
                    }
                }
                Err(err) => {
                    super::host::host_log(&format!("updater: check failed: {err}"));
                    let mut status = base_status("error");
                    status.error = err;
                    set_status(status);
                }
            }
            BUSY.store(false, Ordering::SeqCst);
        })
        .ok();
}

fn run_check() -> Result<(Manifest, bool), String> {
    let feed = feed_url();
    if !url_allowed(&feed) {
        return Err("update feed URL must use https://".into());
    }
    let body = super::http::get_checked(&feed, MAX_MANIFEST_BYTES, url_allowed)
        .map_err(|e| format!("cannot fetch update manifest: {e}"))?;
    let mut manifest: Manifest = serde_json::from_slice(&body)
        .map_err(|e| format!("invalid update manifest: {e}"))?;
    if parse_version(&manifest.version).is_none() {
        return Err("update manifest has an invalid version".into());
    }
    if !url_allowed(&manifest.url) {
        return Err("update manifest points to an insecure URL".into());
    }
    if !valid_sha256(&manifest.sha256) {
        return Err("update manifest is missing a valid SHA-256".into());
    }
    if manifest.notes.len() > 16 * 1024 {
        manifest.notes.truncate(16 * 1024);
    }
    let newer = is_newer(&manifest.version, current_version());
    Ok((manifest, newer))
}

/// Starts downloading and installing the update found by `check_for_updates`.
pub fn install_update() {
    let manifest = PENDING
        .lock()
        .ok()
        .and_then(|mut guard| guard.take());
    let Some(manifest) = manifest else {
        let mut status = base_status("error");
        status.error = "No update is available; check for updates first".into();
        set_status(status);
        return;
    };
    if BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    let mut status = base_status("downloading");
    status.latest_version = manifest.version.clone();
    status.notes = manifest.notes.clone();
    set_status(status);
    std::thread::Builder::new()
        .name("bun-update-install".into())
        .spawn(move || {
            let result = run_download(&manifest);
            match result {
                Ok(setup) => match launch_installer(&setup) {
                    Ok(()) => {
                        super::host::host_log(&format!(
                            "updater: installer started for {}",
                            manifest.version
                        ));
                        let mut status = base_status("installing");
                        status.latest_version = manifest.version.clone();
                        status.progress = 100;
                        set_status(status);
                        // Windows: Inno Setup's Restart Manager closes Bun
                        // gracefully (saving the session), replaces the files
                        // and relaunches Bun after the silent install.
                        // Linux (.run): the installer waits for our PID, then
                        // replaces the files and relaunches Bun.
                        #[cfg(not(target_os = "windows"))]
                        {
                            let mut task = QuitForUpdateTask::new();
                            post_task(ThreadId::UI, Some(&mut task));
                        }
                    }
                    Err(err) => {
                        super::host::host_log(&format!("updater: launch failed: {err}"));
                        let mut status = base_status("error");
                        status.latest_version = manifest.version.clone();
                        status.error = err;
                        set_status(status);
                    }
                },
                Err(err) => {
                    super::host::host_log(&format!("updater: install failed: {err}"));
                    let mut status = base_status("error");
                    status.latest_version = manifest.version.clone();
                    status.error = err;
                    set_status(status);
                }
            }
            BUSY.store(false, Ordering::SeqCst);
        })
        .ok();
}

#[cfg(not(target_os = "windows"))]
wrap_task! {
    struct QuitForUpdateTask;

    impl Task {
        fn execute(&self) {
            super::host::close_all_windows();
        }
    }
}

fn installer_extension(url: &str) -> &'static str {
    let clean = url.split(['?', '#']).next().unwrap_or(url).to_ascii_lowercase();
    if clean.ends_with(".run") {
        "run"
    } else if clean.ends_with(".deb") {
        "deb"
    } else if clean.ends_with(".rpm") {
        "rpm"
    } else if clean.ends_with(".appimage") {
        "AppImage"
    } else if cfg!(target_os = "windows") {
        "exe"
    } else {
        "run"
    }
}

fn run_download(manifest: &Manifest) -> Result<PathBuf, String> {
    let dir = bun_core::ProfilePaths::active().root.join("updates");
    std::fs::create_dir_all(&dir).map_err(|e| format!("cannot create updates dir: {e}"))?;
    let safe_version = sanitize_version_for_path(&manifest.version);
    if safe_version.is_empty() {
        return Err("invalid update version".into());
    }
    let setup = dir.join(format!(
        "BunSetup-{safe_version}.{}",
        installer_extension(&manifest.url)
    ));
    let _ = std::fs::remove_file(&setup);
    let total = manifest.size;
    let mut last_percent = 255u8;
    let result = super::http::download(
        &manifest.url,
        MAX_INSTALLER_BYTES,
        url_allowed,
        &setup,
        |received| {
            let percent = if total > 0 {
                ((received.saturating_mul(100) / total).min(99)) as u8
            } else {
                0
            };
            if percent != last_percent {
                last_percent = percent;
                let mut status = base_status("downloading");
                status.latest_version = manifest.version.clone();
                status.notes = manifest.notes.clone();
                status.progress = percent;
                set_status(status);
            }
        },
    );
    let bytes = match result {
        Ok(bytes) => bytes,
        Err(err) => {
            let _ = std::fs::remove_file(&setup);
            return Err(format!("download failed: {err}"));
        }
    };
    if manifest.size > 0 && bytes != manifest.size {
        let _ = std::fs::remove_file(&setup);
        return Err(format!(
            "download size mismatch: expected {}, got {bytes}",
            manifest.size
        ));
    }
    let mut status = base_status("installing");
    status.latest_version = manifest.version.clone();
    status.notes = manifest.notes.clone();
    status.progress = 99;
    set_status(status);
    let actual = sha256_file(&setup)?;
    if !actual.eq_ignore_ascii_case(manifest.sha256.trim()) {
        let _ = std::fs::remove_file(&setup);
        return Err("update SHA-256 verification failed".into());
    }
    Ok(setup)
}

#[cfg(target_os = "windows")]
fn launch_installer(setup: &std::path::Path) -> Result<(), String> {
    // Per-user Inno Setup installer: silent, no restart prompt. Because the
    // installer has CloseApplications/RestartApplications enabled, Restart
    // Manager closes this Bun instance (saving the session) and relaunches it
    // after replacing the files.
    Command::new(setup)
        .args([
            "/VERYSILENT",
            "/SUPPRESSMSGBOXES",
            "/NORESTART",
            "/CLOSEAPPLICATIONS",
        ])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("cannot start installer: {e}"))
}

#[cfg(not(target_os = "windows"))]
fn launch_installer(setup: &std::path::Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;

    let name = setup.to_string_lossy().to_ascii_lowercase();
    if name.ends_with(".deb") || name.ends_with(".rpm") {
        return Err(
            "this update is a system package (.deb/.rpm): install it with your package manager"
                .into(),
        );
    }
    let mut perms = std::fs::metadata(setup)
        .map_err(|e| format!("cannot stat update: {e}"))?
        .permissions();
    perms.set_mode(0o755);
    std::fs::set_permissions(setup, perms).map_err(|e| format!("cannot chmod update: {e}"))?;

    let current = std::env::current_exe().map_err(|e| format!("current exe: {e}"))?;
    let exe_dir = current.parent().map(std::path::Path::to_path_buf);
    let system_install = current
        .to_string_lossy()
        .starts_with("/opt/bun/")
        || current.to_string_lossy().starts_with("/usr/");
    if system_install {
        return Err(
            "Bun is installed as a system package: update it via your package manager".into(),
        );
    }
    let mut cmd = Command::new(setup);
    cmd.arg("--silent")
        .arg("--update")
        .arg("--relaunch")
        .arg("--wait-pid")
        .arg(std::process::id().to_string());
    if let Some(dir) = exe_dir {
        if dir.is_dir() {
            cmd.arg("--dir").arg(dir);
        }
    }
    cmd.stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("cannot start installer: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_comparison() {
        assert!(is_newer("0.2.0", "0.1.0"));
        assert!(is_newer("0.1.1", "0.1.0"));
        assert!(is_newer("v1.0.0", "0.9.9"));
        assert!(is_newer("0.1.0.1", "0.1.0"));
        assert!(!is_newer("0.1.0", "0.1.0"));
        assert!(!is_newer("0.0.9", "0.1.0"));
        assert!(!is_newer("garbage", "0.1.0"));
    }

    #[test]
    fn sha256_hex_and_manifest_validation() {
        assert!(valid_sha256(&"a".repeat(64)));
        assert!(!valid_sha256("abc"));
        assert!(!valid_sha256(&"z".repeat(64)));
        let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
        let file = repo.join("LICENSES.txt");
        if file.is_file() {
            let hash = sha256_file(&file).unwrap();
            assert!(valid_sha256(&hash));
        }
    }
}
