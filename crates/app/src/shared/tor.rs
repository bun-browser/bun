//! Built-in Tor mode.
//!
//! Tor runs as a separate, lazily started helper process (`tor.exe` from the
//! bundled Tor Expert Bundle). Nothing from Tor is linked into Bun: the local
//! router simply forwards browser connections to the helper's loopback SOCKS5
//! port. While Tor is disabled no process, thread or socket exists.
//!
//! Kill switch: [`socks_port`] only returns a port while the helper is running;
//! `net_router` never falls back to a direct connection when Tor is enabled.

use std::io::{Read, Seek, SeekFrom};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, Ordering};
use std::sync::Mutex;
use std::time::Duration;

const STATE_OFF: u8 = 0;
const STATE_STARTING: u8 = 1;
const STATE_READY: u8 = 2;
const STATE_ERROR: u8 = 3;

/// Loopback SOCKS5 port of the running Tor helper (0 when not running).
static SOCKS_PORT: AtomicU32 = AtomicU32::new(0);
static STATE: AtomicU8 = AtomicU8::new(STATE_OFF);
static PROGRESS: AtomicU8 = AtomicU8::new(0);
static DETAIL: Mutex<String> = Mutex::new(String::new());
static PROCESS: Mutex<Option<Child>> = Mutex::new(None);
static GENERATION: AtomicU64 = AtomicU64::new(0);
/// Set once CEF is initialized and posting UI tasks is safe.
static UI_READY: AtomicBool = AtomicBool::new(false);

fn set_detail(text: &str) {
    if let Ok(mut guard) = DETAIL.lock() {
        *guard = text.to_string();
    }
}

fn notify_ui() {
    if UI_READY.load(Ordering::SeqCst) {
        super::host::schedule_network_state_emit();
    }
}

/// Called once from `on_context_initialized` (CEF is up, UI tasks allowed).
pub fn mark_ui_ready() {
    UI_READY.store(true, Ordering::SeqCst);
    notify_ui();
}

fn set_error(detail: String) {
    set_detail(&detail);
    PROGRESS.store(0, Ordering::SeqCst);
    SOCKS_PORT.store(0, Ordering::SeqCst);
    STATE.store(STATE_ERROR, Ordering::SeqCst);
    notify_ui();
}

/// `(state, progress_percent, detail)` for the UI / IPC status.
pub fn status() -> (String, u8, String) {
    let state = match STATE.load(Ordering::SeqCst) {
        STATE_STARTING => "starting",
        STATE_READY => "ready",
        STATE_ERROR => "error",
        _ => "off",
    };
    let detail = DETAIL.lock().map(|g| g.clone()).unwrap_or_default();
    (state.to_string(), PROGRESS.load(Ordering::SeqCst), detail)
}

/// Loopback SOCKS5 port while the Tor helper is running (kill-switch gate).
pub fn socks_port() -> Option<u16> {
    let state = STATE.load(Ordering::SeqCst);
    if state != STATE_STARTING && state != STATE_READY {
        return None;
    }
    let port = SOCKS_PORT.load(Ordering::SeqCst);
    (port != 0).then_some(port as u16)
}

#[cfg(target_os = "windows")]
const TOR_BIN: &str = "tor.exe";
#[cfg(not(target_os = "windows"))]
const TOR_BIN: &str = "tor";

/// Directory containing the bundled Tor helper (`<exe dir>/tor`).
fn tor_dir() -> Option<PathBuf> {
    if super::dev_hooks_enabled() {
        if let Some(dir) = std::env::var_os("BUN_TOR_DIR") {
            let path = PathBuf::from(dir);
            if path.join(TOR_BIN).is_file() {
                return Some(path);
            }
        }
    }
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?.join("tor");
    dir.join(TOR_BIN).is_file().then_some(dir)
}

fn work_dir() -> PathBuf {
    bun_core::ProfilePaths::active().root.join("tor")
}

fn free_port() -> Result<u16, String> {
    let listener = TcpListener::bind(("127.0.0.1", 0)).map_err(|e| format!("bind: {e}"))?;
    let port = listener
        .local_addr()
        .map_err(|e| format!("local_addr: {e}"))?
        .port();
    drop(listener);
    Ok(port)
}

fn copy_if_needed(src: &std::path::Path, dst: &std::path::Path) -> Result<(), String> {
    let same = match (std::fs::metadata(src), std::fs::metadata(dst)) {
        (Ok(a), Ok(b)) => a.len() == b.len(),
        _ => false,
    };
    if !same {
        std::fs::copy(src, dst).map_err(|e| format!("copy {}: {e}", src.display()))?;
    }
    Ok(())
}

