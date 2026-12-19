//! Browser-process host: CEF application hooks, browser registry, and the
//! glue between CEF callbacks and the native window.

use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::Mutex;

use cef::*;

use super::window;

/// The rest of the host passes native window handles as `isize`; CEF has its
/// own handle types per platform, converted here.
#[cfg(target_os = "windows")]
fn cef_window(raw: isize) -> sys::HWND {
    sys::HWND(raw as *mut _)
}

#[cfg(target_os = "windows")]
fn raw_window(handle: sys::HWND) -> isize {
    handle.0 as isize
}

#[cfg(not(target_os = "windows"))]
fn cef_window(raw: isize) -> sys::cef_window_handle_t {
    raw as _
}

#[cfg(not(target_os = "windows"))]
fn raw_window(handle: sys::cef_window_handle_t) -> isize {
    handle as _
}

/// Raw handle (`HWND` as `isize`) of the main native window, 0 when none.
static MAIN_HWND: AtomicIsize = AtomicIsize::new(0);

/// Browsers hosted by the main window. All CEF callbacks in the browser
/// process run on the UI thread, so the mutex is effectively uncontended.
static BROWSERS: Mutex<Vec<Entry>> = Mutex::new(Vec::new());

/// Set once the user asked to close the window.
static CLOSING: AtomicBool = AtomicBool::new(false);

/// What a hosted browser is used for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// Full-window browser rendering the sidebar, toolbar and backdrop.
    Ui,
    /// Page content of the active tab (M1).
    #[allow(dead_code)]
    Content,
}

struct Entry {
    role: Role,
    browser: Browser,
}

wrap_app! {
    pub struct KazeApp;

    impl App {
        fn browser_process_handler(&self) -> Option<BrowserProcessHandler> {
            Some(KazeBrowserProcessHandler::new())
        }

        fn on_before_command_line_processing(
            &self,
            _process_type: Option<&CefString>,
            command_line: Option<&mut CommandLine>,
        ) {
            let Some(cmd) = command_line else {
                return;
            };
            // M0 only: the Svelte UI is loaded from ui/dist over file:// and
            // Chromium blocks ES module scripts there without this switch.
            // M1 serves the UI from a kaze:// scheme handler instead; remove.
            cmd.append_switch(Some(&CefString::from("allow-file-access-from-files")));
        }
    }
}

wrap_browser_process_handler! {
    struct KazeBrowserProcessHandler;

    impl BrowserProcessHandler {
        fn on_context_initialized(&self) {
            on_context_initialized();
        }
    }
}

fn on_context_initialized() {
    let cmd = command_line_get_global().expect("global command line");
    let url = super::start_url(&cmd);
    host_log(&format!("context initialized, start url = {url}"));

    let width = 1280;
    let height = 800;
    let hwnd = match window::create_main_window(kaze_core::APP_NAME, width, height) {
        Ok(hwnd) => hwnd,
        Err(err) => {
            eprintln!("[kaze] cannot create main window: {err}");
            quit_message_loop();
            return;
        }
    };
    MAIN_HWND.store(hwnd, Ordering::SeqCst);

    let (client_w, client_h) = window::client_size(hwnd);
    let bounds = Rect {
        x: 0,
        y: 0,
        width: client_w,
        height: client_h,
    };

    // Alloy (chrome-less) runtime style gives us plain native child windows
    // with no Chromium-owned frame, toolbar or menus.
    let window_info = WindowInfo {
        runtime_style: RuntimeStyle::ALLOY,
        ..Default::default()
    }
    .set_as_child(cef_window(hwnd), &bounds);

    let browser_settings = BrowserSettings::default();
    let url = CefString::from(url.as_str());
    let mut client = KazeClient::new(Role::Ui);
    browser_host_create_browser(
        Some(&window_info),
        Some(&mut client),
        Some(&url),
        Some(&browser_settings),
        None,
        None,
    );

    window::show_main_window(hwnd);
}

wrap_client! {
    struct KazeClient {
        role: Role,
    }

    impl Client {
        fn display_handler(&self) -> Option<DisplayHandler> {
            Some(KazeDisplayHandler::new())
        }

        fn life_span_handler(&self) -> Option<LifeSpanHandler> {
            Some(KazeLifeSpanHandler::new(self.role))
        }
    }
}

