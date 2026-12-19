//! Tab model, tab commands and session persistence.
//!
//! Everything here runs on the CEF UI thread. The invariant that keeps this
//! simple: the `STATE` mutex is never held while calling into CEF, the window
//! backend or the bridge, because those may synchronously call back into this
//! module (e.g. DestroyWindow -> `on_before_close` -> `detach_browser`).
//!
//! A tab is one of:
//! * a **new-tab page** (`url == bam://newtab`, no browser);
//! * a **live tab** owning exactly one content browser;
//! * a **sleeping tab** (restored from the previous session, or unloaded after
//!   being idle): title/url are known, no browser exists, and the browser is
//!   created on first activation.

use std::sync::Mutex;
use std::time::Instant;

use cef::*;
use bam_core::session::{Session, SessionTab, WindowState};
use bam_core::settings::{Settings, UiState};
use bam_ipc::{MenuAction, SearchEngine, ShellEvent, TabId, TabInfo, UiCommand, WindowAction};

use super::{bridge, host, window};

pub const NEWTAB_TITLE: &str = "New tab";

/// Inactive tabs are unloaded after this many seconds (overridable through
/// `BAM_TAB_IDLE_SECS`, handy for manual testing).
const TAB_IDLE_SUSPEND_SECS: u64 = 300;

/// Upper bound on simultaneously live content browsers; beyond this the
/// least-recently-used inactive tabs are unloaded.
const MAX_LIVE_CONTENT_BROWSERS: usize = 8;

pub struct Tab {
    pub id: TabId,
    pub title: String,
    pub url: String,
    pub loading: bool,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    /// `None` while the tab shows the new-tab page, is sleeping, or its
    /// browser is still starting up.
    pub browser: Option<Browser>,
    pub browser_id: Option<i32>,
    /// Restored/unloaded: no browser yet, created when the tab is activated.
    pub suspended: bool,
    /// Requests blocked by the shield on this tab's current page.
    pub blocked: u32,
    /// When the tab was last active (drives idle unloading).
    pub last_active: Instant,
}

impl Tab {
    fn new_tab(id: TabId) -> Self {
        Self {
            id,
            title: NEWTAB_TITLE.to_string(),
            url: bam_core::url::NEWTAB_URL.to_string(),
            loading: false,
            can_go_back: false,
            can_go_forward: false,
            browser: None,
            browser_id: None,
            suspended: false,
            blocked: 0,
            last_active: Instant::now(),
        }
    }

    fn info(&self, shield_enabled: bool) -> TabInfo {
        TabInfo {
            id: self.id,
            title: self.title.clone(),
            url: self.url.clone(),
            loading: self.loading,
            suspended: self.suspended,
            blocked: self.blocked,
            shield_enabled,
        }
    }
}

pub struct TabsState {
    pub tabs: Vec<Tab>,
    pub active: TabId,
    pub next_id: TabId,
    pub settings: Settings,
    /// An in-UI panel (Widgets / Customize) is covering the viewport, so the
    /// active content browser is kept hidden even if the tab changes.
    pub overlay_visible: bool,
}

static STATE: Mutex<Option<TabsState>> = Mutex::new(None);
static START_URL: Mutex<Option<String>> = Mutex::new(None);
/// Last time a blocked-request counter update was pushed to the UI.
static LAST_BLOCK_PUSH: Mutex<Option<Instant>> = Mutex::new(None);

/// Location of the persisted session (`session.json` in the active profile).
pub fn session_file() -> std::path::PathBuf {
    bam_core::ProfilePaths::active().session_file()
}

fn session_path() -> std::path::PathBuf {
    session_file()
}

fn settings_file() -> std::path::PathBuf {
    bam_core::ProfilePaths::active().settings_file()
}

fn save_settings_to_disk(settings: &Settings) {
    if let Err(err) = settings.save(&settings_file()) {
        host::host_log(&format!("settings save failed: {err}"));
    }
}

/// Pushes the layout preferences + shield master switch to the UI.
pub fn emit_ui_state() {
    let snapshot = {
        let Ok(guard) = STATE.lock() else {
            return;
        };
        let Some(state) = guard.as_ref() else {
            return;
        };
        (
            state.settings.ui.clone(),
            state.settings.adblock_enabled,
            state.settings.search_engine,
            state.settings.downloads_ask,
        )
    };
    bridge::push_event(ShellEvent::UiChanged {
        ui: snapshot.0,
        adblock_enabled: snapshot.1,
        search_engine: snapshot.2,
        downloads_ask: snapshot.3,
    });
}

