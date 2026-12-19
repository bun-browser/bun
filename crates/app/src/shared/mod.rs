//! CEF process bootstrap shared by the regular binary and the sandboxed DLL
//! entry point.

use std::path::{Path, PathBuf};

use cef::*;

pub mod host;
pub mod window;

/// Initialises the CEF API hash. Must be called before any other CEF call.
#[allow(dead_code)]
pub fn load_cef() {
    let _ = api_hash(sys::CEF_API_VERSION_LAST, 0);
}

/// Directory with the built Svelte UI, used when running from a `cargo`
/// build tree (no `--ui` switch / `KAZE_UI_DIR` set).
fn dev_ui_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("ui")
        .join("dist")
}

/// Converts a filesystem path into a `file:///` URL with percent-encoded
/// bytes, so non-ASCII user names and spaces work on Windows.
fn file_url(path: &Path) -> String {
    let normalized = path.to_string_lossy().replace('\\', "/");
    let mut out = String::from(if normalized.starts_with('/') {
        "file://"
    } else {
        "file:///"
    });
    for byte in normalized.bytes() {
        let keep = byte.is_ascii_alphanumeric()
            || matches!(byte, b'/' | b':' | b'-' | b'_' | b'.' | b'~');
        if keep {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn switch_value(cmd: &CommandLine, name: &str) -> String {
    let key = CefString::from(name);
    CefString::from(&cmd.switch_value(Some(&key))).to_string()
}

/// URL shown in the first browser at startup.
///
/// Priority: `--url=<...>`, then `--ui=<file or dir>`, then `KAZE_UI_DIR`,
/// then the dev build output in `ui/dist/index.html`.
fn start_url(cmd: &CommandLine) -> String {
    let url = switch_value(cmd, "url");
    if !url.is_empty() {
        return url;
    }

    let mut ui = PathBuf::from(switch_value(cmd, "ui"));
    if ui.as_os_str().is_empty() {
        ui = match std::env::var_os("KAZE_UI_DIR") {
            Some(v) if !v.is_empty() => PathBuf::from(v),
            _ => dev_ui_dir(),
        };
    }
    if ui.is_dir() {
        ui.push("index.html");
    }
    file_url(&ui)
}

pub fn run_main(main_args: &MainArgs, cmd_line: &CommandLine, sandbox_info: *mut u8) {
    let switch = CefString::from("type");
    let is_browser_process = cmd_line.has_switch(Some(&switch)) != 1;

    let ret = execute_process(Some(main_args), None, sandbox_info);

    if is_browser_process {
        assert_eq!(ret, -1, "cannot execute browser process");
    } else {
        // Subprocess (renderer, GPU, utility): CEF takes over and exits.
        let process_type = CefString::from(&cmd_line.switch_value(Some(&switch)));
        eprintln!("[kaze] helper process: {process_type}");
        assert!(ret >= 0, "cannot execute non-browser process");
        return;
    }

    let profile = kaze_core::ProfilePaths::default_profile();
    if let Err(err) = profile.ensure() {
        eprintln!("[kaze] failed to create profile directories: {err}");
    }

    let mut app = host::KazeApp::new();

    let mut settings = Settings {
        no_sandbox: !cfg!(feature = "sandbox") as _,
        ..Default::default()
    };
    settings.cache_path = CefString::from(profile.cache.to_string_lossy().as_ref());
    settings.root_cache_path = CefString::from(profile.data.to_string_lossy().as_ref());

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
    host::host_log("run_main finished");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_url_percent_encodes_non_ascii_and_spaces() {
        let url = file_url(Path::new(r"C:\Users\ぶしゃ\My Projects\index.html"));
        assert!(url.starts_with("file:///C:/Users/"));
        assert!(url.contains("My%20Projects/index.html"));
        assert!(url.is_ascii());
        assert!(!url.contains('\\'));
        assert!(!url.contains(' '));
    }

    #[test]
    fn file_url_keeps_drive_letter_and_slashes() {
        let url = file_url(Path::new(r"C:\kaze\ui\index.html"));
        assert_eq!(url, "file:///C:/kaze/ui/index.html");
    }
}
