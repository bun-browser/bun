//! Tab model and tab-related commands.
//!
//! Everything here runs on the CEF UI thread. The invariant that keeps this
//! simple: the `STATE` mutex is never held while calling into CEF, the window
//! backend or the bridge, because those may synchronously call back into this
//! module (e.g. `close_browser` -> `on_before_close` -> `detach_browser`).
//!
//! A tab is either a "new tab page" (no content browser; the UI browser's
//! backdrop is visible) or owns exactly one content browser.

use std::sync::Mutex;

use cef::*;
use kaze_ipc::{ShellEvent, TabId, TabInfo, UiCommand, WindowAction};

use super::{bridge, host, window};

pub const NEWTAB_TITLE: &str = "New tab";

pub struct Tab {
    pub id: TabId,
    pub title: String,
    pub url: String,
    pub loading: bool,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    /// `None` while the tab shows the new-tab page (or its browser is still
    /// starting up).
    pub browser: Option<Browser>,
    pub browser_id: Option<i32>,
}

impl Tab {
    fn new_tab(id: TabId) -> Self {
        Self {
            id,
            title: NEWTAB_TITLE.to_string(),
            url: kaze_core::url::NEWTAB_URL.to_string(),
            loading: false,
            can_go_back: false,
            can_go_forward: false,
            browser: None,
            browser_id: None,
        }
    }

    fn info(&self) -> TabInfo {
        TabInfo {
            id: self.id,
            title: self.title.clone(),
            url: self.url.clone(),
            loading: self.loading,
        }
    }
}

pub struct TabsState {
    pub tabs: Vec<Tab>,
    pub active: TabId,
    pub next_id: TabId,
}

static STATE: Mutex<Option<TabsState>> = Mutex::new(None);
static START_URL: Mutex<Option<String>> = Mutex::new(None);

/// Creates the initial new-tab page. `start_url` (from `--url=`) is opened as
/// soon as the UI browser exists.
pub fn init(start_url: Option<String>) {
    if let Ok(mut slot) = START_URL.lock() {
        *slot = start_url;
    }
    let state = TabsState {
        tabs: vec![Tab::new_tab(1)],
        active: 1,
        next_id: 2,
    };
    if let Ok(mut guard) = STATE.lock() {
        *guard = Some(state);
    }
}

/// Opens the `--url=` target, if any. Runs as a posted UI-thread task after
/// the UI browser has been created.
pub fn open_start_url() {
    let start = START_URL.lock().ok().and_then(|mut slot| slot.take());
    if let Some(url) = start {
        if kaze_core::url::normalize_input(&url).is_some() {
            let _ = navigate_active(&url);
            return;
        }
    }
    emit_tabs();
}

// ── Snapshots & events ──────────────────────────────────────────────────

/// Pushes the full tab snapshot to the UI and updates the window title.
pub fn emit_tabs() {
    let snapshot = {
        let Ok(guard) = STATE.lock() else {
            return;
        };
        let Some(state) = guard.as_ref() else {
            return;
        };
        let tabs = state.tabs.iter().map(Tab::info).collect::<Vec<_>>();
        let title = state
            .tabs
            .iter()
            .find(|t| t.id == state.active)
            .map(|t| t.title.clone())
            .unwrap_or_default();
        (tabs, state.active, title)
    };
    update_window_title(&snapshot.2);
    bridge::push_event(ShellEvent::TabsChanged {
        tabs: snapshot.0,
        active: Some(snapshot.1),
    });
}

fn update_window_title(title: &str) {
    let hwnd = host::main_hwnd();
    if hwnd == 0 {
        return;
    }
    let full = if title.is_empty() || title == NEWTAB_TITLE {
        kaze_core::APP_NAME.to_string()
    } else {
        format!("{title} — {}", kaze_core::APP_NAME)
    };
    window::set_title(hwnd, &full);
}

// ── Commands from the UI / keyboard ─────────────────────────────────────

