//! CEF process bootstrap shared by the regular binary and the sandboxed DLL
//! entry point.

use std::path::{Path, PathBuf};

use cef::*;

pub mod adblock;
pub mod bridge;
pub mod doh;
pub mod extensions;
pub mod findbar;
pub mod host;
pub mod http;
pub mod library;
pub mod net_router;
pub mod tabs;
pub mod tor;
pub mod transfer;
pub mod updater;
pub mod ui_server;
pub mod welcome;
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

/// Development-only overrides (`--ui`, `--lists`, `BUN_UI_DIR`, ...) are
/// honoured in debug builds or when the process was explicitly launched with
/// remote debugging enabled (automation/tests). A normal release launch
/// ignores environment variables so a hostile local environment can never
/// redirect the trusted UI to attacker-controlled code.
pub fn dev_hooks_enabled() -> bool {
    if cfg!(debug_assertions) {
        return true;
    }
    std::env::args().any(|arg| {
        arg == "--remote-debugging-port" || arg.starts_with("--remote-debugging-port=")
    })
}

/// Directory with the built Svelte UI (contains `index.html`).
///
/// Priority: `--ui=<dir|index.html>` / `BUN_UI_DIR` (dev only), `<exe dir>/ui`
/// (written by `xtask bundle`), then a relative `ui/dist` dev build output.
fn resolve_ui_dir(cmd: &CommandLine) -> PathBuf {
    if dev_hooks_enabled() {
        let from_switch = PathBuf::from(switch_value(cmd, "ui"));
        if !from_switch.as_os_str().is_empty() {
            return normalize_ui_dir(from_switch);
        }
        if let Some(dir) = std::env::var_os("BUN_UI_DIR").filter(|v| !v.is_empty()) {
            return normalize_ui_dir(PathBuf::from(dir));
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let bundled = dir.join("ui");
            if bundled.join("index.html").is_file() {
                return bundled;
            }
        }
    }
    PathBuf::from("ui").join("dist")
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
/// Priority: `--lists=<dir>` / `BUN_LISTS_DIR` (dev only), `<exe dir>/lists`
/// (written by `xtask bundle`), then a relative `lists/` dev directory.
fn resolve_lists_dir(cmd: &CommandLine) -> PathBuf {
    if dev_hooks_enabled() {
        let from_switch = PathBuf::from(switch_value(cmd, "lists"));
        if !from_switch.as_os_str().is_empty() {
            return from_switch;
        }
        if let Some(dir) = std::env::var_os("BUN_LISTS_DIR").filter(|v| !v.is_empty()) {
            return PathBuf::from(dir);
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let bundled = dir.join("lists");
            if bundled.is_dir() {
                return bundled;
            }
        }
    }
    PathBuf::from("lists")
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

/// Strips API-key-like variables from this process environment before CEF
/// spawns renderer/GPU/utility child processes (they inherit the environment
/// block). Bun itself never needs such variables; keeping them out of child
/// processes limits the blast radius of a renderer compromise or crash dump.
fn sanitize_environment() {
    const SENSITIVE: &[&str] = &["KEY", "TOKEN", "SECRET", "PASS", "CREDENTIAL", "AUTH"];
    let names: Vec<std::ffi::OsString> = std::env::vars_os()
        .map(|(name, _)| name)
        .filter(|name| {
            // X11 needs the path to the display cookie file on XWayland and Xvfb.
            #[cfg(target_os = "linux")]
            if name == "XAUTHORITY" {
                return false;
            }
            let upper = name.to_string_lossy().to_ascii_uppercase();
            !upper.starts_with("BUN_")
                && SENSITIVE.iter().any(|needle| upper.contains(needle))
        })
        .collect();
    for name in names {
        std::env::remove_var(&name);
    }
}

/// Removes `bun-ephemeral-*` directories left behind by crashed runs older
/// than a week (recent ones might belong to another running Bun instance).
fn cleanup_stale_ephemeral_dirs() {
    let Ok(entries) = std::fs::read_dir(std::env::temp_dir()) else {
        return;
    };
    let now = std::time::SystemTime::now();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with("bun-ephemeral-") {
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
    // renderer subprocesses need `BunApp::render_process_handler` to install
    // the renderer side of the message router (the JS `window.cefQuery`).
    let mut app = host::BunApp::new();
    let ret = execute_process(Some(main_args), Some(&mut app), sandbox_info);

    if is_browser_process {
        assert_eq!(ret, -1, "cannot execute browser process");
    } else {
        // Subprocess (renderer, GPU, utility): CEF takes over and exits.
        let process_type = CefString::from(&cmd_line.switch_value(Some(&switch)));
        eprintln!("[bun] helper process: {process_type}");
        assert!(ret >= 0, "cannot execute non-browser process");
        return;
    }

    // Set Bun's own taskbar/notification identity before any window exists
    // (the launcher is CEF's bootstrap.exe, which has no AUMID of its own).
    #[cfg(target_os = "windows")]
    window::set_app_user_model_id("Bun.Browser");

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
            "bun-ephemeral-{}-{}",
            std::process::id(),
            ui_server::random_hex(4)
        ))
    });
    let profile = match &ephemeral_root {
        Some(root) => bun_core::ProfilePaths::under(root, "default"),
        None => bun_core::ProfilePaths::default_profile(),
    };
    bun_core::ProfilePaths::set_active(profile.clone());
    host::set_ephemeral(ephemeral);
    if let Err(err) = profile.ensure() {
        eprintln!("[bun] failed to create profile directories: {err}");
    }

    // Local SOCKS5/HTTP router for CEF, DoH resolution and Bun's internal
    // HTTP clients. Started before CEF initialises so the proxy switches in
    // on_before_command_line_processing already know the loopback port.
    let boot_settings = bun_core::settings::Settings::load(&profile.settings_file());
    match net_router::start(boot_settings.network.clone()) {
        Ok((socks_port, http_port)) => host::host_log(&format!(
            "network router: socks=127.0.0.1:{socks_port} http=127.0.0.1:{http_port} doh={} provider={} strict={}",
            boot_settings.network.doh_enabled,
            boot_settings.network.doh_provider.id(),
            boot_settings.network.doh_strict
        )),
        Err(err) => host::host_log(&format!("network router failed to start: {err}")),
    }
    if boot_settings.network.tor_enabled {
        tor::start();
        host::host_log("tor: enabled at startup");
    }

    let mut settings = Settings {
        no_sandbox: !cfg!(feature = "sandbox") as _,
        ..Default::default()
    };
    // On Linux we run our own X11 + CEF pump loop (`window::run_event_loop`).
    #[cfg(target_os = "linux")]
    {
        settings.external_message_pump = 1;
    }
    sanitize_environment();
    settings.cache_path = CefString::from(profile.cache.to_string_lossy().as_ref());
    // CEF requires cache_path to live below root_cache_path; the profile root
    // is the common parent of both `cache/` and `data/`.
    settings.root_cache_path = CefString::from(profile.root.to_string_lossy().as_ref());
    settings.log_file = CefString::from(profile.logs.join("cef.log").to_string_lossy().as_ref());
    settings.log_severity = LogSeverity::WARNING;
    // Remove a stale CEF debug.log next to the executable (older builds wrote
    // one there with local profile paths in it).
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let _ = std::fs::remove_file(dir.join("debug.log"));
        }
    }

    assert_eq!(
        initialize(Some(main_args), Some(&settings), Some(&mut app), sandbox_info),
        1,
        "cef_initialize failed"
    );

    #[cfg(target_os = "windows")]
    run_message_loop();
    #[cfg(target_os = "linux")]
    window::run_event_loop();
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    run_message_loop();
    host::host_log("message loop exited");
    tor::shutdown();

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