fn spawn_tor(gen: u64, port: u16) -> Result<Child, String> {
    let dir = tor_dir()
        .ok_or_else(|| format!("Tor runtime is not bundled (tor/{TOR_BIN} missing)"))?;
    let work = work_dir();
    std::fs::create_dir_all(&work).map_err(|e| format!("create tor dir: {e}"))?;
    copy_if_needed(&dir.join("geoip"), &work.join("geoip"))?;
    copy_if_needed(&dir.join("geoip6"), &work.join("geoip6"))?;
    let _ = std::fs::remove_file(work.join("tor.log"));
    // Relative paths keep the torrc pure ASCII even when the Windows profile
    // path contains non-ASCII characters; tor resolves them against its cwd.
    let torrc = format!(
        "DataDirectory data\n\
         GeoIPFile geoip\n\
         GeoIPv6File geoip6\n\
         SocksPort 127.0.0.1:{port}\n\
         ClientOnly 1\n\
         MaxMemInQueues 32 MB\n\
         Log notice file tor.log\n\
         SafeLogging 1\n\
         AvoidDiskWrites 1\n"
    );
    std::fs::write(work.join("torrc"), torrc).map_err(|e| format!("write torrc: {e}"))?;

    let mut cmd = Command::new(dir.join(TOR_BIN));
    cmd.arg("-f")
        .arg("torrc")
        .current_dir(&work)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // The Linux Expert Bundle ships libssl/libcrypto/libevent next to the
    // tor binary; make sure the dynamic loader finds them there.
    #[cfg(not(target_os = "windows"))]
    {
        let mut parts: Vec<PathBuf> = vec![dir.clone()];
        if let Some(existing) = std::env::var_os("LD_LIBRARY_PATH") {
            parts.extend(std::env::split_paths(&existing));
        }
        if let Ok(joined) = std::env::join_paths(parts) {
            cmd.env("LD_LIBRARY_PATH", joined);
        }
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let child = cmd.spawn().map_err(|e| format!("cannot start Tor: {e}"))?;
    if GENERATION.load(Ordering::SeqCst) != gen {
        // Cancelled while spawning.
        let mut child = child;
        let _ = child.kill();
        let _ = child.wait();
        return Err("cancelled".into());
    }
    Ok(child)
}

fn monitor(gen: u64, work: PathBuf) {
    let log_path = work.join("tor.log");
    let mut offset: u64 = 0;
    let mut pending = String::new();
    loop {
        std::thread::sleep(Duration::from_millis(if STATE.load(Ordering::SeqCst) == STATE_READY {
            1500
        } else {
            250
        }));
        if GENERATION.load(Ordering::SeqCst) != gen {
            return;
        }
        // Parse newly appended log lines for bootstrap progress / errors.
        if let Ok(mut file) = std::fs::File::open(&log_path) {
            if file.seek(SeekFrom::Start(offset)).is_ok() {
                let mut bytes = Vec::new();
                if file.read_to_end(&mut bytes).is_ok() {
                    offset += bytes.len() as u64;
                    pending.push_str(&String::from_utf8_lossy(&bytes));
                    while let Some(pos) = pending.find('\n') {
                        let line: String = pending.drain(..=pos).collect();
                        if let Some(rest) = line.split("Bootstrapped ").nth(1) {
                            if let Some(num) = rest.split('%').next() {
                                if let Ok(percent) = num.trim().parse::<u8>() {
                                    if GENERATION.load(Ordering::SeqCst) == gen {
                                        let percent = percent.min(100);
                                        let old = PROGRESS.swap(percent, Ordering::SeqCst);
                                        let mut changed = old != percent;
                                        if percent >= 100
                                            && STATE.load(Ordering::SeqCst) != STATE_READY
                                        {
                                            STATE.store(STATE_READY, Ordering::SeqCst);
                                            changed = true;
                                        }
                                        if changed {
                                            notify_ui();
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        // Detect an unexpected exit.
        let exited = {
            let mut guard = PROCESS.lock().unwrap_or_else(|p| p.into_inner());
            match guard.as_mut() {
                Some(child) => match child.try_wait() {
                    Ok(Some(status)) => Some(format!("Tor exited ({status})")),
                    Ok(None) => None,
                    Err(err) => Some(format!("Tor wait failed: {err}")),
                },
                None => Some("Tor stopped".into()),
            }
        };
        if let Some(reason) = exited {
            if GENERATION.load(Ordering::SeqCst) == gen {
                if let Ok(mut guard) = PROCESS.lock() {
                    let _ = guard.take();
                }
                set_error(reason);
            }
            return;
        }
    }
}

/// Starts the Tor helper if it is not already running (non-blocking).
pub fn start() {
    let guard = PROCESS.lock().unwrap_or_else(|p| p.into_inner());
    if guard.is_some() {
        return;
    }
    let gen = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    STATE.store(STATE_STARTING, Ordering::SeqCst);
    PROGRESS.store(0, Ordering::SeqCst);
    set_detail("");
    let port = match free_port() {
        Ok(port) => port,
        Err(err) => {
            set_error(err);
            return;
        }
    };
    SOCKS_PORT.store(port as u32, Ordering::SeqCst);
    let work = work_dir();
    let spawned = std::thread::Builder::new()
        .name("bun-tor".into())
        .spawn(move || match spawn_tor(gen, port) {
            Ok(child) => {
                if GENERATION.load(Ordering::SeqCst) != gen {
                    let mut child = child;
                    let _ = child.kill();
                    let _ = child.wait();
                    return;
                }
                {
                    let mut guard = PROCESS.lock().unwrap_or_else(|p| p.into_inner());
                    *guard = Some(child);
                }
                monitor(gen, work);
            }
            Err(err) => {
                if GENERATION.load(Ordering::SeqCst) == gen {
                    set_error(err);
                }
            }
        });
    if spawned.is_err() {
        set_error("cannot start Tor thread".into());
    }
}

/// Stops the Tor helper (if running).
pub fn stop() {
    GENERATION.fetch_add(1, Ordering::SeqCst);
    let child = PROCESS.lock().unwrap_or_else(|p| p.into_inner()).take();
    if let Some(mut child) = child {
        let _ = child.kill();
        let _ = child.wait();
    }
    SOCKS_PORT.store(0, Ordering::SeqCst);
    PROGRESS.store(0, Ordering::SeqCst);
    set_detail("");
    STATE.store(STATE_OFF, Ordering::SeqCst);
}

/// Enables or disables Tor mode at runtime.
pub fn set_enabled(enabled: bool) {
    if enabled {
        start();
    } else {
        stop();
    }
}

/// Called when the browser exits.
pub fn shutdown() {
    stop();
}
