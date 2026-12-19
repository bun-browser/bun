//! Find-in-page bar: a small frameless popup window (like the "⋮" menu)
//! hosting its own CEF browser, floating above the content browser at the
//! top-right corner of the page. The page sends `find` / `closeFind` queries;
//! the shell drives `BrowserHost::find` on the active content browser and
//! reports `on_find_result` back through `window.__bamFindResult`.
//!
//! Each browser window has its own find bar (at most one per window).

use std::sync::Mutex;

use cef::*;

use super::tabs::WindowId;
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

/// `(window, state)` pairs for all open find bars.
static FINDBARS: Mutex<Vec<(WindowId, FindBarState)>> = Mutex::new(Vec::new());

pub fn is_open(window: WindowId) -> bool {
    FINDBARS
        .lock()
        .map(|guard| guard.iter().any(|(id, _)| *id == window))
        .unwrap_or(false)
}

/// CEF identifier of the find bar browser of `window` (None when closed or
/// not yet created). Used by `is_trusted_ui` so the bar may send shell queries.
pub fn browser_id_of(window: WindowId) -> Option<i32> {
    FINDBARS.lock().ok().and_then(|guard| {
        guard
            .iter()
            .find(|(id, _)| *id == window)
            .and_then(|(_, state)| state.browser.as_ref().map(|b| b.identifier()))
    })
}

/// Identifiers of all find bar browsers (any window).
pub fn browser_ids() -> Vec<i32> {
    FINDBARS
        .lock()
        .ok()
        .map(|guard| {
            guard
                .iter()
                .filter_map(|(_, state)| state.browser.as_ref().map(|b| b.identifier()))
                .collect()
        })
        .unwrap_or_default()
}

/// Geometry `(x, y, width, height)` in screen physical pixels: anchored to
/// the top-right corner of the window's content area.
fn findbar_rect(window: WindowId) -> Option<(i32, i32, i32, i32)> {
    let hwnd = tabs::window_hwnd(window);
    if hwnd == 0 {
        return None;
    }
    let content = host::content_rect(window);
    if content.w <= 0 || content.h <= 0 {
        return None;
    }
    let scale = window::dpi_scale(hwnd);
    let px = |v: i32| (v as f32 * scale).round() as i32;
    let width = px(FINDBAR_WIDTH_CSS).max(160);
    let height = px(FINDBAR_HEIGHT_CSS).max(28);
    let gap = px(FINDBAR_GAP_CSS);
    let (ox, oy) = window::client_to_screen(hwnd, content.x, content.y);
    let x = (ox + content.w - width - gap).max(ox + gap);
    let y = (oy + gap).max(oy);
    Some((x, y, width, height))
}

/// Opens the find bar, or focuses (and selects the text of) an open one.
pub fn toggle_or_open(window: WindowId) {
    if is_open(window) {
        focus(window);
        return;
    }
    if let Err(err) = open(window) {
        host::host_log(&format!("findbar open failed: {err}"));
    }
}