/// Whether downloads should show the Save dialog (true) or auto-save into the
/// user's Downloads folder (false).
pub fn downloads_ask() -> bool {
    STATE
        .lock()
        .ok()
        .and_then(|guard| guard.as_ref().map(|state| state.settings.downloads_ask))
        .unwrap_or(true)
}

/// Updates the "ask where to save downloads" preference.
pub fn set_downloads_ask(ask: bool) -> Result<(), String> {
    let settings = {
        let mut guard = STATE.lock().map_err(|_| "tabs state poisoned")?;
        let state = guard.as_mut().ok_or("tabs not initialized")?;
        state.settings.downloads_ask = ask;
        state.settings.clone()
    };
    save_settings_to_disk(&settings);
    emit_ui_state();
    Ok(())
}

/// URL and title of the active tab when it shows a regular web page.
pub fn active_web_page() -> Option<(String, String)> {
    let guard = STATE.lock().ok()?;
    let state = guard.as_ref()?;
    let tab = state.tabs.iter().find(|tab| tab.id == state.active)?;
    if tab.url.starts_with("http://") || tab.url.starts_with("https://") {
        let title = if tab.title.trim().is_empty() {
            tab.url.clone()
        } else {
            tab.title.clone()
        };
        Some((tab.url.clone(), title))
    } else {
        None
    }
}

/// Opens one of the internal library pages (Bookmarks / History / Downloads):
/// hides the active content browser and tells the UI to show the page.
pub fn open_page(name: &str) -> Result<(), String> {
    host::close_menu();
    host::close_findbar();
    let browser = {
        let mut guard = STATE.lock().map_err(|_| "tabs state poisoned")?;
        let state = guard.as_mut().ok_or("tabs not initialized")?;
        state.overlay_visible = true;
        let active = state.active;
        state
            .tabs
            .iter()
            .find(|tab| tab.id == active)
            .and_then(|tab| tab.browser.clone())
    };
    if let Some(browser) = browser {
        host::set_browser_visible(&browser, false);
    }
    host::focus_ui();
    match name {
        "bookmarks" => super::library::emit_bookmarks(),
        "history" => super::library::emit_history(),
        "downloads" => super::library::emit_downloads(),
        _ => {}
    }
    let clean: String = name.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    host::ui_eval(&format!(
        "window.__bamOpenPage && window.__bamOpenPage('{clean}');"
    ));
    Ok(())
}

/// Chooses the omnibox search engine, persists it and pushes the new state.
pub fn set_search_engine(engine: SearchEngine) -> Result<(), String> {
    let settings = {
        let mut guard = STATE.lock().map_err(|_| "tabs state poisoned")?;
        let state = guard.as_mut().ok_or("tabs not initialized")?;
        state.settings.search_engine = engine;
        state.settings.clone()
    };
    host::host_log(&format!("search engine: {}", engine.name()));
    save_settings_to_disk(&settings);
    emit_ui_state();
    Ok(())
}

/// Current layout preferences (thread-safe; used when computing browser
/// rectangles).
pub fn ui_state() -> UiState {
    STATE
        .lock()
        .ok()
        .and_then(|guard| guard.as_ref().map(|state| state.settings.ui.clone()))
        .unwrap_or_default()
}

/// IO-thread helpers for the request pipeline.
pub fn block_third_party_cookies() -> bool {
    STATE
        .lock()
        .ok()
        .and_then(|guard| guard.as_ref().map(|state| state.settings.block_third_party_cookies))
        .unwrap_or(true)
}

pub fn send_dnt() -> bool {
    STATE
        .lock()
        .ok()
        .and_then(|guard| guard.as_ref().map(|state| state.settings.send_dnt))
        .unwrap_or(true)
}

/// Applies new layout preferences (sanitised/clamped), persists them and
/// re-lays out the CEF browsers.
pub fn update_ui(ui: UiState) -> Result<(), String> {
    let (sanitized, settings) = {
        let mut guard = STATE.lock().map_err(|_| "tabs state poisoned")?;
        let state = guard.as_mut().ok_or("tabs not initialized")?;
        state.settings.ui = ui.sanitized();
        (state.settings.ui.clone(), state.settings.clone())
    };
    save_settings_to_disk(&settings);
    host::host_log(&format!(
        "ui updated: side={:?} sidebar={} toolbar={} tabs={} shield_widget={}",
        sanitized.sidebar_side,
        sanitized.sidebar_width,
        sanitized.toolbar_height,
        sanitized.tab_height,
        sanitized.sidebar_shield_widget
    ));
    host::apply_current_layout();
    emit_ui_state();
    Ok(())
}