wrap_display_handler! {
    struct KazeDisplayHandler;

    impl DisplayHandler {
        fn on_title_change(&self, _browser: Option<&mut Browser>, title: Option<&CefString>) {
            let (Some(title), hwnd) = (title, MAIN_HWND.load(Ordering::SeqCst)) else {
                return;
            };
            if hwnd != 0 {
                let title = title.to_string();
                let full_title = if title == kaze_core::APP_NAME {
                    title
                } else {
                    format!("{title} — {}", kaze_core::APP_NAME)
                };
                window::set_title(hwnd, &full_title);
            }
        }
    }
}

wrap_life_span_handler! {
    struct KazeLifeSpanHandler {
        role: Role,
    }

    impl LifeSpanHandler {
        fn on_after_created(&self, browser: Option<&mut Browser>) {
            if let Some(browser) = browser.cloned() {
                on_browser_created(self.role, browser);
            }
        }

        fn do_close(&self, _browser: Option<&mut Browser>) -> i32 {
            // CEF semantics: 0 = allow the close, non-zero = cancel it.
            // The window gets torn down once the last browser reports
            // on_before_close.
            0
        }

        fn on_before_close(&self, browser: Option<&mut Browser>) {
            if let Some(mut browser) = browser.cloned() {
                on_browser_closed(&mut browser);
            }
        }
    }
}

fn on_browser_created(role: Role, browser: Browser) {
    if let Ok(mut browsers) = BROWSERS.lock() {
        browsers.push(Entry { role, browser });
        host_log(&format!("browser created ({role:?}), total={}", browsers.len()));
    }
}

fn on_browser_closed(browser: &mut Browser) {
    let remaining = {
        let Ok(mut browsers) = BROWSERS.lock() else {
            return;
        };
        if let Some(pos) = browsers.iter().position(|entry| {
            let candidate = entry.browser.clone();
            candidate.is_same(Some(browser)) != 0
        }) {
            browsers.remove(pos);
        }
        browsers.len()
    };
    host_log(&format!("browser closed, remaining={remaining}"));
    if remaining == 0 {
        quit_message_loop();
    }
}

/// Raw handle of the main native window, 0 when it does not exist.
pub fn main_hwnd() -> isize {
    MAIN_HWND.load(Ordering::SeqCst)
}

/// Appends a line to `logs/host.log` of the default profile. There is no
/// console attached in sandbox mode, so this is how the host reports lifecycle
/// events while the browser is young.
pub fn host_log(msg: &str) {
    use std::io::Write;
    let path = kaze_core::ProfilePaths::default_profile()
        .logs
        .join("host.log");
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(file, "{msg}");
    }
}

/// Called from the window procedure on `WM_SIZE`.
pub fn on_main_window_resized(width: i32, height: i32) {
    let layout = kaze_shell::Layout::for_window(width, height, window::dpi_scale());
    let moves: Vec<(isize, kaze_shell::Rect)> = {
        let Ok(browsers) = BROWSERS.lock() else {
            return;
        };
        browsers
            .iter()
            .filter_map(|entry| {
                let host = entry.browser.host()?;
                let rect = match entry.role {
                    Role::Ui => layout.ui,
                    Role::Content => layout.content,
                };
                host.was_resized();
                Some((raw_window(host.window_handle()), rect))
            })
            .collect()
    };
    for (child, rect) in moves {
        window::move_child(child, &rect);
    }
}

/// Called from the window procedure on `WM_CLOSE`.
pub fn on_close_requested() {
    if CLOSING.swap(true, Ordering::SeqCst) {
        // WM_CLOSE can arrive more than once while we are tearing down.
        return;
    }
    host_log("close requested");

    // The browsers are child windows, so CEF does not own the top-level
    // window: we ask every browser to close (best effort) and destroy the
    // main window ourselves. Destroying it destroys the CEF child windows,
    // which fires on_before_close for each browser; the last one ends the
    // message loop.
    let hosts: Vec<BrowserHost> = {
        let Ok(browsers) = BROWSERS.lock() else {
            return;
        };
        browsers.iter().filter_map(|entry| entry.browser.host()).collect()
    };
    for host in hosts {
        host.close_browser(0);
    }

    let hwnd = MAIN_HWND.swap(0, Ordering::SeqCst);
    if hwnd != 0 {
        window::destroy_main_window(hwnd);
    } else {
        window::quit_main_loop();
    }
}

/// Destroys the native window, if it still exists. Called after the CEF
/// message loop returned.
pub fn destroy_window() {
    let hwnd = MAIN_HWND.swap(0, Ordering::SeqCst);
    if hwnd != 0 {
        window::destroy_main_window(hwnd);
        host_log("main window destroyed");
    }
}