fn open(window: WindowId) -> Result<(), String> {
    let hwnd_owner = tabs::window_hwnd(window);
    if hwnd_owner == 0 {
        return Err("no window".into());
    }
    let Some(page_url) = host::popup_page_url("findbar.html") else {
        return Err("ui server not running".into());
    };
    let (x, y, width, height) = findbar_rect(window).ok_or("no content area")?;
    let scale = window::dpi_scale(hwnd_owner);
    let hwnd = window::create_findbar_window(x, y, width, height, hwnd_owner, scale)?;
    {
        let mut guard = FINDBARS.lock().map_err(|_| "findbar state poisoned")?;
        guard.retain(|(id, _)| *id != window);
        guard.push((
            window,
            FindBarState {
                hwnd,
                browser: None,
                browser_hwnd: 0,
            },
        ));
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
    let mut client = host::BamClient::new(host::Role::FindBar(window));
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
pub fn on_browser_created(window: WindowId, browser: Browser) {
    let mut guard = FINDBARS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some((_, state)) = guard.iter_mut().find(|(id, _)| *id == window) {
        state.browser_hwnd = browser
            .host()
            .map(|h| host::raw_window(h.window_handle()))
            .unwrap_or(0);
        state.browser = Some(browser.clone());
        if let Some(h) = browser.host() {
            h.was_hidden(0);
            h.set_focus(1);
        }
        eval_in(Some(&browser), "window.__bamFindFocus && window.__bamFindFocus();");
    } else if let Some(h) = browser.host() {
        // Closed before its browser finished starting.
        window::destroy_child(host::raw_window(h.window_handle()));
    }
}

/// Called from CEF's `on_before_close` for a find bar browser.
pub fn on_browser_closed(window: WindowId) {
    if let Ok(mut guard) = FINDBARS.lock() {
        if let Some((_, state)) = guard.iter_mut().find(|(id, _)| *id == window) {
            state.browser = None;
            state.browser_hwnd = 0;
        }
    }
}

/// Closes the find bar whose native popup window is `hwnd`.
pub fn close_by_hwnd(hwnd: isize) {
    let window = FINDBARS.lock().ok().and_then(|guard| {
        guard
            .iter()
            .find(|(_, state)| state.hwnd == hwnd)
            .map(|(id, _)| *id)
    });
    if let Some(window) = window {
        close(window);
    }
}

/// Closes the find bar of `window` (if open) and clears the page highlights.
pub fn close(window: WindowId) {
    let state = match FINDBARS.lock() {
        Ok(mut guard) => {
            let pos = guard.iter().position(|(id, _)| *id == window);
            pos.map(|index| guard.remove(index).1)
        }
        Err(_) => None,
    };
    let Some(state) = state else {
        return;
    };
    host::host_log("findbar closed");
    host::stop_finding_active(window);
    if state.browser_hwnd != 0 {
        window::destroy_child(state.browser_hwnd);
    }
    if state.hwnd != 0 {
        window::destroy_findbar_window(state.hwnd);
    }
    tabs::focus_active_content(window);
}

fn eval_in(browser: Option<&Browser>, js: &str) {
    if let Some(frame) = browser.and_then(|browser| browser.main_frame()) {
        let code = CefString::from(js);
        frame.execute_java_script(Some(&code), None, 0);
    }
}

/// Evaluates `js` in the find bar page of `window`.
pub fn eval(window: WindowId, js: &str) {
    let browser = FINDBARS.lock().ok().and_then(|guard| {
        guard
            .iter()
            .find(|(id, _)| *id == window)
            .and_then(|(_, state)| state.browser.clone())
    });
    if let Some(browser) = browser {
        eval_in(Some(&browser), js);
    }
}

/// Gives keyboard focus to the find bar and selects its current text.
pub fn focus(window: WindowId) {
    let browser = FINDBARS.lock().ok().and_then(|guard| {
        guard
            .iter()
            .find(|(id, _)| *id == window)
            .and_then(|(_, state)| state.browser.clone())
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
pub fn next(window: WindowId, direction: i32) {
    eval(
        window,
        &format!("window.__bamFindNext && window.__bamFindNext({direction});"),
    );
}

/// Reports match counts from CEF's `FindHandler` to the bar page.
pub fn on_find_result(window: WindowId, count: i32, active: i32, final_update: bool) {
    eval(
        window,
        &format!(
            "window.__bamFindResult && window.__bamFindResult({}, {}, {});",
            count.max(0),
            active.max(0),
            if final_update { "true" } else { "false" }
        ),
    );
}

/// Reports an empty / no-page result directly.
pub fn report(window: WindowId, count: i32, active: i32) {
    on_find_result(window, count, active, true);
}

/// Re-anchors the bar to the content area after the window was resized.
pub fn reposition(window: WindowId) {
    let Some((x, y, width, height)) = findbar_rect(window) else {
        return;
    };
    let scale = window::dpi_scale(tabs::window_hwnd(window));
    let (hwnd, browser_hwnd) = {
        let Ok(guard) = FINDBARS.lock() else {
            return;
        };
        let Some((_, state)) = guard.iter().find(|(id, _)| *id == window) else {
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