/// Shield master switch: pauses/resumes blocking everywhere and reloads the
/// active page so the change is visible immediately.
pub fn set_shield_enabled(enabled: bool) -> Result<(), String> {
    let (reload, settings) = {
        let mut guard = STATE.lock().map_err(|_| "tabs state poisoned")?;
        let state = guard.as_mut().ok_or("tabs not initialized")?;
        state.settings.adblock_enabled = enabled;
        let active = state.active;
        let browser = state
            .tabs
            .iter()
            .find(|t| t.id == active)
            .and_then(|t| t.browser.clone());
        (browser, state.settings.clone())
    };
    host::host_log(&format!(
        "shield master {}",
        if enabled { "enabled" } else { "paused" }
    ));
    save_settings_to_disk(&settings);
    emit_tabs();
    emit_ui_state();
    if let Some(browser) = reload {
        browser.reload();
    }
    Ok(())
}

/// Hides the active content browser while an in-UI panel covers the viewport,
/// and brings it back when the panel closes.
pub fn set_overlay(visible: bool) -> Result<(), String> {
    if visible {
        host::close_findbar();
    }
    let browser = {
        let mut guard = STATE.lock().map_err(|_| "tabs state poisoned")?;
        let state = guard.as_mut().ok_or("tabs not initialized")?;
        state.overlay_visible = visible;
        let active = state.active;
        state
            .tabs
            .iter()
            .find(|t| t.id == active)
            .and_then(|t| t.browser.clone())
    };
    match (visible, browser) {
        (true, Some(browser)) => {
            host::set_browser_visible(&browser, false);
            host::focus_ui();
        }
        (true, None) => host::focus_ui(),
        (false, Some(browser)) => host::set_browser_visible(&browser, true),
        (false, None) => host::focus_ui(),
    }
    Ok(())
}

/// Creates the initial tab list: from `session` (sleeping tabs, loaded
/// lazily) when given, otherwise a single new-tab page. `start_url` (from
/// `--url=`) is opened as soon as the UI browser exists.
pub fn init(start_url: Option<String>, session: Option<Session>) {
    if let Ok(mut slot) = START_URL.lock() {
        *slot = start_url;
    }

    let mut tabs: Vec<Tab> = Vec::new();
    let mut active: TabId = 1;
    if let Some(session) = session {
        for (index, saved) in session.tabs.iter().enumerate() {
            let id = (index + 1) as TabId;
            let mut tab = Tab::new_tab(id);
            if saved.url != bam_core::url::NEWTAB_URL && !saved.url.is_empty() {
                tab.title = if saved.title.is_empty() {
                    saved.url.clone()
                } else {
                    saved.title.clone()
                };
                tab.url = saved.url.clone();
                tab.suspended = true;
            }
            tabs.push(tab);
        }
        if !tabs.is_empty() {
            active = tabs[session.clamped_active()].id;
        }
    }
    if tabs.is_empty() {
        tabs.push(Tab::new_tab(1));
        active = 1;
    }
    let next_id = tabs.iter().map(|t| t.id).max().unwrap_or(0) + 1;

    let state = TabsState {
        tabs,
        active,
        next_id,
        settings: Settings::load(&settings_file()),
        overlay_visible: false,
    };
    if let Ok(mut guard) = STATE.lock() {
        *guard = Some(state);
    }
}

/// Called as a posted UI-thread task right after the UI browser was created:
/// opens `--url=` if present, otherwise restores the previous session's active
/// tab (only that one is loaded; the rest stay asleep until clicked).
pub fn open_start_url() {
    let start = START_URL.lock().ok().and_then(|mut slot| slot.take());
    if let Some(url) = start {
        if bam_core::url::normalize_input(&url).is_some() {
            let _ = navigate_active(&url);
            return;
        }
    }
    emit_tabs();
    resume_active_if_suspended();
}

// ── Snapshots, events, persistence ──────────────────────────────────────