/// Executes a command received from the UI. Errors are reported back to the
/// caller (`cefQuery` failure callback) and never panic.
pub fn handle_command(cmd: UiCommand) -> Result<(), String> {
    match cmd {
        UiCommand::Sync => {
            emit_tabs();
            Ok(())
        }
        UiCommand::Navigate { url } => navigate_active(&url),
        UiCommand::NewTab { url } => {
            new_tab(url.as_deref());
            Ok(())
        }
        UiCommand::CloseTab { tab_id } => {
            close_tab(tab_id);
            Ok(())
        }
        UiCommand::ActivateTab { tab_id } => {
            activate_tab(tab_id);
            Ok(())
        }
        UiCommand::Back => history(|b| b.go_back()),
        UiCommand::Forward => history(|b| b.go_forward()),
        UiCommand::Reload => {
            reload_active();
            Ok(())
        }
        UiCommand::Stop => history(|b| b.stop_load()),
        UiCommand::WindowControl { action } => {
            window_control(action);
            Ok(())
        }
    }
}

fn active_browser() -> Option<Browser> {
    let guard = STATE.lock().ok()?;
    let state = guard.as_ref()?;
    state
        .tabs
        .iter()
        .find(|t| t.id == state.active)
        .and_then(|t| t.browser.clone())
}

fn history(action: impl FnOnce(&Browser)) -> Result<(), String> {
    if let Some(browser) = active_browser() {
        action(&browser);
    }
    Ok(())
}

/// Navigates the active tab to `input` (URL or search query).
pub fn navigate_active(input: &str) -> Result<(), String> {
    let Some(url) = kaze_core::url::normalize_input(input) else {
        return Err("empty address".to_string());
    };

    if url == kaze_core::url::NEWTAB_URL {
        // Turn the active tab back into a new-tab page.
        let old_browser = {
            let mut guard = STATE.lock().map_err(|_| "tabs state poisoned")?;
            let state = guard.as_mut().ok_or("tabs not initialized")?;
            let active = state.active;
            let tab = state
                .tabs
                .iter_mut()
                .find(|t| t.id == active)
                .ok_or("no active tab")?;
            let old = tab.browser.take();
            tab.browser_id = None;
            tab.title = NEWTAB_TITLE.to_string();
            tab.url = kaze_core::url::NEWTAB_URL.to_string();
            tab.loading = false;
            tab.can_go_back = false;
            tab.can_go_forward = false;
            old
        };
        if let Some(browser) = old_browser {
            host::destroy_browser(&browser);
        }
        host::focus_ui();
        emit_tabs();
        return Ok(());
    }

    let (existing, tab_id) = {
        let mut guard = STATE.lock().map_err(|_| "tabs state poisoned")?;
        let state = guard.as_mut().ok_or("tabs not initialized")?;
        let active = state.active;
        let tab = state
            .tabs
            .iter_mut()
            .find(|t| t.id == active)
            .ok_or("no active tab")?;
        tab.url = url.clone();
        tab.loading = true;
        if tab.browser.is_none() {
            // Title will be replaced by the document title once it loads.
            tab.title = url.clone();
        }
        (tab.browser.clone(), active)
    };

    match existing {
        Some(browser) => {
            if let Some(frame) = browser.main_frame() {
                frame.load_url(Some(&CefString::from(url.as_str())));
            }
            emit_tabs();
        }
        None => {
            emit_tabs();
            host::create_content_browser(tab_id, &url);
        }
    }
    Ok(())
}

/// Opens a new tab (and makes it active). The new tab starts on the new-tab
/// page; `url` navigates it right away when given.
pub fn new_tab(url: Option<&str>) {
    let old_browser = {
        let Ok(mut guard) = STATE.lock() else {
            return;
        };
        let Some(state) = guard.as_mut() else {
            return;
        };
        let active = state.active;
        let old = state
            .tabs
            .iter()
            .find(|t| t.id == active)
            .and_then(|t| t.browser.clone());
        let id = state.next_id;
        state.next_id += 1;
        state.tabs.push(Tab::new_tab(id));
        state.active = id;
        old
    };

    if let Some(browser) = old_browser {
        host::set_browser_visible(&browser, false);
    }
    host::focus_ui();
    emit_tabs();

    if let Some(url) = url {
        let _ = navigate_active(url);
    }
}

