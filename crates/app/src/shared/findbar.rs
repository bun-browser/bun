//! Find-in-page bar: a small frameless popup window (like the "⋮" menu)
//! hosting its own CEF browser, floating above the content browser at the
//! top-right corner of the page. The page sends `find` / `closeFind` queries;
//! the shell drives `BrowserHost::find` on the active content browser and
//! reports `on_find_result` back through `window.__bamFindResult`.

use std::sync::Mutex;

use cef::*;

use super::{host, tabs, window};

/// Width/height of the bar in CSS pixels.
const FINDBAR_WIDTH_CSS: i32 = 356;
const FINDBAR_HEIGHT_CSS: i32 = 46;
/// Gap between the bar and the content edges in CSS pixels.
const FINDBAR_GAP_CSS: i32 = 12;

struct FindBarState {
    hwnd: isize,
    browser: Option<Browser>,
    browser_hwnd: isize,
}

static FINDBAR: Mutex<Option<FindBarState>> = Mutex::new(None);

pub fn is_open() -> bool {
    FINDBAR.lock().map(|guard| guard.is_some()).unwrap_or(false)
}

/// CEF identifier of the find bar browser (0/None when closed or not yet
/// created). Used by `is_trusted_ui` so the bar may send shell queries.
pub fn browser_id() -> Option<i32> {
    FINDBAR.lock().ok().and_then(|guard| {
        guard
            .as_ref()
            .and_then(|state| state.browser.as_ref().map(|browser| browser.identifier()))
    })
}

/// Geometry `(x, y, width, height)` in screen physical pixels: anchored to
/// the top-right corner of the active content area.
fn findbar_rect() -> Option<(i32, i32, i32, i32)> {
    let main = host::main_hwnd();
    if main == 0 {
        return None;
    }
    let content = host::content_rect();
    if content.w <= 0 || content.h <= 0 {
        return None;
    }
    let scale = window::dpi_scale();
    let px = |v: i32| (v as f32 * scale).round() as i32;
    let width = px(FINDBAR_WIDTH_CSS).max(160);
    let height = px(FINDBAR_HEIGHT_CSS).max(28);
    let gap = px(FINDBAR_GAP_CSS);
    let (ox, oy) = window::client_to_screen(main, content.x, content.y);
    let x = (ox + content.w - width - gap).max(ox + gap);
    let y = (oy + gap).max(oy);
    Some((x, y, width, height))
}

/// Opens the find bar, or focuses (and selects the text of) an open one.
pub fn toggle_or_open() {
    if is_open() {
        focus();
        return;
    }
    if let Err(err) = open() {
        host::host_log(&format!("findbar open failed: {err}"));
    }
}

fn open() -> Result<(), String> {
    let main = host::main_hwnd();
    if main == 0 {
        return Err("no main window".into());
    }
    let Some(page_url) = host::popup_page_url("findbar.html") else {
        return Err("ui server not running".into());
    };
    let (x, y, width, height) = findbar_rect().ok_or("no content area")?;
    let scale = window::dpi_scale();
    let hwnd = window::create_findbar_window(x, y, width, height, main, scale)?;
    {
        let mut guard = FINDBAR.lock().map_err(|_| "findbar state poisoned")?;
        *guard = Some(FindBarState {
            hwnd,
            browser: None,
            browser_hwnd: 0,
        });
    }
    host::host_log(&format!("findbar opened at {x},{y} ({width}x{height})"));
    let bounds = Rect {
        x: 0,
        y: 0,
        width,
        height,
    };
    let window_info = WindowInfo {
        runtime_style: RuntimeStyle::ALLOY,
        ..Default::default()
    }
    .set_as_child(host::cef_window(hwnd), &bounds);
    let browser_settings = BrowserSettings::default();
    let url = CefString::from(page_url.as_str());
    let mut client = host::BamClient::new(host::Role::FindBar);
    browser_host_create_browser(
        Some(&window_info),
        Some(&mut client),
        Some(&url),
        Some(&browser_settings),
        None,
        None,
    );
    window::show_findbar_window(hwnd);
    Ok(())
}