/// Pushes the full tab snapshot to the UI, updates the window title and
/// persists the session.
pub fn emit_tabs() {
    let snapshot = {
        let Ok(guard) = STATE.lock() else {
            return;
        };
        let Some(state) = guard.as_ref() else {
            return;
        };
        let tabs = state
            .tabs
            .iter()
            .map(|tab| tab.info(shield_enabled_for(&state.settings, &tab.url)))
            .collect::<Vec<_>>();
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
    save_session();
}

/// Builds the session snapshot (tabs + window placement when the window is
/// alive). Never holds `STATE` across window calls.
fn build_session() -> Option<Session> {
    let window_state = {
        let hwnd = host::main_hwnd();
        if hwnd == 0 {
            None
        } else {
            let (x, y, w, h, maximized) = window::window_state(hwnd);
            Some(WindowState {
                x,
                y,
                w,
                h,
                maximized,
            })
        }
    };
    let guard = STATE.lock().ok()?;
    let state = guard.as_ref()?;
    let active = state
        .tabs
        .iter()
        .position(|t| t.id == state.active)
        .unwrap_or(0);
    Some(Session {
        version: Session::VERSION,
        window: window_state,
        active,
        tabs: state
            .tabs
            .iter()
            .map(|t| SessionTab {
                title: t.title.clone(),
                url: t.url.clone(),
            })
            .collect(),
    })
}

/// Current session (open tabs + window placement) for a transfer export.
pub fn session_snapshot() -> Option<Session> {
    build_session()
}

/// Current settings (in-memory authoritative copy) for a transfer export.
pub fn settings_snapshot() -> Option<Settings> {
    STATE
        .lock()
        .ok()
        .and_then(|guard| guard.as_ref().map(|state| state.settings.clone()))
}

/// Writes the current tabs + window placement to `session.json`. Called after
/// every change (the file is tiny) and once more on shutdown.
pub fn save_session() {
    let Some(session) = build_session() else {
        return;
    };
    if session.window.is_none() {
        return;
    }
    if let Err(err) = session.save(&session_path()) {
        host::host_log(&format!("session save failed: {err}"));
    }
}

/// Replaces the settings with an imported copy (sanitised), persists it and
/// pushes the new state to the UI. If the shield status of the active page
/// changed, that page is reloaded so the counters/filters match at once.
pub fn apply_imported_settings(mut settings: Settings) -> Result<(), String> {
    settings.ui = settings.ui.sanitized();
    let (reload_browser, settings) = {
        let mut guard = STATE.lock().map_err(|_| "tabs state poisoned")?;
        let state = guard.as_mut().ok_or("tabs not initialized")?;
        let (url, browser) = state
            .tabs
            .iter()
            .find(|t| t.id == state.active)
            .map(|t| (t.url.clone(), t.browser.clone()))
            .unwrap_or_default();
        let was_enabled = shield_enabled_for(&state.settings, &url);
        let now_enabled = shield_enabled_for(&settings, &url);
        state.settings = settings.clone();
        (
            if was_enabled != now_enabled {
                browser
            } else {
                None
            },
            state.settings.clone(),
        )
    };
    save_settings_to_disk(&settings);
    emit_ui_state();
    emit_tabs();
    if let Some(browser) = reload_browser {
        browser.reload();
    }
    Ok(())
}

/// Adds the tabs from an imported session to the tab strip. With `replace`
/// the current tabs are closed first and the imported active tab is loaded
/// immediately; otherwise the imported tabs are appended as sleeping tabs.
/// Returns how many tabs were imported.
pub fn import_tabs(session: &Session, replace: bool) -> Result<usize, String> {
    let (old_browsers, added) = {
        let mut guard = STATE.lock().map_err(|_| "tabs state poisoned")?;
        let state = guard.as_mut().ok_or("tabs not initialized")?;
        let mut old_browsers = Vec::new();
        if replace {
            for tab in state.tabs.drain(..) {
                if let Some(browser) = tab.browser {
                    old_browsers.push(browser);
                }
            }
            state.active = 0;
        }
        let mut added = 0usize;
        for saved in &session.tabs {
            let url = saved.url.trim();
            if url.is_empty() {
                continue;
            }
            let id = state.next_id;
            state.next_id += 1;
            let mut tab = Tab::new_tab(id);
            if url != bam_core::url::NEWTAB_URL {
                tab.title = if saved.title.is_empty() {
                    url.to_string()
                } else {
                    saved.title.clone()
                };
                tab.url = url.to_string();
                tab.suspended = true;
                tab.last_active = Instant::now();
            }
            state.tabs.push(tab);
            added += 1;
        }
        if replace {
            if state.tabs.is_empty() {
                let id = state.next_id;
                state.next_id += 1;
                state.tabs.push(Tab::new_tab(id));
                state.active = id;
            } else {
                let index = session.clamped_active().min(state.tabs.len() - 1);
                state.active = state.tabs[index].id;
            }
            state.overlay_visible = false;
        }
        (old_browsers, added)
    };
    for browser in old_browsers {
        host::destroy_browser(&browser);
    }
    host::close_menu();
    host::focus_ui();
    emit_tabs();
    if replace {
        resume_active_if_suspended();
    }
    Ok(added)
}

fn update_window_title(title: &str) {
    let hwnd = host::main_hwnd();
    if hwnd == 0 {
        return;
    }
    let full = if title.is_empty() || title == NEWTAB_TITLE {
        bam_core::APP_NAME.to_string()
    } else {
        format!("{title} — {}", bam_core::APP_NAME)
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
            emit_ui_state();
            super::transfer::emit_last_status();
            super::library::emit_bookmarks();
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
        UiCommand::ToggleShield => toggle_shield(),
        UiCommand::SetShieldEnabled { enabled } => set_shield_enabled(enabled),
        UiCommand::UpdateUi { ui } => update_ui(ui),
        UiCommand::SetSearchEngine { engine } => set_search_engine(engine),
        UiCommand::SetOverlay { visible } => set_overlay(visible),
        UiCommand::WindowControl { action } => {
            window_control(action);
            Ok(())
        }
        UiCommand::ToggleMenu { anchor } => {
            host::toggle_menu(anchor);
            Ok(())
        }
        UiCommand::CloseMenu => {
            host::close_menu();
            Ok(())
        }
        UiCommand::ResizeMenu { height } => {
            host::resize_menu(height);
            Ok(())
        }
        UiCommand::MenuAction { action } => menu_action(action),
        UiCommand::PickExportKey => {
            super::transfer::pick_export_key();
            Ok(())
        }
        UiCommand::PickImportKey => {
            super::transfer::pick_import_key();
            Ok(())
        }
        UiCommand::ApplyKey {
            apply_settings,
            open_tabs,
            replace_tabs,
        } => {
            super::transfer::apply_key(apply_settings, open_tabs, replace_tabs);
            Ok(())
        }
        UiCommand::CancelTransfer => {
            super::transfer::cancel_transfer();
            Ok(())
        }
        UiCommand::PickExportSnapshot { password } => {
            super::transfer::pick_export_snapshot(password);
            Ok(())
        }
        UiCommand::PickImportSnapshot => {
            super::transfer::pick_import_snapshot();
            Ok(())
        }
        UiCommand::DecryptSnapshot { password } => {
            super::transfer::decrypt_snapshot(password);
            Ok(())
        }
        UiCommand::ConfirmImportSnapshot => {
            super::transfer::confirm_import_snapshot();
            Ok(())
        }
        UiCommand::ClearTransferStatus => {
            super::transfer::clear_status();
            Ok(())
        }
        UiCommand::ToggleBookmark => {
            super::library::toggle_bookmark_active();
            Ok(())
        }
        UiCommand::RemoveBookmark { id } => {
            super::library::remove_bookmark(id);
            Ok(())
        }
        UiCommand::RenameBookmark { id, title } => {
            super::library::rename_bookmark(id, &title);
            Ok(())
        }
        UiCommand::RequestHistory => {
            super::library::emit_history();
            Ok(())
        }
        UiCommand::RemoveHistoryEntry { url, visited_at } => {
            super::library::remove_history_entry_cmd(&url, visited_at);
            Ok(())
        }
        UiCommand::ClearHistory => {
            super::library::clear_history_cmd();
            Ok(())
        }
        UiCommand::SetDownloadsAsk { ask } => set_downloads_ask(ask),
        UiCommand::PauseDownload { id } => {
            super::library::pause_download(id);
            Ok(())
        }
        UiCommand::ResumeDownload { id } => {
            super::library::resume_download(id);
            Ok(())
        }
        UiCommand::CancelDownload { id } => {
            super::library::cancel_download(id);
            Ok(())
        }
        UiCommand::RetryDownload { id } => {
            super::library::retry_download(id);
            Ok(())
        }
        UiCommand::OpenDownload { id } => {
            super::library::open_download(id);
            Ok(())
        }
        UiCommand::ShowDownloadInFolder { id } => {
            super::library::show_download_in_folder(id);
            Ok(())
        }
        UiCommand::RemoveDownload { id } => {
            super::library::remove_download(id);
            Ok(())
        }
        UiCommand::ClearFinishedDownloads => {
            super::library::clear_finished_downloads();
            Ok(())
        }
        UiCommand::Find {
            text,
            forward,
            match_case,
            find_next,
        } => {
            host::find_in_active(&text, forward, match_case, find_next);
            Ok(())
        }
        UiCommand::CloseFind => {
            host::close_findbar();
            Ok(())
        }
    }
}

/// Runs an item chosen in the "⋮" menu popup. The popup is closed first.
fn menu_action(action: MenuAction) -> Result<(), String> {
    host::close_menu();
    match action {
        MenuAction::NewTab => {
            new_tab(None);
            Ok(())
        }
        MenuAction::Bookmarks => open_page("bookmarks"),
        MenuAction::History => open_page("history"),
        MenuAction::Downloads => open_page("downloads"),
        MenuAction::Settings => open_settings("general"),
        MenuAction::Widgets => open_settings("widgets"),
        MenuAction::About => open_settings("about"),
        MenuAction::Exit => {
            window_control(WindowAction::Close);
            Ok(())
        }
    }
}

/// Opens the Settings dialog (a modal overlay drawn by the UI browser, not a
/// second browser) on the given section. Hides the active content browser
/// while the dialog is up; the UI closes it with `SetOverlay { visible:false }`.
pub fn open_settings(section: &str) -> Result<(), String> {
    host::close_menu();
    host::close_findbar();
    let browser = {
        let mut guard = STATE.lock().map_err(|_| "tabs state poisoned")?;
        let state = guard.as_mut().ok_or("tabs not initialized")?;
        state.overlay_visible = true;
        let active = state.active;
        state
            .tabs
            .iter()
            .find(|t| t.id == active)
            .and_then(|t| t.browser.clone())
    };
    if let Some(browser) = browser {
        host::set_browser_visible(&browser, false);
    }
    host::focus_ui();
    let section: String = section.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    host::ui_eval(&format!(
        "window.__bamOpenSettings && window.__bamOpenSettings('{section}');"
    ));
    Ok(())
}

// ── Shield (ad/tracker blocking) state ─────────────────────────────────

/// Whether the shield should be active on a page with `url`. Non-web pages
/// (the new-tab page) follow only the master switch.
fn shield_enabled_for(settings: &Settings, url: &str) -> bool {
    match bam_core::url::site_key_of(url) {
        Some(site) => settings.shield_enabled_for_site(&site),
        None => settings.adblock_enabled,
    }
}

/// Thread-safe (IO thread) check used before blocking a request or injecting
/// cosmetic CSS.
pub fn shield_active_for_url(page_url: &str) -> bool {
    let Ok(guard) = STATE.lock() else {
        return true;
    };
    let Some(state) = guard.as_ref() else {
        return true;
    };
    shield_enabled_for(&state.settings, page_url)
}

/// Pauses/resumes the shield for the active tab's site, persists the change
/// and reloads the page so it applies to all requests.
pub fn toggle_shield() -> Result<(), String> {
    let (reload, settings) = {
        let mut guard = STATE.lock().map_err(|_| "tabs state poisoned")?;
        let state = guard.as_mut().ok_or("tabs not initialized")?;
        let active = state.active;
        let (url, browser) = {
            let tab = state.tabs.iter().find(|t| t.id == active).ok_or("no active tab")?;
            (tab.url.clone(), tab.browser.clone())
        };
        let Some(site) = bam_core::url::site_key_of(&url) else {
            // New-tab page or other non-web page: nothing to toggle.
            return Ok(());
        };
        let enabled = state.settings.toggle_site(&site);
        host::host_log(&format!(
            "shield {} for {site}",
            if enabled { "enabled" } else { "paused" }
        ));
        (browser, state.settings.clone())
    };
    if let Err(err) = settings.save(&settings_file()) {
        host::host_log(&format!("settings save failed: {err}"));
    }
    emit_tabs();
    if let Some(browser) = reload {
        browser.reload();
    }
    Ok(())
}

/// Called from CEF's IO thread for every request cancelled by the shield.
pub fn on_request_blocked(browser_id: i32) {
    let counted = {
        let Ok(mut guard) = STATE.lock() else {
            return;
        };
        let Some(state) = guard.as_mut() else {
            return;
        };
        match state.tabs.iter_mut().find(|t| t.browser_id == Some(browser_id)) {
            Some(tab) => {
                tab.blocked = tab.blocked.saturating_add(1);
                true
            }
            None => false,
        }
    };
    if !counted {
        return;
    }
    // Pages with many trackers cancel dozens of requests in a burst; push
    // the counter at most every 250 ms (the final value is pushed when the
    // loading state changes).
    let should_push = {
        let Ok(mut last) = LAST_BLOCK_PUSH.lock() else {
            return;
        };
        let now = Instant::now();
        match *last {
            Some(previous) if now.duration_since(previous) < std::time::Duration::from_millis(250) => false,
            _ => {
                *last = Some(now);
                true
            }
        }
    };
    if should_push {
        let mut task = EmitTabsTask::new();
        post_task(ThreadId::UI, Some(&mut task));
    }
}

// Pushes a throttled blocked-counter update on the UI thread.
wrap_task! {
    struct EmitTabsTask;

    impl Task {
        fn execute(&self) {
            emit_tabs();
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

/// Browser of the active tab (used by the find bar).
pub fn active_content_browser() -> Option<Browser> {
    active_browser()
}

/// Gives keyboard focus back to the active page (after the find bar closes).
pub fn focus_active_content() {
    if let Some(browser) = active_browser() {
        if let Some(host) = browser.host() {
            host.set_focus(1);
        }
    }
}

fn history(action: impl FnOnce(&Browser)) -> Result<(), String> {
    if let Some(browser) = active_browser() {
        action(&browser);
    }
    Ok(())
}

/// Starts loading the active tab if it is sleeping. Returns `true` when a
/// content browser was requested.
fn resume_active_if_suspended() -> bool {
    let pending = {
        let Ok(mut guard) = STATE.lock() else {
            return false;
        };
        let Some(state) = guard.as_mut() else {
            return false;
        };
        let active = state.active;
        match state.tabs.iter_mut().find(|t| t.id == active) {
            Some(tab) if tab.suspended && tab.browser.is_none() => {
                tab.suspended = false;
                tab.loading = true;
                tab.blocked = 0;
                tab.last_active = Instant::now();
                Some((tab.id, tab.url.clone()))
            }
            _ => None,
        }
    };
    let Some((tab_id, url)) = pending else {
        return false;
    };
    emit_tabs();
    host::create_content_browser(tab_id, &url);
    true
}

/// Navigates the active tab to `input` (URL or search query).
pub fn navigate_active(input: &str) -> Result<(), String> {
    host::close_menu();
    host::close_findbar();
    let engine = STATE
        .lock()
        .ok()
        .and_then(|guard| guard.as_ref().map(|state| state.settings.search_engine))
        .unwrap_or_default();
    let Some(url) = bam_core::url::normalize_input_with(input, engine) else {
        return Err("empty address".to_string());
    };

    if url == bam_core::url::NEWTAB_URL {
        // Turn the active tab back into a new-tab page.
        let old_browser = {
            let mut guard = STATE.lock().map_err(|_| "tabs state poisoned")?;
            let state = guard.as_mut().ok_or("tabs not initialized")?;
            state.overlay_visible = false;
            let active = state.active;
            let tab = state
                .tabs
                .iter_mut()
                .find(|t| t.id == active)
                .ok_or("no active tab")?;
            let old = tab.browser.take();
            tab.browser_id = None;
            tab.suspended = false;
            tab.title = NEWTAB_TITLE.to_string();
            tab.url = bam_core::url::NEWTAB_URL.to_string();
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
        state.overlay_visible = false;
        let active = state.active;
        let tab = state
            .tabs
            .iter_mut()
            .find(|t| t.id == active)
            .ok_or("no active tab")?;
        tab.url = url.clone();
        tab.loading = true;
        tab.suspended = false;
        // The shield counter belongs to the current document.
        tab.blocked = 0;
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
    host::close_menu();
    host::close_findbar();
    let old_browser = {
        let Ok(mut guard) = STATE.lock() else {
            return;
        };
        let Some(state) = guard.as_mut() else {
            return;
        };
        state.overlay_visible = false;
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

/// Switches to `tab_id`. A sleeping tab gets its browser created here.
pub fn activate_tab(tab_id: TabId) {
    host::close_menu();
    host::close_findbar();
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
        state.overlay_visible = false;
        let active = state.active;
        let old_browser = state
            .tabs
            .iter()
            .find(|t| t.id == active)
            .and_then(|t| t.browser.clone());
        let now = Instant::now();
        let Some(target) = state.tabs.iter_mut().find(|t| t.id == tab_id) else {
            return;
        };
        target.last_active = now;
        let new_browser = target.browser.clone();
        state.active = tab_id;
        (old_browser, new_browser)
    };

    if let Some(browser) = old_browser {
        host::set_browser_visible(&browser, false);
    }
    match new_browser {
        Some(browser) => host::set_browser_visible(&browser, true),
        None => {
            host::focus_ui();
            if resume_active_if_suspended() {
                return;
            }
        }
    }
    emit_tabs();
}

/// Closes `tab_id`. Closing the last tab leaves a fresh new-tab page open.
pub fn close_tab(tab_id: TabId) {
    host::close_findbar();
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
        state.overlay_visible = false;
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
            state.tabs[index].last_active = Instant::now();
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
            None => {
                host::focus_ui();
                if resume_active_if_suspended() {
                    return;
                }
            }
        }
    }
    emit_tabs();
}

// ── Sleeping tabs (memory optimization) ─────────────────────────────────

fn idle_suspend_secs() -> u64 {
    std::env::var("BAM_TAB_IDLE_SECS")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .filter(|secs| *secs > 0)
        .unwrap_or(TAB_IDLE_SUSPEND_SECS)
}

/// Unloads content browsers of inactive tabs that have been idle for too
/// long or when too many live browsers exist (least recently used first).
/// The tab stays in the strip with its title and URL; activating it reloads
/// the page.
pub fn suspend_idle_tabs() {
    let idle_limit = std::time::Duration::from_secs(idle_suspend_secs());
    let now = Instant::now();

    let (to_destroy, changed) = {
        let Ok(mut guard) = STATE.lock() else {
            return;
        };
        let Some(state) = guard.as_mut() else {
            return;
        };
        let active = state.active;
        let mut live = state
            .tabs
            .iter()
            .filter(|t| t.browser.is_some())
            .count();

        let mut candidates: Vec<usize> = state
            .tabs
            .iter()
            .enumerate()
            .filter(|(_, t)| t.id != active && t.browser.is_some())
            .map(|(index, _)| index)
            .collect();
        candidates.sort_by_key(|&index| state.tabs[index].last_active);

        let mut chosen: Vec<usize> = Vec::new();
        for &index in &candidates {
            let idle = now.duration_since(state.tabs[index].last_active) >= idle_limit;
            let over_limit = live > MAX_LIVE_CONTENT_BROWSERS;
            if idle || over_limit {
                chosen.push(index);
                live -= 1;
            }
        }

        let mut browsers = Vec::new();
        for &index in &chosen {
            let tab = &mut state.tabs[index];
            if let Some(browser) = tab.browser.take() {
                tab.browser_id = None;
                tab.suspended = true;
                tab.loading = false;
                tab.can_go_back = false;
                tab.can_go_forward = false;
                browsers.push(browser);
            }
        }
        (browsers, !chosen.is_empty())
    };

    for browser in to_destroy {
        host::destroy_browser(&browser);
    }
    if changed {
        host::host_log("idle tabs suspended");
        emit_tabs();
    }
}

// ── Keyboard-driven helpers ─────────────────────────────────────────────

pub fn close_active() {
    host::close_menu();
    let id = STATE
        .lock()
        .ok()
        .and_then(|guard| guard.as_ref().map(|s| s.active));
    if let Some(id) = id {
        close_tab(id);
    }
}

pub fn reload_active() {
    host::close_menu();
    let _ = history(|b| b.reload());
}

pub fn back_active() {
    host::close_menu();
    let _ = history(|b| b.go_back());
}

pub fn forward_active() {
    host::close_menu();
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
    host::close_menu();
    host::focus_ui();
    host::ui_eval("window.__bamFocusOmnibox && window.__bamFocusOmnibox();");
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
        let overlay = state.overlay_visible;
        match state.tabs.iter_mut().find(|t| t.id == tab_id) {
            Some(tab) => {
                tab.browser_id = Some(browser.identifier());
                tab.browser = Some(browser.clone());
                tab.suspended = false;
                tab.blocked = 0;
                tab.last_active = Instant::now();
                Some(active == tab_id && !overlay)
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
    let visited = {
        let Ok(mut guard) = STATE.lock() else {
            return;
        };
        let Some(state) = guard.as_mut() else {
            return;
        };
        match state.tabs.iter_mut().find(|t| t.browser_id == Some(id)) {
            Some(tab) if tab.title != title => {
                tab.title = title.to_string();
                Some(tab.url.clone())
            }
            _ => None,
        }
    };
    if let Some(url) = visited {
        emit_tabs();
        // History records the final page title of every web page visit.
        super::library::record_visit(&url, title);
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
                if loading && !tab.loading {
                    // A new main-frame document started loading: the shield
                    // counter belongs to the page, so it starts from zero.
                    tab.blocked = 0;
                }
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