/// Switches to `tab_id`.
pub fn activate_tab(tab_id: TabId) {
    let (old_browser, new_browser) = {
        let Ok(mut guard) = STATE.lock() else {
            return;
        };
        let Some(state) = guard.as_mut() else {
            return;
        };
        if state.active == tab_id {
            return;
        }
        let Some(new_browser) = state
            .tabs
            .iter()
            .find(|t| t.id == tab_id)
            .map(|t| t.browser.clone())
        else {
            return;
        };
        let active = state.active;
        let old_browser = state
            .tabs
            .iter()
            .find(|t| t.id == active)
            .and_then(|t| t.browser.clone());
        state.active = tab_id;
        (old_browser, new_browser)
    };

    if let Some(browser) = old_browser {
        host::set_browser_visible(&browser, false);
    }
    match new_browser {
        Some(browser) => host::set_browser_visible(&browser, true),
        None => host::focus_ui(),
    }
    emit_tabs();
}

/// Closes `tab_id`. Closing the last tab leaves a fresh new-tab page open.
pub fn close_tab(tab_id: TabId) {
    let closed = {
        let Ok(mut guard) = STATE.lock() else {
            return;
        };
        let Some(state) = guard.as_mut() else {
            return;
        };
        let Some(pos) = state.tabs.iter().position(|t| t.id == tab_id) else {
            return;
        };
        let was_active = state.active == tab_id;
        let removed = state.tabs.remove(pos);

        if state.tabs.is_empty() {
            let id = state.next_id;
            state.next_id += 1;
            state.tabs.push(Tab::new_tab(id));
            state.active = id;
        } else if was_active {
            let index = pos.min(state.tabs.len() - 1);
            state.active = state.tabs[index].id;
        }

        let new_active_browser = if was_active {
            state
                .tabs
                .iter()
                .find(|t| t.id == state.active)
                .and_then(|t| t.browser.clone())
        } else {
            None
        };
        (removed.browser, was_active, new_active_browser)
    };

    if let Some(browser) = closed.0 {
        host::destroy_browser(&browser);
    }

    if closed.1 {
        match closed.2 {
            Some(browser) => host::set_browser_visible(&browser, true),
            None => host::focus_ui(),
        }
    }
    emit_tabs();
}

// ── Keyboard-driven helpers ─────────────────────────────────────────────

pub fn close_active() {
    let id = STATE.lock().ok().and_then(|guard| guard.as_ref().map(|s| s.active));
    if let Some(id) = id {
        close_tab(id);
    }
}

pub fn reload_active() {
    let _ = history(|b| b.reload());
}

pub fn back_active() {
    let _ = history(|b| b.go_back());
}

pub fn forward_active() {
    let _ = history(|b| b.go_forward());
}

/// Moves the active tab `delta` positions in the strip, wrapping around.
pub fn cycle_tab(delta: i32) {
    let target = {
        let Ok(guard) = STATE.lock() else {
            return;
        };
        let Some(state) = guard.as_ref() else {
            return;
        };
        let count = state.tabs.len() as i32;
        if count <= 1 {
            return;
        }
        let Some(pos) = state.tabs.iter().position(|t| t.id == state.active) else {
            return;
        };
        let index = ((pos as i32 + delta) % count + count) % count;
        state.tabs[index as usize].id
    };
    activate_tab(target);
}

/// `Ctrl+1` .. `Ctrl+9`: `index` is 0-based; values past the end select the
/// last tab (so `Ctrl+9` jumps to the last tab, like Chrome).
pub fn activate_index(index: i32) {
    let target = {
        let Ok(guard) = STATE.lock() else {
            return;
        };
        let Some(state) = guard.as_ref() else {
            return;
        };
        if state.tabs.is_empty() {
            return;
        }
        let index = (index.max(0) as usize).min(state.tabs.len() - 1);
        state.tabs[index].id
    };
    activate_tab(target);
}