/// Called from CEF's `on_after_created` for the find bar browser.
pub fn on_browser_created(browser: Browser) {
    let mut guard = FINDBAR.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(state) = guard.as_mut() {
        state.browser_hwnd = browser
            .host()
            .map(|h| host::raw_window(h.window_handle()))
            .unwrap_or(0);
        state.browser = Some(browser.clone());
        if let Some(h) = browser.host() {
            h.set_focus(1);
        }
        eval_in(Some(&browser), "window.__bamFindFocus && window.__bamFindFocus();");
    } else if let Some(h) = browser.host() {
        // Closed before its browser finished starting.
        window::destroy_child(host::raw_window(h.window_handle()));
    }
}

/// Called from CEF's `on_before_close` for the find bar browser.
pub fn on_browser_closed() {
    if let Ok(mut guard) = FINDBAR.lock() {
        if let Some(state) = guard.as_mut() {
            state.browser = None;
            state.browser_hwnd = 0;
        }
    }
}

/// Closes the find bar (if open) and clears the page highlights.
pub fn close() {
    let state = match FINDBAR.lock() {
        Ok(mut guard) => guard.take(),
        Err(_) => None,
    };
    let Some(state) = state else {
        return;
    };
    host::host_log("findbar closed");
    host::stop_finding_active();
    if state.browser_hwnd != 0 {
        window::destroy_child(state.browser_hwnd);
    }
    if state.hwnd != 0 {
        window::destroy_findbar_window(state.hwnd);
    }
    tabs::focus_active_content();
}

fn eval_in(browser: Option<&Browser>, js: &str) {
    if let Some(frame) = browser.and_then(|browser| browser.main_frame()) {
        let code = CefString::from(js);
        frame.execute_java_script(Some(&code), None, 0);
    }
}

/// Evaluates `js` in the find bar page.
pub fn eval(js: &str) {
    let browser = FINDBAR.lock().ok().and_then(|guard| {
        guard.as_ref().and_then(|state| state.browser.clone())
    });
    if let Some(browser) = browser {
        eval_in(Some(&browser), js);
    }
}

/// Gives keyboard focus to the find bar and selects its current text.
pub fn focus() {
    let browser = FINDBAR.lock().ok().and_then(|guard| {
        guard.as_ref().and_then(|state| state.browser.clone())
    });
    let Some(browser) = browser else {
        return;
    };
    if let Some(host) = browser.host() {
        host.set_focus(1);
    }
    eval_in(Some(&browser), "window.__bamFindFocus && window.__bamFindFocus();");
}

/// Asks the bar page to step to the next/previous match (`direction` ±1).
pub fn next(direction: i32) {
    eval(&format!(
        "window.__bamFindNext && window.__bamFindNext({direction});"
    ));
}

/// Reports match counts from CEF's `FindHandler` to the bar page.
pub fn on_find_result(count: i32, active: i32, final_update: bool) {
    eval(&format!(
        "window.__bamFindResult && window.__bamFindResult({}, {}, {});",
        count.max(0),
        active.max(0),
        if final_update { "true" } else { "false" }
    ));
}

/// Reports an empty / no-page result directly.
pub fn report(count: i32, active: i32) {
    on_find_result(count, active, true);
}

/// Re-anchors the bar to the content area after the window was resized.
pub fn reposition() {
    let Some((x, y, width, height)) = findbar_rect() else {
        return;
    };
    let scale = window::dpi_scale();
    let (hwnd, browser_hwnd) = {
        let Ok(mut guard) = FINDBAR.lock() else {
            return;
        };
        let Some(state) = guard.as_mut() else {
            return;
        };
        (state.hwnd, state.browser_hwnd)
    };
    window::move_findbar_window(hwnd, x, y, width, height, scale);
    if browser_hwnd != 0 {
        window::move_child(
            browser_hwnd,
            &bam_shell::Rect {
                x: 0,
                y: 0,
                w: width,
                h: height,
            },
        );
    }
}
