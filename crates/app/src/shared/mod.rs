//! CEF process bootstrap shared by the regular binary and the sandboxed DLL
//! entry point.

use std::path::{Path, PathBuf};

use cef::*;

pub mod adblock;
pub mod bridge;
pub mod extensions;
pub mod findbar;
pub mod host;
pub mod http;
pub mod library;
pub mod tabs;
pub mod transfer;
pub mod ui_server;
pub mod window;

/// Initialises the CEF API hash. Must be called before any other CEF call.
#[allow(dead_code)]
pub fn load_cef() {
    let _ = api_hash(sys::CEF_API_VERSION_LAST, 0);
}

fn switch_value(cmd: &CommandLine, name: &str) -> String {
    let key = CefString::from(name);
    CefString::from(&cmd.switch_value(Some(&key))).to_string()
}

/// Directory with the built Svelte UI (contains `index.html`).
///
/// Priority: `--ui=<dir|index.html>`, `BAM_UI_DIR`, `<exe dir>/ui` (written
/// by `xtask bundle`), then the dev build output `ui/dist` in the source tree.
fn resolve_ui_dir(cmd: &CommandLine) -> PathBuf {
    let from_switch = PathBuf::from(switch_value(cmd, "ui"));
    if !from_switch.as_os_str().is_empty() {
        return normalize_ui_dir(from_switch);
    }
    if let Some(dir) = std::env::var_os("BAM_UI_DIR").filter(|v| !v.is_empty()) {
        return normalize_ui_dir(PathBuf::from(dir));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let bundled = dir.join("ui");
            if bundled.join("index.html").is_file() {
                return bundled;
            }
        }
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("ui")
        .join("dist")
}

fn normalize_ui_dir(path: PathBuf) -> PathBuf {
    if path.is_file() {
        path.parent().map(Path::to_path_buf).unwrap_or(path)
    } else {
        path
    }
}

/// Directory with the adblock filter lists (`*.txt`).
///
/// Priority: `--lists=<dir>`, `BAM_LISTS_DIR`, `<exe dir>/lists` (written by
/// `xtask bundle`), then the `lists/` directory in the source tree.
fn resolve_lists_dir(cmd: &CommandLine) -> PathBuf {
    let from_switch = PathBuf::from(switch_value(cmd, "lists"));
    if !from_switch.as_os_str().is_empty() {
        return from_switch;
    }
    if let Some(dir) = std::env::var_os("BAM_LISTS_DIR").filter(|v| !v.is_empty()) {
        return PathBuf::from(dir);
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let bundled = dir.join("lists");
            if bundled.is_dir() {
                return bundled;
            }
        }
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("lists")
}

/// `--url=<...>` target opened at startup, if any.
fn start_url(cmd: &CommandLine) -> Option<String> {
    let url = switch_value(cmd, "url");
    if url.trim().is_empty() {
        None
    } else {
        Some(url)
    }
}

/// Removes `bam-ephemeral-*` directories left behind by crashed runs older
/// than a week (recent ones might belong to another running Bam instance).
fn cleanup_stale_ephemeral_dirs() {
    let Ok(entries) = std::fs::read_dir(std::env::temp_dir()) else {
        return;
    };
    let now = std::time::SystemTime::now();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with("bam-ephemeral-") {
            continue;
        }
        let path = entry.path();
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if !meta.is_dir() {
            continue;
        }
        let old = meta
            .modified()
            .ok()
            .and_then(|modified| now.duration_since(modified).ok())
            .map(|age| age.as_secs() > 7 * 24 * 3600)
            .unwrap_or(false);
        if old {
            let _ = std::fs::remove_dir_all(path);
        }
    }
}

pub fn run_main(main_args: &MainArgs, cmd_line: &CommandLine, sandbox_info: *mut u8) {
    let switch = CefString::from("type");
    let is_browser_process = cmd_line.has_switch(Some(&switch)) != 1;

    // The application object must be handed to `execute_process` as well:
    // renderer subprocesses need `BamApp::render_process_handler` to install
    // the renderer side of the message router (the JS `window.cefQuery`).
    let mut app = host::BamApp::new();
    let ret = execute_process(Some(main_args), Some(&mut app), sandbox_info);

    if is_browser_process {
        assert_eq!(ret, -1, "cannot execute browser process");
    } else {
        // Subprocess (renderer, GPU, utility): CEF takes over and exits.
        let process_type = CefString::from(&cmd_line.switch_value(Some(&switch)));
        eprintln!("[bam] helper process: {process_type}");
        assert!(ret >= 0, "cannot execute non-browser process");
        return;
    }

    // `--ephemeral` (alias `--private`): a throw-away profile in the temp
    // directory, wiped after shutdown. Nothing is read from or written to the
    // persistent profile (no session restore, no saved settings).
    let ephemeral =
        cmd_line.has_switch(Some(&CefString::from("ephemeral"))) == 1
            || cmd_line.has_switch(Some(&CefString::from("private"))) == 1;
    if ephemeral {
        cleanup_stale_ephemeral_dirs();
    }
    let ephemeral_root = ephemeral.then(|| {
        std::env::temp_dir().join(format!(
            "bam-ephemeral-{}-{}",
            std::process::id(),
            ui_server::random_hex(4)
        ))
    });
    let profile = match &ephemeral_root {
        Some(root) => bam_core::ProfilePaths::under(root, "default"),
        None => bam_core::ProfilePaths::default_profile(),
    };
    bam_core::ProfilePaths::set_active(profile.clone());
    host::set_ephemeral(ephemeral);
    if let Err(err) = profile.ensure() {
        eprintln!("[bam] failed to create profile directories: {err}");
    }

    let mut settings = Settings {
        no_sandbox: !cfg!(feature = "sandbox") as _,
        ..Default::default()
    };
    settings.cache_path = CefString::from(profile.cache.to_string_lossy().as_ref());
    settings.root_cache_path = CefString::from(profile.data.to_string_lossy().as_ref());
    settings.log_file = CefString::from(profile.logs.join("cef.log").to_string_lossy().as_ref());
    settings.log_severity = LogSeverity::WARNING;

    assert_eq!(
        initialize(Some(main_args), Some(&settings), Some(&mut app), sandbox_info),
        1,
        "cef_initialize failed"
    );

    run_message_loop();
    host::host_log("message loop exited");

    shutdown();
    host::host_log("cef shutdown done");
    host::destroy_window();
    // Pending full-snapshot export/import runs here, after CEF shut down and
    // the profile files are consistent; it writes the result and relaunches.
    host::run_post_shutdown();
    if let Some(root) = ephemeral_root {
        let _ = std::fs::remove_dir_all(&root);
    }
    host::host_log("run_main finished");
}