/// Focuses the UI and asks it to put the cursor into the omnibox.
pub fn focus_omnibox() {
    host::focus_ui();
    host::ui_eval("window.__kazeFocusOmnibox && window.__kazeFocusOmnibox();");
}

fn window_control(action: WindowAction) {
    let hwnd = host::main_hwnd();
    if hwnd == 0 {
        return;
    }
    match action {
        WindowAction::Minimize => window::minimize(hwnd),
        WindowAction::MaximizeToggle => window::toggle_maximize(hwnd),
        WindowAction::Close => host::on_close_requested(),
        WindowAction::DragStart => window::drag_window(hwnd),
    }
}

// ── CEF callbacks (content browsers) ────────────────────────────────────

/// Called when a content browser has been created for `tab_id`.
pub fn attach_browser(tab_id: TabId, browser: Browser) {
    let outcome = {
        let Ok(mut guard) = STATE.lock() else {
            return;
        };
        let Some(state) = guard.as_mut() else {
            return;
        };
        let active = state.active;
        match state.tabs.iter_mut().find(|t| t.id == tab_id) {
            Some(tab) => {
                tab.browser_id = Some(browser.identifier());
                tab.browser = Some(browser.clone());
                Some(active == tab_id)
            }
            None => None,
        }
    };

    match outcome {
        Some(visible) => {
            host::set_browser_visible(&browser, visible);
            emit_tabs();
        }
        None => {
            // The tab was closed while its browser was still starting up.
            host::destroy_browser(&browser);
        }
    }
}

/// Called when a content browser is about to be destroyed.
pub fn detach_browser(tab_id: TabId, browser: &mut Browser) {
    let id = browser.identifier();
    let active_lost_browser = {
        let Ok(mut guard) = STATE.lock() else {
            return;
        };
        let Some(state) = guard.as_mut() else {
            return;
        };
        let active = state.active;
        match state.tabs.iter_mut().find(|t| t.id == tab_id) {
            Some(tab) if tab.browser_id == Some(id) => {
                tab.browser_id = None;
                tab.browser = None;
                active == tab_id
            }
            _ => false,
        }
    };

    if active_lost_browser {
        host::focus_ui();
        emit_tabs();
    }
}

pub fn on_title_change(browser: &Browser, title: &str) {
    let id = browser.identifier();
    let changed = {
        let Ok(mut guard) = STATE.lock() else {
            return;
        };
        let Some(state) = guard.as_mut() else {
            return;
        };
        match state.tabs.iter_mut().find(|t| t.browser_id == Some(id)) {
            Some(tab) if tab.title != title => {
                tab.title = title.to_string();
                true
            }
            _ => false,
        }
    };
    if changed {
        emit_tabs();
    }
}

pub fn on_address_change(browser: &Browser, url: &str) {
    let id = browser.identifier();
    let changed = {
        let Ok(mut guard) = STATE.lock() else {
            return;
        };
        let Some(state) = guard.as_mut() else {
            return;
        };
        match state.tabs.iter_mut().find(|t| t.browser_id == Some(id)) {
            Some(tab) if tab.url != url => {
                tab.url = url.to_string();
                true
            }
            _ => false,
        }
    };
    if changed {
        emit_tabs();
    }
}

pub fn on_loading_state_change(
    browser: &Browser,
    loading: bool,
    can_go_back: bool,
    can_go_forward: bool,
) {
    let id = browser.identifier();
    let changed = {
        let Ok(mut guard) = STATE.lock() else {
            return;
        };
        let Some(state) = guard.as_mut() else {
            return;
        };
        match state.tabs.iter_mut().find(|t| t.browser_id == Some(id)) {
            Some(tab)
                if tab.loading != loading
                    || tab.can_go_back != can_go_back
                    || tab.can_go_forward != can_go_forward =>
            {
                tab.loading = loading;
                tab.can_go_back = can_go_back;
                tab.can_go_forward = can_go_forward;
                true
            }
            _ => false,
        }
    };
    if changed {
        emit_tabs();
    }
}
