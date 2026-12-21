//! Tab model, browser windows, split view, tab commands and session
//! persistence.
//!
//! Everything here runs on the CEF UI thread. The invariant that keeps this
//! simple: the `REGISTRY` mutex is never held while calling into CEF, the
//! window backend or the bridge, because those may synchronously call back
//! into this module (e.g. DestroyWindow -> `on_before_close` ->
//! `detach_browser`).
//!
//! The registry holds the global settings plus every open browser window
//! (`TabsState`) with its own tabs, active tab, overlay flag and split view.
//! Tabs are one of:
//! * a **new-tab page** (`url == bam://newtab`, no browser);
//! * a **live tab** owning exactly one content browser;
//! * a **sleeping tab** (restored from the previous session, or unloaded after
//!   being idle): title/url are known, no browser exists, and the browser is
//!   created on first activation.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::Instant;

use cef::*;
use bam_core::session::{Session, SessionTab, SessionWindow, WindowState};
use bam_core::settings::{NetworkSettings, Settings, UiState};
use bam_ipc::{
    CustomListInfo, MenuAction, SearchEngine, ShellEvent, ShieldConfig, ShieldListInfo, SplitInfo,
    SplitSide, TabId, TabInfo, UiCommand, WindowAction,
};

use super::{adblock, bridge, extensions, host, window};

pub const NEWTAB_TITLE: &str = "New tab";
pub const DONATE_TITLE: &str = "Support Bam";

/// Inactive tabs are unloaded after this many seconds (overridable through
/// `BAM_TAB_IDLE_SECS`, handy for manual testing). Tabs that are playing
/// audio/video are never unloaded while they remain audible.
const TAB_IDLE_SUSPEND_SECS: u64 = 120;

/// Upper bound on simultaneously live content browsers; beyond this the
/// least-recently-used inactive tabs are unloaded.
const MAX_LIVE_CONTENT_BROWSERS: usize = 8;

/// Stable identifier of a browser window inside this process.
pub type WindowId = u64;

/// What `host` needs to create the native window for a booted registry window.
pub struct WindowBoot {
    pub id: WindowId,
    pub placement: Option<(i32, i32, i32, i32)>,
    pub maximized: bool,
}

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
    /// Requests blocked by the shield on this tab's current page. Atomic so
    /// CEF's IO thread can increment it without taking the registry mutex.
    pub blocked: Arc<AtomicU32>,
    /// Whether this tab is currently playing audio/video (set from CEF's
    /// audio handler on the audio thread). Audible tabs are never unloaded.
    pub audible: Arc<AtomicBool>,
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
            blocked: Arc::new(AtomicU32::new(0)),
            audible: Arc::new(AtomicBool::new(false)),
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
            blocked: self.blocked.load(Ordering::Relaxed),
            shield_enabled,
        }
    }
}

/// State of one browser window.
pub struct TabsState {
    pub id: WindowId,
    /// Native top-level window handle (0 until the native window exists).
    pub hwnd: isize,
    pub tabs: Vec<Tab>,
    pub active: TabId,
    /// An in-UI panel (Settings / library pages) is covering the viewport, so
    /// content browsers stay hidden even if tabs change.
    pub overlay_visible: bool,
    /// Zen-style split view: the active tab fills the left pane, `split.second`
    /// the right pane. `split.ratio` is the left pane width percentage.
    pub split: Option<SplitInfo>,
}

impl TabsState {
    fn tab(&self, id: TabId) -> Option<&Tab> {
        self.tabs.iter().find(|t| t.id == id)
    }

    fn tab_mut(&mut self, id: TabId) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|t| t.id == id)
    }

    fn is_visible(&self, tab_id: TabId) -> bool {
        self.active == tab_id || self.split.map(|s| s.second) == Some(tab_id)
    }

    /// Content browsers currently on screen in this window: the right pane
    /// first, the active (left) tab last so it receives focus when shown.
    fn visible_browsers(&self) -> Vec<(TabId, Browser)> {
        let mut out = Vec::new();
        if let Some(s) = self.split {
            if let Some(tab) = self.tab(s.second) {
                if let Some(browser) = &tab.browser {
                    out.push((tab.id, browser.clone()));
                }
            }
        }
        if let Some(tab) = self.tab(self.active) {
            if let Some(browser) = &tab.browser {
                out.push((tab.id, browser.clone()));
            }
        }
        out
    }

    fn active_browser(&self) -> Option<Browser> {
        self.tab(self.active).and_then(|t| t.browser.clone())
    }
}

struct Registry {
    settings: Settings,
    windows: Vec<TabsState>,
    next_window_id: WindowId,
    next_tab_id: TabId,
}

impl Registry {
    fn window(&self, id: WindowId) -> Option<&TabsState> {
        self.windows.iter().find(|w| w.id == id)
    }

    fn window_mut(&mut self, id: WindowId) -> Option<&mut TabsState> {
        self.windows.iter_mut().find(|w| w.id == id)
    }

    fn fresh_tab_id(&mut self) -> TabId {
        let id = self.next_tab_id.max(1);
        self.next_tab_id = id + 1;
        id
    }

    fn find_browser(&self, browser_id: i32) -> Option<(WindowId, usize)> {
        for state in &self.windows {
            if let Some(index) = state
                .tabs
                .iter()
                .position(|t| t.browser_id == Some(browser_id))
            {
                return Some((state.id, index));
            }
        }
        None
    }
}

static REGISTRY: Mutex<Option<Registry>> = Mutex::new(None);
/// `(window, url)` requested with `--url=`, consumed by that window's UI.
static START_URL: Mutex<Option<(WindowId, String)>> = Mutex::new(None);
/// Last window that handled a command / key press (used where no window
/// context is available, e.g. transfer dialogs).
static LAST_WINDOW: AtomicU64 = AtomicU64::new(0);
/// Monotonic timestamp (ms since startup) of the last blocked-counter push.
static LAST_BLOCK_PUSH_MS: AtomicU64 = AtomicU64::new(0);
static PROCESS_START: OnceLock<Instant> = OnceLock::new();

/// Immutable snapshot of the Shield/privacy switches for the CEF IO thread.
/// Reads never touch the main registry mutex; writers swap the whole `Arc`
/// whenever settings change.
struct ShieldSnapshot {
    adblock_enabled: bool,
    disabled_sites: HashSet<String>,
    block_third_party_cookies: bool,
    send_dnt: bool,
}

static SHIELD_SNAPSHOT: RwLock<Option<Arc<ShieldSnapshot>>> = RwLock::new(None);

fn publish_shield_snapshot(settings: &Settings) {
    let snapshot = ShieldSnapshot {
        adblock_enabled: settings.adblock_enabled,
        disabled_sites: settings.disabled_sites.iter().cloned().collect(),
        block_third_party_cookies: settings.block_third_party_cookies,
        send_dnt: settings.send_dnt,
    };
    if let Ok(mut guard) = SHIELD_SNAPSHOT.write() {
        *guard = Some(Arc::new(snapshot));
    }
}

fn shield_snapshot() -> Option<Arc<ShieldSnapshot>> {
    SHIELD_SNAPSHOT.read().ok().and_then(|guard| guard.clone())
}

/// `browser_id -> (window, blocked counter)` map for lock-free IO-thread
/// accounting. Only rebuilt when content browsers attach/detach.
static BLOCKED_COUNTERS: RwLock<Option<HashMap<i32, (WindowId, Arc<AtomicU32>)>>> =
    RwLock::new(None);

fn register_blocked_counter(browser_id: i32, window: WindowId, counter: Arc<AtomicU32>) {
    if let Ok(mut guard) = BLOCKED_COUNTERS.write() {
        guard
            .get_or_insert_with(HashMap::new)
            .insert(browser_id, (window, counter));
    }
}

fn unregister_blocked_counter(browser_id: i32) {
    if let Ok(mut guard) = BLOCKED_COUNTERS.write() {
        if let Some(map) = guard.as_mut() {
            map.remove(&browser_id);
        }
    }
}

/// `browser_id -> audible flag` map for CEF's audio handler thread. Mirrors
/// `BLOCKED_COUNTERS`: rebuilt only when content browsers attach/detach, so
/// the audio thread can read it without touching the tab registry mutex.
static AUDIBLE_TABS: RwLock<Option<HashMap<i32, Arc<AtomicBool>>>> = RwLock::new(None);

fn register_audible(browser_id: i32, flag: Arc<AtomicBool>) {
    if let Ok(mut guard) = AUDIBLE_TABS.write() {
        guard
            .get_or_insert_with(HashMap::new)
            .insert(browser_id, flag);
    }
}

fn unregister_audible(browser_id: i32) {
    if let Ok(mut guard) = AUDIBLE_TABS.write() {
        if let Some(map) = guard.as_mut() {
            map.remove(&browser_id);
        }
    }
}

/// Marks browser `browser_id` as currently playing (or no longer playing)
/// audio. Called from CEF's audio handler; lock-free w.r.t. the registry.
pub fn set_audible(browser_id: i32, audible: bool) {
    if let Ok(guard) = AUDIBLE_TABS.read() {
        if let Some(flag) = guard.as_ref().and_then(|map| map.get(&browser_id)) {
            flag.store(audible, Ordering::Relaxed);
        }
    }
}

// ── Files & small helpers ───────────────────────────────────────────────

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
    // Publish the IO-thread snapshot first so every settings change (including
    // imports) applies to requests immediately, even if the disk write fails.
    publish_shield_snapshot(settings);
    if let Err(err) = settings.save(&settings_file()) {
        host::host_log(&format!("settings save failed: {err}"));
    }
}

/// Marks `window` as the most recently used window.
pub fn touch_window(window: WindowId) {
    if window != 0 {
        LAST_WINDOW.store(window, Ordering::SeqCst);
    }
}

/// Most recently used window, falling back to the first open window.
pub fn active_window() -> WindowId {
    let reg_guard = REGISTRY.lock().ok();
    let Some(reg) = reg_guard.as_ref().and_then(|guard| guard.as_ref()) else {
        return 0;
    };
    let last = LAST_WINDOW.load(Ordering::SeqCst);
    if reg.window(last).is_some() {
        return last;
    }
    reg.windows.first().map(|w| w.id).unwrap_or(0)
}

pub fn window_ids() -> Vec<WindowId> {
    REGISTRY
        .lock()
        .ok()
        .and_then(|guard| guard.as_ref().map(|reg| reg.windows.iter().map(|w| w.id).collect()))
        .unwrap_or_default()
}

pub fn window_hwnd(window: WindowId) -> isize {
    REGISTRY
        .lock()
        .ok()
        .and_then(|guard| guard.as_ref().and_then(|reg| reg.window(window).map(|w| w.hwnd)))
        .unwrap_or(0)
}

pub fn window_for_hwnd(hwnd: isize) -> Option<WindowId> {
    if hwnd == 0 {
        return None;
    }
    REGISTRY.lock().ok().and_then(|guard| {
        guard
            .as_ref()
            .and_then(|reg| reg.windows.iter().find(|w| w.hwnd == hwnd).map(|w| w.id))
    })
}

pub fn window_of_tab(tab_id: TabId) -> Option<WindowId> {
    REGISTRY.lock().ok().and_then(|guard| {
        guard.as_ref().and_then(|reg| {
            reg.windows
                .iter()
                .find(|w| w.tabs.iter().any(|t| t.id == tab_id))
                .map(|w| w.id)
        })
    })
}

pub fn all_hwnds() -> Vec<isize> {
    REGISTRY
        .lock()
        .ok()
        .and_then(|guard| {
            guard
                .as_ref()
                .map(|reg| reg.windows.iter().map(|w| w.hwnd).filter(|h| *h != 0).collect())
        })
        .unwrap_or_default()
}

/// Active tab id and split view of `window` (used by the layout engine).
pub fn window_chrome(window: WindowId) -> Option<(TabId, Option<SplitInfo>)> {
    let guard = REGISTRY.lock().ok()?;
    let reg = guard.as_ref()?;
    let state = reg.window(window)?;
    Some((state.active, state.split))
}

/// Split view of `window`, if one is active.
pub fn split_info(window: WindowId) -> Option<SplitInfo> {
    window_chrome(window).and_then(|(_, split)| split)
}

/// `(tab id, window id)` of every tab of every window (used by the layout
/// engine to route content browsers to their window without nested locks).
pub fn content_owners() -> Vec<(TabId, WindowId)> {
    REGISTRY
        .lock()
        .ok()
        .and_then(|guard| {
            guard.as_ref().map(|reg| {
                reg.windows
                    .iter()
                    .flat_map(|w| w.tabs.iter().map(move |t| (t.id, w.id)))
                    .collect()
            })
        })
        .unwrap_or_default()
}

// ── Settings (global across windows) ────────────────────────────────────

/// Pushes the layout preferences, shield master switch, search engine and
/// download preference to the UI of every window.
pub fn emit_ui_state() {
    let snapshot = {
        let Ok(guard) = REGISTRY.lock() else {
            return;
        };
        let Some(reg) = guard.as_ref() else {
            return;
        };
        (
            reg.settings.ui.clone(),
            reg.settings.adblock_enabled,
            reg.settings.search_engine,
            reg.settings.downloads_ask,
            reg.settings.block_third_party_cookies,
            reg.settings.send_dnt,
            reg.settings.language.clone(),
        )
    };
    bridge::broadcast(ShellEvent::UiChanged {
        ui: snapshot.0,
        adblock_enabled: snapshot.1,
        search_engine: snapshot.2,
        downloads_ask: snapshot.3,
        third_party_cookies: snapshot.4,
        send_dnt: snapshot.5,
        language: snapshot.6,
        ephemeral: host::is_ephemeral(),
    });
}

/// Broadcasts the current network / DoH settings and live router status.
pub fn emit_network_state() {
    let network = REGISTRY
        .lock()
        .ok()
        .and_then(|guard| guard.as_ref().map(|reg| reg.settings.network.clone()))
        .unwrap_or_default()
        .sanitized();
    let status = super::net_router::status(&network);
    bridge::broadcast(ShellEvent::NetworkChanged { network, status });
}

/// Saves new network / DoH preferences and applies them to the local router
/// immediately (clearing its DNS cache).
pub fn set_network(network: NetworkSettings) -> Result<(), String> {
    let sanitized = network.sanitized();
    let settings = {
        let mut guard = REGISTRY.lock().map_err(|_| "tabs state poisoned")?;
        let reg = guard.as_mut().ok_or("tabs not initialized")?;
        reg.settings.network = sanitized.clone();
        reg.settings.clone()
    };
    host::host_log(&format!(
        "network updated: doh={} provider={} strict={} tor={}",
        sanitized.doh_enabled,
        sanitized.doh_provider.id(),
        sanitized.doh_strict,
        sanitized.tor_enabled
    ));
    // Switch the router first (it closes established tunnels when Tor mode
    // flips), then start/stop the Tor helper.
    super::net_router::update_config(sanitized.clone());
    super::tor::set_enabled(sanitized.tor_enabled);
    save_settings_to_disk(&settings);
    emit_network_state();
    Ok(())
}

/// Current language preference (`system` or a supported locale code).
pub fn language_preference() -> String {
    REGISTRY
        .lock()
        .ok()
        .and_then(|guard| {
            guard.as_ref().map(|reg| {
                bam_core::settings::normalize_language(&reg.settings.language)
            })
        })
        .unwrap_or_else(|| bam_core::settings::DEFAULT_LANGUAGE.to_string())
}

/// Configured update feed URL (empty string means the built-in feed).
pub fn update_feed_url() -> String {
    REGISTRY
        .lock()
        .ok()
        .and_then(|guard| {
            guard
                .as_ref()
                .map(|reg| reg.settings.updates.feed_url.clone())
        })
        .unwrap_or_default()
}

/// Chooses the UI/help language, persists it and broadcasts the change.
pub fn set_language(language: String) -> Result<(), String> {
    let normalized = bam_core::settings::normalize_language(&language);
    let settings = {
        let mut guard = REGISTRY.lock().map_err(|_| "tabs state poisoned")?;
        let reg = guard.as_mut().ok_or("tabs not initialized")?;
        reg.settings.language = normalized.clone();
        reg.settings.clone()
    };
    host::host_log(&format!("language: {normalized}"));
    save_settings_to_disk(&settings);
    emit_ui_state();
    Ok(())
}

/// Opens a profile directory in the system file manager (About page).
pub fn open_folder(path: std::path::PathBuf) -> Result<(), String> {
    if let Err(err) = std::fs::create_dir_all(&path) {
        return Err(format!("cannot create folder: {err}"));
    }
    #[cfg(target_os = "windows")]
    {
        let mut cmd = std::process::Command::new("explorer");
        cmd.arg(&path);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        cmd.spawn().map_err(|err| format!("cannot open folder: {err}"))?;
    }
    #[cfg(not(target_os = "windows"))]
    {
        std::process::Command::new("xdg-open")
            .arg(&path)
            .spawn()
            .map_err(|err| format!("cannot open folder: {err}"))?;
    }
    Ok(())
}

/// Opens a file with the system's default handler (used for LICENSES.txt).
pub fn open_file(path: std::path::PathBuf) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        let mut cmd = std::process::Command::new("explorer");
        cmd.arg(&path);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        cmd.spawn().map_err(|err| format!("cannot open file: {err}"))?;
    }
    #[cfg(not(target_os = "windows"))]
    {
        std::process::Command::new("xdg-open")
            .arg(&path)
            .spawn()
            .map_err(|err| format!("cannot open file: {err}"))?;
    }
    Ok(())
}

/// Opens the bundled third-party licenses file (LICENSES.txt, next to the
/// executable) with the system's default handler.
fn open_licenses() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|err| format!("cannot locate executable: {err}"))?;
    let dir = exe.parent().ok_or_else(|| "no executable directory".to_string())?;
    open_file(dir.join("LICENSES.txt"))
}
pub fn downloads_ask() -> bool {
    REGISTRY
        .lock()
        .ok()
        .and_then(|guard| {
            guard
                .as_ref()
                .map(|reg| reg.settings.downloads_ask)
        })
        .unwrap_or(true)
}

/// Updates the "ask where to save downloads" preference.
pub fn set_downloads_ask(ask: bool) -> Result<(), String> {
    let settings = {
        let mut guard = REGISTRY.lock().map_err(|_| "tabs state poisoned")?;
        let reg = guard.as_mut().ok_or("tabs not initialized")?;
        reg.settings.downloads_ask = ask;
        reg.settings.clone()
    };
    save_settings_to_disk(&settings);
    emit_ui_state();
    Ok(())
}

/// Chooses the omnibox search engine, persists it and pushes the new state.
pub fn set_search_engine(engine: SearchEngine) -> Result<(), String> {
    let settings = {
        let mut guard = REGISTRY.lock().map_err(|_| "tabs state poisoned")?;
        let reg = guard.as_mut().ok_or("tabs not initialized")?;
        reg.settings.search_engine = engine;
        reg.settings.clone()
    };
    host::host_log(&format!("search engine: {}", engine.name()));
    save_settings_to_disk(&settings);
    emit_ui_state();
    Ok(())
}

/// Current layout preferences (thread-safe; used when computing browser
/// rectangles).
pub fn ui_state() -> UiState {
    REGISTRY
        .lock()
        .ok()
        .and_then(|guard| guard.as_ref().map(|reg| reg.settings.ui.clone()))
        .unwrap_or_default()
}

pub fn block_third_party_cookies() -> bool {
    shield_snapshot()
        .map(|snapshot| snapshot.block_third_party_cookies)
        .unwrap_or(true)
}

pub fn send_dnt() -> bool {
    shield_snapshot()
        .map(|snapshot| snapshot.send_dnt)
        .unwrap_or(true)
}

/// Updates the cookie and tracking-signal privacy switches, persists them
/// and reloads the active page of every window so the change applies to the
/// already loaded documents.
pub fn set_privacy(third_party_cookies: bool, send_dnt: bool) -> Result<(), String> {
    let (reloads, settings, windows) = {
        let mut guard = REGISTRY.lock().map_err(|_| "tabs state poisoned")?;
        let reg = guard.as_mut().ok_or("tabs not initialized")?;
        reg.settings.block_third_party_cookies = third_party_cookies;
        reg.settings.send_dnt = send_dnt;
        let mut reloads = Vec::new();
        let mut windows = Vec::new();
        for state in &reg.windows {
            windows.push(state.id);
            if let Some(browser) = state.active_browser() {
                reloads.push(browser);
            }
        }
        (reloads, reg.settings.clone(), windows)
    };
    host::host_log(&format!(
        "privacy updated: third_party_cookies={third_party_cookies} send_dnt={send_dnt}"
    ));
    save_settings_to_disk(&settings);
    for window in windows {
        emit_tabs(window);
    }
    emit_ui_state();
    for browser in reloads {
        browser.reload();
    }
    Ok(())
}

/// Applies new layout preferences (sanitised/clamped), persists them and
/// re-lays out the CEF browsers of every window.
pub fn update_ui(ui: UiState) -> Result<(), String> {
    let (sanitized, settings) = {
        let mut guard = REGISTRY.lock().map_err(|_| "tabs state poisoned")?;
        let reg = guard.as_mut().ok_or("tabs not initialized")?;
        reg.settings.ui = ui.sanitized();
        (reg.settings.ui.clone(), reg.settings.clone())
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
    host::apply_current_layout_all();
    emit_ui_state();
    Ok(())
}

/// Shield master switch: pauses/resumes blocking everywhere and reloads the
/// active page of every window so the change is visible immediately.
pub fn set_shield_enabled(enabled: bool) -> Result<(), String> {
    let (reloads, settings, windows) = {
        let mut guard = REGISTRY.lock().map_err(|_| "tabs state poisoned")?;
        let reg = guard.as_mut().ok_or("tabs not initialized")?;
        reg.settings.adblock_enabled = enabled;
        let mut reloads = Vec::new();
        let mut windows = Vec::new();
        for state in &reg.windows {
            windows.push(state.id);
            if let Some(browser) = state.active_browser() {
                reloads.push(browser);
            }
        }
        (reloads, reg.settings.clone(), windows)
    };
    host::host_log(&format!(
        "shield master {}",
        if enabled { "enabled" } else { "paused" }
    ));
    save_settings_to_disk(&settings);
    for window in windows {
        emit_tabs(window);
    }
    emit_ui_state();
    for browser in reloads {
        browser.reload();
    }
    Ok(())
}

// ── Window lifecycle ────────────────────────────────────────────────────

/// Builds the initial registry from an optional saved session and returns
/// what the host needs to create the native windows. `start_url` (from
/// `--url=`) is opened in the first window as soon as its UI browser exists.
pub fn init(start_url: Option<String>, session: Option<Session>) -> Vec<WindowBoot> {
    let settings = Settings::load(&settings_file());
    let mut windows: Vec<TabsState> = Vec::new();
    let mut boots: Vec<WindowBoot> = Vec::new();
    let mut next_window_id: WindowId = 1;
    let mut next_tab_id: TabId = 1;

    if let Some(session) = session {
        for saved in &session.windows {
            let id = next_window_id;
            next_window_id += 1;
            let mut tabs = Vec::new();
            for saved_tab in &saved.tabs {
                let tab_id = next_tab_id;
                next_tab_id += 1;
                let mut tab = Tab::new_tab(tab_id);
                if allowed_restored_url(&saved_tab.url) && saved_tab.url != bam_core::url::NEWTAB_URL {
                    tab.title = if saved_tab.title.is_empty() {
                        saved_tab.url.clone()
                    } else {
                        saved_tab.title.clone()
                    };
                    tab.url = saved_tab.url.clone();
                    tab.suspended = true;
                } else if !saved_tab.url.trim().is_empty()
                    && saved_tab.url != bam_core::url::NEWTAB_URL
                {
                    host::host_log("session tab skipped: unsupported URL scheme");
                }
                tabs.push(tab);
            }
            let active = if tabs.is_empty() {
                let tab_id = next_tab_id;
                next_tab_id += 1;
                tabs.push(Tab::new_tab(tab_id));
                tab_id
            } else {
                tabs[saved.clamped_active()].id
            };
            let placement = saved
                .window
                .and_then(|w| window::sanitize_bounds(w.x, w.y, w.w, w.h));
            let maximized = saved.window.map(|w| w.maximized).unwrap_or(false);
            boots.push(WindowBoot {
                id,
                placement,
                maximized,
            });
            windows.push(TabsState {
                id,
                hwnd: 0,
                tabs,
                active,
                overlay_visible: false,
                split: None,
            });
        }
    }

    if windows.is_empty() {
        let id = next_window_id;
        next_window_id += 1;
        let tab_id = next_tab_id;
        next_tab_id += 1;
        windows.push(TabsState {
            id,
            hwnd: 0,
            tabs: vec![Tab::new_tab(tab_id)],
            active: tab_id,
            overlay_visible: false,
            split: None,
        });
        boots.push(WindowBoot {
            id,
            placement: None,
            maximized: false,
        });
    }

    let first_id = windows[0].id;
    if let Some(url) = start_url {
        if let Ok(mut slot) = START_URL.lock() {
            *slot = Some((first_id, url));
        }
    }
    publish_shield_snapshot(&settings);
    if let Ok(mut guard) = REGISTRY.lock() {
        *guard = Some(Registry {
            settings,
            windows,
            next_window_id,
            next_tab_id,
        });
    }
    touch_window(first_id);
    boots
}

/// Creates an additional window with a fresh new-tab page (Ctrl+N / "New
/// Window"); the host then creates the native window and its UI browser.
pub fn create_window() -> Option<(WindowId, TabId)> {
    let mut guard = REGISTRY.lock().ok()?;
    let reg = guard.as_mut()?;
    let id = reg.next_window_id;
    reg.next_window_id += 1;
    let tab_id = reg.fresh_tab_id();
    reg.windows.push(TabsState {
        id,
        hwnd: 0,
        tabs: vec![Tab::new_tab(tab_id)],
        active: tab_id,
        overlay_visible: false,
        split: None,
    });
    touch_window(id);
    Some((id, tab_id))
}

/// Records the native window handle of a registry window.
pub fn attach_window(window: WindowId, hwnd: isize) {
    if let Ok(mut guard) = REGISTRY.lock() {
        if let Some(reg) = guard.as_mut() {
            if let Some(state) = reg.window_mut(window) {
                state.hwnd = hwnd;
            }
        }
    }
}

/// Removes a closed window from the registry (its browsers are destroyed by
/// destroying the native window).
pub fn remove_window(window: WindowId) -> bool {
    let mut guard = match REGISTRY.lock() {
        Ok(guard) => guard,
        Err(_) => return false,
    };
    let Some(reg) = guard.as_mut() else {
        return false;
    };
    let before = reg.windows.len();
    reg.windows.retain(|w| w.id != window);
    reg.windows.len() != before
}

/// Called as a posted UI-thread task right after a window's UI browser was
/// created: opens `--url=` for that window if present, otherwise restores the
/// previous session's active tab (only that one is loaded; the rest stay
/// asleep until clicked).
pub fn open_start_url(window: WindowId) {
    let start = START_URL.lock().ok().and_then(|mut slot| {
        let take = matches!(slot.as_ref(), Some((id, _)) if *id == window);
        if take {
            slot.take().map(|(_, url)| url)
        } else {
            None
        }
    });
    if let Some(url) = start {
        if bam_core::url::normalize_input(&url).is_some() {
            let _ = navigate_active(window, &url);
            return;
        }
    }
    emit_tabs(window);
    resume_active_if_suspended(window);
}

// ── Snapshots, events, persistence ──────────────────────────────────────

/// Pushes the full tab snapshot of `window` to its UI, updates the window
/// title and persists the session.
pub fn emit_tabs(window: WindowId) {
    let snapshot = {
        let Ok(guard) = REGISTRY.lock() else {
            return;
        };
        let Some(reg) = guard.as_ref() else {
            return;
        };
        let Some(state) = reg.window(window) else {
            return;
        };
        let tabs = state
            .tabs
            .iter()
            .map(|tab| tab.info(shield_enabled_for(&reg.settings, &tab.url)))
            .collect::<Vec<_>>();
        let title = state
            .tab(state.active)
            .map(|t| t.title.clone())
            .unwrap_or_default();
        (tabs, state.active, title, state.split, state.hwnd)
    };
    update_window_title(snapshot.4, &snapshot.2);
    bridge::push_event(
        window,
        ShellEvent::TabsChanged {
            tabs: snapshot.0,
            active: Some(snapshot.1),
            split: snapshot.3,
        },
    );
    save_session();
}

/// Builds the session snapshot of all windows (tabs + placement). Never holds
/// the registry lock across window calls.
fn build_session() -> Option<Session> {
    struct WindowSnapshot {
        hwnd: isize,
        active: usize,
        tabs: Vec<SessionTab>,
    }
    let snapshots: Vec<WindowSnapshot> = {
        let guard = REGISTRY.lock().ok()?;
        let reg = guard.as_ref()?;
        if reg.windows.is_empty() {
            return Some(Session {
                version: Session::VERSION,
                windows: Vec::new(),
            });
        }
        reg.windows
            .iter()
            .filter(|state| state.hwnd != 0)
            .map(|state| WindowSnapshot {
                hwnd: state.hwnd,
                active: state
                    .tabs
                    .iter()
                    .position(|t| t.id == state.active)
                    .unwrap_or(0),
                tabs: state
                    .tabs
                    .iter()
                    .map(|t| SessionTab {
                        title: t.title.clone(),
                        url: t.url.clone(),
                    })
                    .collect(),
            })
            .collect()
    };
    if snapshots.is_empty() {
        // Windows still starting up (no native handle yet): nothing to save.
        return None;
    }
    let windows = snapshots
        .into_iter()
        .map(|snapshot| {
            let (x, y, w, h, maximized) = window::window_state(snapshot.hwnd);
            SessionWindow {
                window: Some(WindowState {
                    x,
                    y,
                    w,
                    h,
                    maximized,
                }),
                active: snapshot.active,
                tabs: snapshot.tabs,
            }
        })
        .collect();
    Some(Session {
        version: Session::VERSION,
        windows,
    })
}

/// Current session (open windows with tabs + placement) for a transfer export.
pub fn session_snapshot() -> Option<Session> {
    build_session()
}

/// Current settings (in-memory authoritative copy) for a transfer export.
pub fn settings_snapshot() -> Option<Settings> {
    REGISTRY
        .lock()
        .ok()
        .and_then(|guard| guard.as_ref().map(|reg| reg.settings.clone()))
}

/// Writes the current windows + placements to `session.json`. Called after
/// every change (the file is tiny) and once more on shutdown.
pub fn save_session() {
    let Some(session) = build_session() else {
        return;
    };
    if let Err(err) = session.save(&session_path()) {
        host::host_log(&format!("session save failed: {err}"));
    }
}

/// Replaces the settings with an imported copy (sanitised), persists it and
/// pushes the new state to the UI. If the shield status of an active page
/// changed, that page is reloaded so the counters/filters match at once.
fn allowed_restored_url(url: &str) -> bool {
    let url = url.trim();
    url.starts_with("http://") || url.starts_with("https://") || url == bam_core::url::NEWTAB_URL
}

/// Removes scriptlet rules from settings imported from an untrusted `.bam`
/// file: a key/snapshot could otherwise inject arbitrary JavaScript into every
/// page via `##+js(...)` / AdGuard `#%#` rules.
pub(crate) fn sanitize_imported_settings(mut settings: Settings) -> Settings {
    let before = settings.custom_filters.clone();
    let kept: Vec<&str> = before
        .lines()
        .filter(|line| {
            let lower = line.to_ascii_lowercase();
            !lower.contains("+js(") && !lower.contains("#%#")
        })
        .collect();
    let cleaned = kept.join("\n");
    if cleaned != before {
        host::host_log("imported shield filters: scriptlet rules removed");
        settings.custom_filters = cleaned;
    }
    settings.ui = settings.ui.sanitized();
    settings
}

pub fn apply_imported_settings(settings: Settings) -> Result<(), String> {
    let settings = sanitize_imported_settings(settings);
    let (reloads, settings, windows) = {
        let mut guard = REGISTRY.lock().map_err(|_| "tabs state poisoned")?;
        let reg = guard.as_mut().ok_or("tabs not initialized")?;
        let mut reloads = Vec::new();
        let mut windows = Vec::new();
        for state in &reg.windows {
            windows.push(state.id);
            let url = state
                .tab(state.active)
                .map(|t| t.url.clone())
                .unwrap_or_default();
            let was_enabled = shield_enabled_for(&reg.settings, &url);
            let now_enabled = shield_enabled_for(&settings, &url);
            if was_enabled != now_enabled {
                if let Some(browser) = state.active_browser() {
                    reloads.push(browser);
                }
            }
        }
        reg.settings = settings.clone();
        (reloads, reg.settings.clone(), windows)
    };
    save_settings_to_disk(&settings);
    emit_ui_state();
    adblock::reload_with(
        settings.disabled_lists.clone(),
        settings.custom_filters.clone(),
        shield_custom_list_texts(&settings),
    );
    emit_shield_config();
    for window in windows {
        emit_tabs(window);
    }
    for browser in reloads {
        browser.reload();
    }
    Ok(())
}

/// Adds the tabs from an imported session to the active window's tab strip.
/// With `replace` the current tabs are closed first and the imported active
/// tab is loaded immediately; otherwise the imported tabs are appended as
/// sleeping tabs. Returns how many tabs were imported.
pub fn import_tabs(session: &Session, replace: bool) -> Result<usize, String> {
    let window = active_window();
    host::close_menu(window);
    host::close_findbar(window);
    let saved_tabs = session.all_tabs();
    let saved_active = session.primary().map(|w| w.clamped_active()).unwrap_or(0);
    let (old_browsers, added) = {
        let mut guard = REGISTRY.lock().map_err(|_| "tabs state poisoned")?;
        let reg = guard.as_mut().ok_or("tabs not initialized")?;
        let fresh_id = reg.fresh_tab_id();
        let mut old_browsers = Vec::new();
        {
            let state = reg.window_mut(window).ok_or("window not found")?;
            if replace {
                for tab in state.tabs.drain(..) {
                    if let Some(browser) = tab.browser {
                        old_browsers.push(browser);
                    }
                }
                state.split = None;
                state.active = 0;
            }
        }
        let mut added = 0usize;
        for saved in &saved_tabs {
            let url = saved.url.trim();
            if url.is_empty() {
                continue;
            }
            if !allowed_restored_url(url) {
                host::host_log("imported tab skipped: unsupported URL scheme");
                continue;
            }
            let id = reg.fresh_tab_id();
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
            let state = reg.window_mut(window).ok_or("window not found")?;
            state.tabs.push(tab);
            added += 1;
        }
        if replace {
            let state = reg.window_mut(window).ok_or("window not found")?;
            if state.tabs.is_empty() {
                state.tabs.push(Tab::new_tab(fresh_id));
                state.active = fresh_id;
            } else {
                let index = saved_active.min(state.tabs.len() - 1);
                state.active = state.tabs[index].id;
            }
            state.overlay_visible = false;
        }
        (old_browsers, added)
    };
    for browser in old_browsers {
        host::destroy_browser(&browser);
    }
    host::focus_ui(window);
    emit_tabs(window);
    if replace {
        resume_active_if_suspended(window);
    }
    Ok(added)
}

fn update_window_title(hwnd: isize, title: &str) {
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

/// Executes a command received from the UI of `window`. Errors are reported
/// back to the caller (`cefQuery` failure callback) and never panic.
pub fn handle_command(window: WindowId, cmd: UiCommand) -> Result<(), String> {
    touch_window(window);
    match cmd {
        UiCommand::Sync => {
            emit_tabs(window);
            emit_ui_state();
            emit_network_state();
            super::updater::emit_status();
            super::transfer::emit_last_status();
            super::library::emit_bookmarks();
            emit_shield_config();
            extensions::emit_extensions();
            Ok(())
        }
        UiCommand::Navigate { url } => navigate_active(window, &url),
        UiCommand::NewTab { url } => {
            new_tab(window, url.as_deref());
            Ok(())
        }
        UiCommand::CloseTab { tab_id } => {
            close_tab(window, tab_id);
            Ok(())
        }
        UiCommand::ActivateTab { tab_id } => {
            activate_tab(window, tab_id);
            Ok(())
        }
        UiCommand::Back => history(window, |b| b.go_back()),
        UiCommand::Forward => history(window, |b| b.go_forward()),
        UiCommand::Reload => {
            reload_active(window);
            Ok(())
        }
        UiCommand::Stop => history(window, |b| b.stop_load()),
        UiCommand::ToggleShield => toggle_shield(window),
        UiCommand::SetShieldEnabled { enabled } => set_shield_enabled(enabled),
        UiCommand::SetPrivacy {
            third_party_cookies,
            send_dnt,
        } => set_privacy(third_party_cookies, send_dnt),
        UiCommand::UpdateUi { ui } => update_ui(ui),
        UiCommand::SetSearchEngine { engine } => set_search_engine(engine),
        UiCommand::SetLanguage { language } => set_language(language),
        UiCommand::SetNetwork { network } => set_network(network),
        UiCommand::RequestNetworkStatus => {
            emit_network_state();
            Ok(())
        }
        UiCommand::CheckForUpdates => {
            super::updater::check_for_updates();
            Ok(())
        }
        UiCommand::InstallUpdate => {
            super::updater::install_update();
            Ok(())
        }
        UiCommand::OpenProfileFolder => {
            let profile = bam_core::ProfilePaths::active();
            open_folder(profile.root.clone())
        }
        UiCommand::OpenLogsFolder => {
            let profile = bam_core::ProfilePaths::active();
            open_folder(profile.logs.clone())
        }
        UiCommand::OpenLicenses => open_licenses(),
        UiCommand::SetOverlay { visible } => set_overlay(window, visible),
        UiCommand::WindowControl { action } => {
            window_control(window, action);
            Ok(())
        }
        UiCommand::ToggleMenu { anchor } => {
            host::toggle_menu(window, anchor);
            Ok(())
        }
        UiCommand::CloseMenu => {
            host::close_menu(window);
            Ok(())
        }
        UiCommand::ResizeMenu { height } => {
            host::resize_menu(window, height);
            Ok(())
        }
        UiCommand::MenuAction { action } => menu_action(window, action),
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
            apply_bookmarks,
        } => {
            super::transfer::apply_key(apply_settings, open_tabs, replace_tabs, apply_bookmarks);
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
            super::library::toggle_bookmark_active(window);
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
            host::find_in_active(window, &text, forward, match_case, find_next);
            Ok(())
        }
        UiCommand::CloseFind => {
            host::close_findbar(window);
            Ok(())
        }
        UiCommand::NewWindow => {
            host::open_window();
            Ok(())
        }
        UiCommand::SplitTab {
            tab_id,
            target_tab_id,
            side,
        } => split_tab(window, tab_id, target_tab_id, side),
        UiCommand::UnsplitTab { tab_id } => {
            unsplit_tab(window, tab_id);
            Ok(())
        }
        UiCommand::SetSplitRatio { ratio } => {
            set_split_ratio(window, ratio);
            Ok(())
        }
        UiCommand::Unsplit => {
            unsplit(window);
            Ok(())
        }
        UiCommand::MoveTab { tab_id, index } => {
            move_tab(window, tab_id, index);
            Ok(())
        }
        UiCommand::RequestShieldConfig => {
            emit_shield_config();
            Ok(())
        }
        UiCommand::SetShieldLists { disabled } => set_shield_lists(disabled),
        UiCommand::SetCustomFilters { filters } => set_custom_filters(filters),
        UiCommand::SetCustomLists { lists } => set_custom_lists(lists),
        UiCommand::RefreshCustomLists => {
            refresh_custom_lists_async();
            Ok(())
        }
        UiCommand::StartElementPicker => {
            host::start_element_picker(window);
            Ok(())
        }
        UiCommand::ToggleBookmarksPanel { anchor } => {
            host::toggle_bookmarks_panel(window, anchor);
            Ok(())
        }
        UiCommand::CloseBookmarksPanel => {
            host::close_bookmarks_panel(window);
            Ok(())
        }
        UiCommand::ResizeBookmarksPanel { height } => {
            host::resize_bookmarks_panel(window, height);
            Ok(())
        }
        UiCommand::RequestBookmarks => {
            super::library::emit_bookmarks();
            Ok(())
        }
        UiCommand::RequestExtensions => {
            extensions::emit_extensions();
            Ok(())
        }
        UiCommand::SetExtensionEnabled { id, enabled } => {
            if host::is_ephemeral() {
                return Err("extensions are disabled in ephemeral sessions".into());
            }
            extensions::set_enabled(window, &id, enabled);
            Ok(())
        }
        UiCommand::RemoveExtension { id } => {
            extensions::remove(&id);
            Ok(())
        }
        UiCommand::ReloadExtension { id } => {
            extensions::reload_extension(window, &id);
            Ok(())
        }
        UiCommand::LoadUnpackedExtension => {
            if host::is_ephemeral() {
                return Err("extensions are disabled in ephemeral sessions".into());
            }
            extensions::load_unpacked_dialog(window);
            Ok(())
        }
        UiCommand::InstallExtensionFile => {
            if host::is_ephemeral() {
                return Err("extensions are disabled in ephemeral sessions".into());
            }
            extensions::install_from_file_dialog(window);
            Ok(())
        }
        UiCommand::ConfirmExtensionInstall { id } => extensions::confirm_install(window, &id),
        UiCommand::CancelExtensionInstall { id } => {
            extensions::cancel_install(&id);
            Ok(())
        }
        UiCommand::OpenExtensionPopup { ext_id, anchor } => {
            host::close_menu(window);
            host::close_findbar(window);
            extensions::open_popup(window, &ext_id, Some(anchor))
        }
        UiCommand::CloseExtensionPopup => {
            extensions::close_popup();
            Ok(())
        }
        UiCommand::ResizeExtensionPopup { width, height } => {
            extensions::resize_popup(width, height);
            Ok(())
        }
    }
}

/// Runs an item chosen in the "⋮" menu popup of `window`.
fn menu_action(window: WindowId, action: MenuAction) -> Result<(), String> {
    host::close_menu(window);
    match action {
        MenuAction::NewTab => {
            new_tab(window, None);
            Ok(())
        }
        MenuAction::NewWindow => {
            host::open_window();
            Ok(())
        }
        MenuAction::History => open_page(window, "history"),
        MenuAction::Downloads => open_page(window, "downloads"),
        MenuAction::Extensions => open_page(window, "extensions"),
        MenuAction::Settings => open_settings(window, "general"),
        MenuAction::Help => open_settings(window, "help"),
        MenuAction::Widgets => open_settings(window, "widgets"),
        MenuAction::About => open_settings(window, "about"),
        MenuAction::Exit => {
            host::close_all_windows();
            Ok(())
        }
    }
}

/// Opens one of the internal library pages (History / Downloads / Extensions)
/// in `window`: hides content browsers and tells the UI to show the page.
pub fn open_page(window: WindowId, name: &str) -> Result<(), String> {
    touch_window(window);
    host::close_menu(window);
    host::close_findbar(window);
    host::close_bookmarks_panel(window);
    extensions::close_popup();
    let browsers = {
        let mut guard = REGISTRY.lock().map_err(|_| "tabs state poisoned")?;
        let reg = guard.as_mut().ok_or("tabs not initialized")?;
        let state = reg.window_mut(window).ok_or("window not found")?;
        state.overlay_visible = true;
        state.visible_browsers()
    };
    for (tab_id, browser) in browsers {
        host::show_content_browser(window, tab_id, &browser, false);
    }
    host::focus_ui(window);
    match name {
        "history" => super::library::emit_history(),
        "downloads" => super::library::emit_downloads(),
        "extensions" => extensions::emit_extensions(),
        _ => {}
    }
    let clean: String = name.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    host::ui_eval(
        window,
        &format!("window.__bamOpenPage && window.__bamOpenPage('{clean}');"),
    );
    Ok(())
}

/// Opens the Settings dialog (a modal overlay drawn by the UI browser) on the
/// given section and hides the content browsers of `window` while it is up;
/// the UI closes it with `SetOverlay { visible:false }`.
pub fn open_settings(window: WindowId, section: &str) -> Result<(), String> {
    touch_window(window);
    host::close_menu(window);
    host::close_findbar(window);
    host::close_bookmarks_panel(window);
    extensions::close_popup();
    let browsers = {
        let mut guard = REGISTRY.lock().map_err(|_| "tabs state poisoned")?;
        let reg = guard.as_mut().ok_or("tabs not initialized")?;
        let state = reg.window_mut(window).ok_or("window not found")?;
        state.overlay_visible = true;
        state.visible_browsers()
    };
    for (tab_id, browser) in browsers {
        host::show_content_browser(window, tab_id, &browser, false);
    }
    host::focus_ui(window);
    let section: String = section.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    host::ui_eval(
        window,
        &format!("window.__bamOpenSettings && window.__bamOpenSettings('{section}');"),
    );
    Ok(())
}

/// Hides the content browsers while an in-UI panel covers the viewport of
/// `window`, and brings them back (respecting a split view) when it closes.
pub fn set_overlay(window: WindowId, visible: bool) -> Result<(), String> {
    if visible {
        host::close_findbar(window);
        host::close_bookmarks_panel(window);
        extensions::close_popup();
    }
    let browsers = {
        let mut guard = REGISTRY.lock().map_err(|_| "tabs state poisoned")?;
        let reg = guard.as_mut().ok_or("tabs not initialized")?;
        let state = reg.window_mut(window).ok_or("window not found")?;
        state.overlay_visible = visible;
        state.visible_browsers()
    };
    // `visible` is the overlay flag: an overlay hides the content browsers.
    for (tab_id, browser) in &browsers {
        host::show_content_browser(window, *tab_id, browser, !visible);
    }
    if visible || browsers.is_empty() {
        host::focus_ui(window);
    }
    Ok(())
}

// ── Shield configuration (filter lists, My filters, custom lists) ───────

/// Cache location of a custom remote filter list (stable FNV-1a hash of URL).
fn custom_list_cache_path(url: &str) -> std::path::PathBuf {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in url.as_bytes() {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x1000_0000_01b3);
    }
    bam_core::ProfilePaths::active()
        .root
        .join("lists-cache")
        .join(format!("{hash:016x}.txt"))
}

/// Cached texts of enabled custom filter lists (passed to the engine).
pub fn shield_custom_list_texts(settings: &Settings) -> Vec<String> {
    let mut texts = Vec::new();
    for list in &settings.custom_lists {
        if !list.enabled || list.url.trim().is_empty() {
            continue;
        }
        if let Ok(text) = std::fs::read_to_string(custom_list_cache_path(list.url.trim())) {
            if !text.trim().is_empty() {
                texts.push(text);
            }
        }
    }
    texts
}

/// Current Shield configuration (bundled lists with enabled flags, custom
/// rules and custom lists) for the settings UI.
pub fn shield_config_snapshot() -> ShieldConfig {
    let settings = REGISTRY
        .lock()
        .ok()
        .and_then(|guard| guard.as_ref().map(|reg| reg.settings.clone()))
        .unwrap_or_default();
    let lists = adblock::lists_dir()
        .map(|dir| adblock::list_catalog(&dir))
        .unwrap_or_default()
        .into_iter()
        .map(|info| ShieldListInfo {
            enabled: !settings.disabled_lists.iter().any(|d| d == &info.file),
            file: info.file,
            title: info.title,
            hint: info.hint,
        })
        .collect();
    ShieldConfig {
        lists,
        custom_filters: settings.custom_filters.clone(),
        custom_lists: settings
            .custom_lists
            .iter()
            .map(|list| CustomListInfo {
                url: list.url.clone(),
                enabled: list.enabled,
            })
            .collect(),
    }
}

/// Pushes the Shield configuration to the UI of every window.
pub fn emit_shield_config() {
    bridge::broadcast(ShellEvent::ShieldConfigChanged {
        config: shield_config_snapshot(),
    });
}

fn save_and_reload_shield(settings: &Settings) {
    save_settings_to_disk(settings);
    adblock::reload_with(
        settings.disabled_lists.clone(),
        settings.custom_filters.clone(),
        shield_custom_list_texts(settings),
    );
    emit_shield_config();
}

fn set_shield_lists(disabled: Vec<String>) -> Result<(), String> {
    let settings = {
        let mut guard = REGISTRY.lock().map_err(|_| "tabs state poisoned")?;
        let reg = guard.as_mut().ok_or("tabs not initialized")?;
        let mut disabled: Vec<String> = disabled
            .into_iter()
            .map(|name| name.trim().to_string())
            .filter(|name| !name.is_empty())
            .collect();
        disabled.sort();
        disabled.dedup();
        reg.settings.disabled_lists = disabled;
        reg.settings.clone()
    };
    save_and_reload_shield(&settings);
    Ok(())
}

/// Appends one rule to "My filters" (element picker), persists it and
/// rebuilds the shield engine. Returns `false` when the rule is already there.
pub fn append_custom_filter(rule: &str) -> bool {
    let rule = rule.trim();
    if rule.is_empty() {
        return false;
    }
    let settings = {
        let Ok(mut guard) = REGISTRY.lock() else {
            return false;
        };
        let Some(reg) = guard.as_mut() else {
            return false;
        };
        let current = reg.settings.custom_filters.trim_end();
        if current.lines().any(|line| line.trim() == rule) {
            return true;
        }
        let next = if current.is_empty() {
            format!("{rule}\n")
        } else {
            format!("{current}\n{rule}\n")
        };
        reg.settings.custom_filters = next;
        reg.settings.clone()
    };
    save_and_reload_shield(&settings);
    true
}

fn set_custom_filters(filters: String) -> Result<(), String> {
    let settings = {
        let mut guard = REGISTRY.lock().map_err(|_| "tabs state poisoned")?;
        let reg = guard.as_mut().ok_or("tabs not initialized")?;
        reg.settings.custom_filters = filters;
        reg.settings.clone()
    };
    save_and_reload_shield(&settings);
    Ok(())
}

fn set_custom_lists(lists: Vec<CustomListInfo>) -> Result<(), String> {
    let settings = {
        let mut guard = REGISTRY.lock().map_err(|_| "tabs state poisoned")?;
        let reg = guard.as_mut().ok_or("tabs not initialized")?;
        let mut custom: Vec<bam_core::settings::CustomList> = Vec::new();
        for list in lists {
            let url = list.url.trim().to_string();
            if url.is_empty() || custom.iter().any(|existing| existing.url == url) {
                continue;
            }
            custom.push(bam_core::settings::CustomList {
                url,
                enabled: list.enabled,
            });
        }
        reg.settings.custom_lists = custom;
        reg.settings.clone()
    };
    save_and_reload_shield(&settings);
    refresh_custom_lists_async();
    Ok(())
}

/// Custom filter lists may live on the public HTTPS web or on loopback (for
/// locally hosted lists); plain HTTP and private-network hosts are rejected so
/// an imported settings file cannot turn the list refresh into an SSRF probe.
fn custom_list_url_allowed(url: &str) -> bool {
    let trimmed = url.trim();
    let https = trimmed.starts_with("https://");
    if !https && !trimmed.starts_with("http://") {
        return false;
    }
    let Some(host) = bam_core::url::host_of(trimmed) else {
        return false;
    };
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    if bare == "localhost" || bare == "127.0.0.1" || bare == "::1" {
        return true;
    }
    https && !super::library::host_is_local_or_private(&host)
}

/// Downloads all enabled custom filter lists in the background, then rebuilds
/// the engine and pushes the updated configuration to the UI.
pub fn refresh_custom_lists_async() {
    let urls: Vec<String> = REGISTRY
        .lock()
        .ok()
        .and_then(|guard| {
            guard.as_ref().map(|reg| {
                reg.settings
                    .custom_lists
                    .iter()
                    .filter(|list| list.enabled && !list.url.trim().is_empty())
                    .map(|list| list.url.trim().to_string())
                    .collect()
            })
        })
        .unwrap_or_default();
    if urls.is_empty() {
        return;
    }
    let urls: Vec<String> = urls
        .into_iter()
        .filter(|url| {
            let ok = custom_list_url_allowed(url);
            if !ok {
                host::host_log("custom list skipped: URL must use https (plain http only for loopback)");
            }
            ok
        })
        .collect();
    if urls.is_empty() {
        return;
    }
    let spawn = std::thread::Builder::new()
        .name("bam-lists".to_string())
        .spawn(move || {
            for url in urls {
                match super::http::get_checked(&url, 8 * 1024 * 1024, |target| {
                    custom_list_url_allowed(target)
                }) {
                    Ok(bytes) => {
                        let path = custom_list_cache_path(&url);
                        if let Some(parent) = path.parent() {
                            let _ = std::fs::create_dir_all(parent);
                        }
                        let text = String::from_utf8_lossy(&bytes).to_string();
                        if let Err(err) = std::fs::write(&path, text) {
                            host::host_log(&format!("custom list save failed: {err}"));
                        } else {
                            host::host_log(&format!(
                                "custom list downloaded: {url} ({} KB)",
                                bytes.len() / 1024
                            ));
                        }
                    }
                    Err(err) => {
                        host::host_log(&format!("custom list download failed: {url}: {err}"))
                    }
                }
            }
            let mut task = ReloadShieldTask::new();
            post_task(ThreadId::UI, Some(&mut task));
        });
    if let Err(err) = spawn {
        host::host_log(&format!("custom list thread failed: {err}"));
    }
}

wrap_task! {
    struct ReloadShieldTask;

    impl Task {
        fn execute(&self) {
            reload_shield_from_settings();
        }
    }
}

fn reload_shield_from_settings() {
    let settings = REGISTRY
        .lock()
        .ok()
        .and_then(|guard| guard.as_ref().map(|reg| reg.settings.clone()));
    if let Some(settings) = settings {
        adblock::reload_with(
            settings.disabled_lists.clone(),
            settings.custom_filters.clone(),
            shield_custom_list_texts(&settings),
        );
        emit_shield_config();
    }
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
    let Some(snapshot) = shield_snapshot() else {
        return true;
    };
    match bam_core::url::site_key_of(page_url) {
        Some(site) => snapshot.adblock_enabled && !snapshot.disabled_sites.contains(&site),
        None => snapshot.adblock_enabled,
    }
}

/// Pauses/resumes the shield for the active tab's site, persists the change
/// and reloads the page so it applies to all requests.
pub fn toggle_shield(window: WindowId) -> Result<(), String> {
    let (reload, settings) = {
        let mut guard = REGISTRY.lock().map_err(|_| "tabs state poisoned")?;
        let reg = guard.as_mut().ok_or("tabs not initialized")?;
        let state = reg.window_mut(window).ok_or("window not found")?;
        let active = state.active;
        let (url, browser) = {
            let tab = state.tab(active).ok_or("no active tab")?;
            (tab.url.clone(), tab.browser.clone())
        };
        let Some(site) = bam_core::url::site_key_of(&url) else {
            // New-tab page or other non-web page: nothing to toggle.
            return Ok(());
        };
        let enabled = reg.settings.toggle_site(&site);
        host::host_log(&format!(
            "shield {} for {site}",
            if enabled { "enabled" } else { "paused" }
        ));
        (browser, reg.settings.clone())
    };
    save_settings_to_disk(&settings);
    emit_tabs(window);
    if let Some(browser) = reload {
        browser.reload();
    }
    Ok(())
}

/// Called from CEF's IO thread for every request cancelled by the shield.
/// Uses only the lock-free atomic counter snapshot (no registry mutex).
pub fn on_request_blocked(browser_id: i32) {
    let counted_in = BLOCKED_COUNTERS.read().ok().and_then(|guard| {
        guard
            .as_ref()
            .and_then(|map| map.get(&browser_id).cloned())
    });
    let Some((window, counter)) = counted_in else {
        return;
    };
    counter.fetch_add(1, Ordering::Relaxed);
    // Pages with many trackers cancel dozens of requests in a burst; push
    // the counter at most every 250 ms (the final value is pushed when the
    // loading state changes).
    let now = PROCESS_START.get_or_init(Instant::now).elapsed().as_millis() as u64;
    let previous = LAST_BLOCK_PUSH_MS.load(Ordering::Relaxed);
    let should_push = now.saturating_sub(previous) >= 250
        && LAST_BLOCK_PUSH_MS
            .compare_exchange(previous, now, Ordering::Relaxed, Ordering::Relaxed)
            .is_ok();
    if should_push {
        let mut task = EmitTabsTask::new(window);
        post_task(ThreadId::UI, Some(&mut task));
    }
}

// Pushes a throttled blocked-counter update on the UI thread.
wrap_task! {
    struct EmitTabsTask {
        window: WindowId,
    }

    impl Task {
        fn execute(&self) {
            emit_tabs(self.window);
        }
    }
}

fn active_browser(window: WindowId) -> Option<Browser> {
    let guard = REGISTRY.lock().ok()?;
    let reg = guard.as_ref()?;
    reg.window(window)?.active_browser()
}

/// URL and title of the active tab of `window` when it shows a web page.
pub fn active_web_page(window: WindowId) -> Option<(String, String)> {
    let guard = REGISTRY.lock().ok()?;
    let reg = guard.as_ref()?;
    let state = reg.window(window)?;
    let tab = state.tab(state.active)?;
    if tab.url.starts_with("http://") || tab.url.starts_with("https://") {
        let title = if tab.title.trim().is_empty() {
            bam_core::url::host_of(&tab.url).unwrap_or_else(|| tab.url.clone())
        } else {
            tab.title.clone()
        };
        Some((tab.url.clone(), title))
    } else {
        None
    }
}

/// Browser of the active tab of `window` (used by the find bar).
pub fn active_content_browser(window: WindowId) -> Option<Browser> {
    active_browser(window)
}

/// `(tab id, url, title, active)` of every tab of `window` (used by the
/// extension `chrome.tabs` shim).
pub fn extension_tabs_snapshot(window: WindowId) -> Vec<(u32, String, String, bool)> {
    let Ok(guard) = REGISTRY.lock() else {
        return Vec::new();
    };
    let Some(state) = guard.as_ref().and_then(|reg| reg.window(window)) else {
        return Vec::new();
    };
    state
        .tabs
        .iter()
        .map(|tab| {
            (
                tab.id,
                tab.url.clone(),
                tab.title.clone(),
                tab.id == state.active,
            )
        })
        .collect()
}

/// Content browser of `tab_id` (used by `chrome.tabs.sendMessage`).
pub fn extension_content_browser(tab_id: u32) -> Option<Browser> {
    let guard = REGISTRY.lock().ok()?;
    let reg = guard.as_ref()?;
    for state in &reg.windows {
        if let Some(tab) = state.tabs.iter().find(|t| t.id == tab_id) {
            return tab.browser.clone();
        }
    }
    None
}

/// Opens `url` in a new active tab of `window` on behalf of an extension
/// (`chrome.tabs.create`). Returns `(tab id, url)`.
pub fn extension_new_tab(window: WindowId, url: Option<&str>) -> Option<(u32, String)> {
    touch_window(window);
    host::close_menu(window);
    host::close_findbar(window);
    host::close_bookmarks_panel(window);
    extensions::close_popup();
    let (tab_id, target, to_hide) = {
        let mut guard = REGISTRY.lock().ok()?;
        let reg = guard.as_mut()?;
        let id = reg.fresh_tab_id();
        let state = reg.window_mut(window)?;
        state.overlay_visible = false;
        let to_hide = state.visible_browsers();
        state.split = None;
        state.tabs.push(Tab::new_tab(id));
        state.active = id;
        (id, url.map(str::to_string), to_hide)
    };
    for (tab, browser) in to_hide {
        host::show_content_browser(window, tab, &browser, false);
    }
    host::focus_ui(window);
    emit_tabs(window);
    let opened = match &target {
        Some(target) => {
            let _ = navigate_active(window, target);
            target.clone()
        }
        None => bam_core::url::NEWTAB_URL.to_string(),
    };
    Some((tab_id, opened))
}

/// Gives keyboard focus back to the active page of `window`.
pub fn focus_active_content(window: WindowId) {
    let guard = match REGISTRY.lock() {
        Ok(guard) => guard,
        Err(_) => return,
    };
    let Some(state) = guard.as_ref().and_then(|reg| reg.window(window)) else {
        return;
    };
    if state.overlay_visible {
        return;
    }
    if let Some(browser) = state.active_browser() {
        if let Some(host) = browser.host() {
            host.set_focus(1);
        }
    }
}

fn history(window: WindowId, action: impl FnOnce(&Browser)) -> Result<(), String> {
    if let Some(browser) = active_browser(window) {
        action(&browser);
    }
    Ok(())
}

/// Starts loading the active tab of `window` if it is sleeping. Returns
/// `true` when a content browser was requested.
fn resume_active_if_suspended(window: WindowId) -> bool {
    let pending = {
        let Ok(mut guard) = REGISTRY.lock() else {
            return false;
        };
        let Some(reg) = guard.as_mut() else {
            return false;
        };
        let Some(state) = reg.window_mut(window) else {
            return false;
        };
        let active = state.active;
        match state.tab_mut(active) {
            Some(tab) if tab.suspended && tab.browser.is_none() => {
                tab.suspended = false;
                tab.loading = true;
                tab.blocked.store(0, Ordering::Relaxed);
                tab.last_active = Instant::now();
                Some((tab.id, tab.url.clone()))
            }
            _ => None,
        }
    };
    let Some((tab_id, url)) = pending else {
        return false;
    };
    emit_tabs(window);
    host::create_content_browser(tab_id, &url);
    true
}

/// Turns the active tab of `window` into an internal UI page (`bam://newtab` or
/// `bam://donate`) that has no content browser: any live browser is destroyed,
/// a split view closes, and the UI is focused so it can render the page.
fn turn_active_into_page(window: WindowId, url: &str, title: &str) -> Result<(), String> {
    let (old_browser, old_browser_id, hide) = {
        let mut guard = REGISTRY.lock().map_err(|_| "tabs state poisoned")?;
        let reg = guard.as_mut().ok_or("tabs not initialized")?;
        let state = reg.window_mut(window).ok_or("window not found")?;
        state.overlay_visible = false;
        let active = state.active;
        let hide = state.visible_browsers();
        state.split = None;
        let tab = state.tab_mut(active).ok_or("no active tab")?;
        let old = tab.browser.take();
        let old_id = tab.browser_id.take();
        tab.suspended = false;
        tab.title = title.to_string();
        tab.url = url.to_string();
        tab.loading = false;
        tab.can_go_back = false;
        tab.can_go_forward = false;
        (old, old_id, hide)
    };
    if let Some(id) = old_browser_id {
        unregister_blocked_counter(id);
        unregister_audible(id);
    }
    for (tab_id, browser) in hide {
        host::show_content_browser(window, tab_id, &browser, false);
    }
    if let Some(browser) = old_browser {
        host::destroy_browser(&browser);
    }
    host::focus_ui(window);
    emit_tabs(window);
    Ok(())
}

/// Navigates the active tab of `window` to `input` (URL or search query).
pub fn navigate_active(window: WindowId, input: &str) -> Result<(), String> {
    touch_window(window);
    host::close_menu(window);
    host::close_findbar(window);
    host::close_bookmarks_panel(window);
    extensions::close_popup();
    let engine = REGISTRY
        .lock()
        .ok()
        .and_then(|guard| guard.as_ref().map(|reg| reg.settings.search_engine))
        .unwrap_or_default();
    let Some(url) = bam_core::url::normalize_input_with(input, engine) else {
        return Err("empty address".to_string());
    };

    if url == bam_core::url::NEWTAB_URL {
        return turn_active_into_page(window, bam_core::url::NEWTAB_URL, NEWTAB_TITLE);
    }
    if url == bam_core::url::DONATE_URL {
        return turn_active_into_page(window, bam_core::url::DONATE_URL, DONATE_TITLE);
    }

    let (existing, tab_id) = {
        let mut guard = REGISTRY.lock().map_err(|_| "tabs state poisoned")?;
        let reg = guard.as_mut().ok_or("tabs not initialized")?;
        let state = reg.window_mut(window).ok_or("window not found")?;
        state.overlay_visible = false;
        let active = state.active;
        let tab = state.tab_mut(active).ok_or("no active tab")?;
        tab.url = url.clone();
        tab.loading = true;
        tab.suspended = false;
        // The shield counter belongs to the current document.
        tab.blocked.store(0, Ordering::Relaxed);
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
            emit_tabs(window);
        }
        None => {
            host::create_content_browser(tab_id, &url);
            emit_tabs(window);
        }
    }
    Ok(())
}

// ── Tab operations ──────────────────────────────────────────────────────

pub fn new_tab(window: WindowId, url: Option<&str>) {
    touch_window(window);
    host::close_menu(window);
    host::close_findbar(window);
    host::close_bookmarks_panel(window);
    extensions::close_popup();
    let to_hide = {
        let Ok(mut guard) = REGISTRY.lock() else {
            return;
        };
        let Some(reg) = guard.as_mut() else {
            return;
        };
        let id = reg.fresh_tab_id();
        let Some(state) = reg.window_mut(window) else {
            return;
        };
        state.overlay_visible = false;
        let to_hide = state.visible_browsers();
        state.split = None;
        state.tabs.push(Tab::new_tab(id));
        state.active = id;
        to_hide
    };
    for (tab_id, browser) in to_hide {
        host::show_content_browser(window, tab_id, &browser, false);
    }
    host::focus_ui(window);
    emit_tabs(window);

    if let Some(url) = url {
        let _ = navigate_active(window, url);
    }
}

/// Switches `window` to `tab_id`. With a split view: activating the right
/// pane's tab swaps the panes; activating any other tab closes the split. A
/// sleeping tab gets its browser created here.
pub fn activate_tab(window: WindowId, tab_id: TabId) {
    touch_window(window);
    host::close_menu(window);
    host::close_findbar(window);
    host::close_bookmarks_panel(window);
    extensions::close_popup();
    enum Plan {
        Swapped {
            browsers: Vec<(TabId, Browser)>,
            missing: Option<(TabId, String)>,
        },
        Normal {
            hide: Vec<(TabId, Browser)>,
            show: Vec<(TabId, Browser)>,
            missing: Option<(TabId, String)>,
            none: bool,
        },
    }
    let plan = {
        let Ok(mut guard) = REGISTRY.lock() else {
            return;
        };
        let Some(reg) = guard.as_mut() else {
            return;
        };
        let Some(state) = reg.window_mut(window) else {
            return;
        };
        if state.active == tab_id {
            return;
        }
        state.overlay_visible = false;
        let old_active = state.active;
        if !state.tabs.iter().any(|t| t.id == tab_id) {
            return;
        }
        let now = Instant::now();
        match state.split {
            Some(s) if s.second == tab_id => {
                // Swap panes: the right pane's tab becomes the active (left)
                // one, the previous active tab moves to the right pane.
                state.active = tab_id;
                state.split = Some(SplitInfo {
                    second: old_active,
                    ratio: s.ratio,
                });
                if let Some(tab) = state.tab_mut(tab_id) {
                    tab.last_active = now;
                }
                // Right pane first, active last (focus).
                let mut browsers = Vec::new();
                for id in [old_active, tab_id] {
                    if let Some(tab) = state.tab(id) {
                        if let Some(browser) = &tab.browser {
                            browsers.push((id, browser.clone()));
                        }
                    }
                }
                let missing = state
                    .tab(tab_id)
                    .filter(|t| t.browser.is_none() && t.url != bam_core::url::NEWTAB_URL)
                    .map(|t| (t.id, t.url.clone()));
                if let Some(tab) = state.tab_mut(tab_id) {
                    if missing.is_some() {
                        tab.suspended = false;
                        tab.loading = true;
                    }
                }
                Plan::Swapped { browsers, missing }
            }
            _ => {
                let old_split_second = state.split.map(|s| s.second);
                let mut hide: Vec<(TabId, Browser)> = Vec::new();
                for id in [old_split_second, Some(old_active)].into_iter().flatten() {
                    if id == tab_id {
                        continue;
                    }
                    if let Some(browser) = state.tab(id).and_then(|t| t.browser.clone()) {
                        hide.push((id, browser));
                    }
                }
                state.split = None;
                state.active = tab_id;
                if let Some(tab) = state.tab_mut(tab_id) {
                    tab.last_active = now;
                }
                let tab = state.tab(tab_id);
                let browser = tab.and_then(|t| t.browser.clone());
                let missing = tab
                    .filter(|t| t.browser.is_none() && t.url != bam_core::url::NEWTAB_URL)
                    .map(|t| (t.id, t.url.clone()));
                if missing.is_some() {
                    if let Some(tab) = state.tab_mut(tab_id) {
                        tab.suspended = false;
                        tab.loading = true;
                    }
                }
                let none = browser.is_none() && missing.is_none();
                Plan::Normal {
                    hide,
                    show: browser.map(|b| vec![(tab_id, b)]).unwrap_or_default(),
                    missing,
                    none,
                }
            }
        }
    };

    match plan {
        Plan::Swapped { browsers, missing } => {
            for (tab, browser) in browsers {
                host::show_content_browser(window, tab, &browser, true);
            }
            if let Some((tab, url)) = missing {
                host::create_content_browser(tab, &url);
            }
            emit_tabs(window);
        }
        Plan::Normal {
            hide,
            show,
            missing,
            none,
        } => {
            for (tab, browser) in hide {
                host::show_content_browser(window, tab, &browser, false);
            }
            for (tab, browser) in show {
                host::show_content_browser(window, tab, &browser, true);
            }
            if let Some((tab, url)) = missing {
                host::create_content_browser(tab, &url);
            }
            if none {
                host::focus_ui(window);
                if resume_active_if_suspended(window) {
                    return;
                }
            }
            emit_tabs(window);
        }
    }
}

/// Closes `tab_id` in `window`. Closing the last tab leaves a fresh new-tab
/// page open. Closing a split pane removes the split: the remaining pane takes
/// the whole viewport (closing the active tab promotes the right pane's tab);
/// closing a background tab while a split is open keeps the split.
pub fn close_tab(window: WindowId, tab_id: TabId) {
    host::close_menu(window);
    host::close_findbar(window);
    host::close_bookmarks_panel(window);
    extensions::close_popup();
    struct Closed {
        destroyed: Option<Browser>,
        layout_touched: bool,
        show: Option<(TabId, Browser)>,
        missing: Option<(TabId, String)>,
    }
    let closed = {
        let Ok(mut guard) = REGISTRY.lock() else {
            return;
        };
        let Some(reg) = guard.as_mut() else {
            return;
        };
        let fresh_id = reg.fresh_tab_id();
        let Some(state) = reg.window_mut(window) else {
            return;
        };
        let Some(pos) = state.tabs.iter().position(|t| t.id == tab_id) else {
            return;
        };
        state.overlay_visible = false;
        let was_active = state.active == tab_id;
        let split_before = state.split;
        let mut promote: Option<TabId> = None;
        let mut cleared_by_second = false;
        if let Some(s) = split_before {
            if s.second == tab_id {
                // Right pane closed: the active tab expands to full width.
                state.split = None;
                cleared_by_second = true;
            } else if was_active {
                // Left pane closed: promote the right pane's tab.
                state.split = None;
                promote = Some(s.second);
            }
        }
        let removed = state.tabs.remove(pos);
        if let Some(second) = promote {
            if state.tabs.iter().any(|t| t.id == second) {
                state.active = second;
            } else {
                let index = pos.min(state.tabs.len().saturating_sub(1));
                state.active = state.tabs[index].id;
            }
        } else if state.tabs.is_empty() {
            state.tabs.push(Tab::new_tab(fresh_id));
            state.active = fresh_id;
        } else if was_active {
            let index = pos.min(state.tabs.len() - 1);
            state.active = state.tabs[index].id;
        }
        if let Some(tab) = state.tab_mut(state.active) {
            tab.last_active = Instant::now();
        }
        let layout_touched = was_active || cleared_by_second;
        let show = if layout_touched {
            state.active_browser().map(|b| (state.active, b))
        } else {
            None
        };
        let mut missing = None;
        if layout_touched && show.is_none() {
            if let Some(tab) = state.tab(state.active) {
                if tab.browser.is_none() && tab.url != bam_core::url::NEWTAB_URL {
                    missing = Some((tab.id, tab.url.clone()));
                }
            }
            if missing.is_some() {
                if let Some(tab) = state.tab_mut(state.active) {
                    tab.suspended = false;
                    tab.loading = true;
                }
            }
        }
        Closed {
            destroyed: removed.browser,
            layout_touched,
            show,
            missing,
        }
    };
    if let Some(browser) = closed.destroyed {
        host::destroy_browser(&browser);
    }
    if closed.layout_touched {
        match closed.show {
            Some((tab_id, browser)) => {
                host::show_content_browser(window, tab_id, &browser, true);
            }
            None => {
                host::focus_ui(window);
                if closed.missing.is_none() && resume_active_if_suspended(window) {
                    return;
                }
            }
        }
    }
    if let Some((tab, url)) = closed.missing {
        host::create_content_browser(tab, &url);
    }
    emit_tabs(window);
}

// ── Sleeping tabs (memory optimization) ─────────────────────────────────

fn idle_suspend_secs() -> u64 {
    if super::dev_hooks_enabled() {
        if let Some(secs) = std::env::var("BAM_TAB_IDLE_SECS")
            .ok()
            .and_then(|value| value.parse::<u64>().ok())
            .filter(|secs| *secs > 0)
        {
            return secs;
        }
    }
    TAB_IDLE_SUSPEND_SECS
}

/// Unloads content browsers of inactive tabs that have been idle for too
/// long or when too many live browsers exist (least recently used first).
/// Split panes are on screen and never unloaded. The tab stays in the strip
/// with its title and URL; activating it reloads the page.
pub fn suspend_idle_tabs() {
    let idle_limit = std::time::Duration::from_secs(idle_suspend_secs());
    let now = Instant::now();

    let (to_destroy, to_unregister, changed_windows) = {
        let Ok(mut guard) = REGISTRY.lock() else {
            return;
        };
        let Some(reg) = guard.as_mut() else {
            return;
        };
        let mut to_destroy = Vec::new();
        let mut to_unregister = Vec::new();
        let mut changed_windows = Vec::new();
        for state in &mut reg.windows {
            let active = state.active;
            let second = state.split.map(|s| s.second);
            let mut live = state.tabs.iter().filter(|t| t.browser.is_some()).count();

            let mut candidates: Vec<usize> = state
                .tabs
                .iter()
                .enumerate()
                .filter(|(_, t)| {
                    t.id != active
                        && Some(t.id) != second
                        && t.browser.is_some()
                        && !t.audible.load(Ordering::Relaxed)
                })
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

            for &index in &chosen {
                let tab = &mut state.tabs[index];
                if let Some(browser) = tab.browser.take() {
                    if let Some(id) = tab.browser_id.take() {
                        to_unregister.push(id);
                    }
                    tab.suspended = true;
                    tab.loading = false;
                    tab.can_go_back = false;
                    tab.can_go_forward = false;
                    to_destroy.push(browser);
                }
            }
            if !chosen.is_empty() {
                changed_windows.push(state.id);
            }
        }
        (to_destroy, to_unregister, changed_windows)
    };

    for id in to_unregister {
        unregister_blocked_counter(id);
        unregister_audible(id);
    }
    for browser in to_destroy {
        host::destroy_browser(&browser);
    }
    if !changed_windows.is_empty() {
        host::host_log("idle tabs suspended");
        for window in changed_windows {
            emit_tabs(window);
        }
    }
}

// ── Keyboard-driven helpers ─────────────────────────────────────────────

pub fn close_active(window: WindowId) {
    host::close_menu(window);
    host::close_findbar(window);
    let id = REGISTRY.lock().ok().and_then(|guard| {
        guard
            .as_ref()
            .and_then(|reg| reg.window(window).map(|s| s.active))
    });
    if let Some(id) = id {
        close_tab(window, id);
    }
}

pub fn reload_active(window: WindowId) {
    host::close_menu(window);
    let _ = history(window, |b| b.reload());
}

pub fn back_active(window: WindowId) {
    host::close_menu(window);
    let _ = history(window, |b| b.go_back());
}

pub fn forward_active(window: WindowId) {
    host::close_menu(window);
    let _ = history(window, |b| b.go_forward());
}

/// Moves the active tab `delta` positions in the strip, wrapping around.
pub fn cycle_tab(window: WindowId, delta: i32) {
    let target = {
        let Ok(guard) = REGISTRY.lock() else {
            return;
        };
        let Some(state) = guard.as_ref().and_then(|reg| reg.window(window)) else {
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
    activate_tab(window, target);
}

/// `Ctrl+1` .. `Ctrl+9`: `index` is 0-based; values past the end select the
/// last tab (so `Ctrl+9` jumps to the last tab, like Chrome).
pub fn activate_index(window: WindowId, index: i32) {
    let target = {
        let Ok(guard) = REGISTRY.lock() else {
            return;
        };
        let Some(state) = guard.as_ref().and_then(|reg| reg.window(window)) else {
            return;
        };
        if state.tabs.is_empty() {
            return;
        }
        let index = (index.max(0) as usize).min(state.tabs.len() - 1);
        state.tabs[index].id
    };
    activate_tab(window, target);
}

/// Focuses the UI of `window` and asks it to put the cursor into the omnibox.
pub fn focus_omnibox(window: WindowId) {
    host::close_menu(window);
    host::focus_ui(window);
    host::ui_eval(window, "window.__bamFocusOmnibox && window.__bamFocusOmnibox();");
}

fn window_control(window: WindowId, action: WindowAction) {
    let hwnd = window_hwnd(window);
    if hwnd == 0 {
        return;
    }
    match action {
        WindowAction::Minimize => window::minimize(hwnd),
        WindowAction::MaximizeToggle => window::toggle_maximize(hwnd),
        WindowAction::Close => host::on_close_requested(hwnd),
        WindowAction::DragStart => window::drag_window(hwnd),
    }
}

// ── Split view (Zen-style) ──────────────────────────────────────────────

fn clamp_ratio(ratio: u8) -> u8 {
    ratio.clamp(15, 85)
}

/// Splits `window` into two panes. `tab_id` is the tab dragged onto the
/// `side` half of `target_tab_id`: side `Right` puts the target on the left
/// (active) and the dragged tab on the right; side `Left` is the reverse.
pub fn split_tab(
    window: WindowId,
    tab_id: TabId,
    target_tab_id: TabId,
    side: SplitSide,
) -> Result<(), String> {
    touch_window(window);
    host::close_menu(window);
    host::close_findbar(window);
    let plan = {
        let mut guard = REGISTRY.lock().map_err(|_| "tabs state poisoned")?;
        let reg = guard.as_mut().ok_or("tabs not initialized")?;
        if tab_id == target_tab_id {
            return Err("split needs two different tabs".into());
        }
        let state = reg.window_mut(window).ok_or("window not found")?;
        if !state.tabs.iter().any(|t| t.id == tab_id)
            || !state.tabs.iter().any(|t| t.id == target_tab_id)
        {
            return Err("tab not found".into());
        }
        let (active, second) = match side {
            SplitSide::Left => (tab_id, target_tab_id),
            SplitSide::Right => (target_tab_id, tab_id),
        };
        // Hide a previous right-pane browser that is no longer part of the
        // split.
        let old_second = state
            .split
            .filter(|s| s.second != active && s.second != second)
            .and_then(|s| {
                state
                    .tab(s.second)
                    .and_then(|t| t.browser.clone())
                    .map(|b| (s.second, b))
            });
        state.active = active;
        state.split = Some(SplitInfo { second, ratio: 50 });
        let overlay = state.overlay_visible;
        let mut show_browsers = Vec::new();
        let mut to_create = Vec::new();
        for id in [second, active] {
            let Some(tab) = state.tab_mut(id) else {
                continue;
            };
            if let Some(browser) = tab.browser.clone() {
                show_browsers.push((id, browser));
            } else if tab.url != bam_core::url::NEWTAB_URL {
                tab.suspended = false;
                tab.loading = true;
                to_create.push((id, tab.url.clone()));
            }
        }
        (old_second, show_browsers, to_create, overlay)
    };
    if let Some((tab, browser)) = plan.0 {
        host::show_content_browser(window, tab, &browser, false);
    }
    if !plan.3 {
        for (tab, browser) in &plan.1 {
            host::show_content_browser(window, *tab, browser, true);
        }
    }
    for (tab, url) in plan.2 {
        host::create_content_browser(tab, &url);
    }
    emit_tabs(window);
    Ok(())
}

/// Closes the right pane of `window`; the active tab keeps the whole viewport.
pub fn unsplit(window: WindowId) {
    let plan = {
        let Ok(mut guard) = REGISTRY.lock() else {
            return;
        };
        let Some(reg) = guard.as_mut() else {
            return;
        };
        let Some(state) = reg.window_mut(window) else {
            return;
        };
        let Some(s) = state.split.take() else {
            return;
        };
        let second = state
            .tab(s.second)
            .and_then(|t| t.browser.clone())
            .map(|b| (s.second, b));
        let active = state
            .active_browser()
            .map(|b| (state.active, b));
        let overlay = state.overlay_visible;
        (second, active, overlay)
    };
    if let Some((tab, browser)) = plan.0 {
        host::show_content_browser(window, tab, &browser, false);
    }
    if !plan.2 {
        match plan.1 {
            Some((tab, browser)) => host::show_content_browser(window, tab, &browser, true),
            None => host::focus_ui(window),
        }
    }
    emit_tabs(window);
}

/// Removes one tab from the split of `window` (dropped back onto the tab
/// strip / "Remove from split"): the other tab keeps the whole viewport.
pub fn unsplit_tab(window: WindowId, tab_id: TabId) {
    struct Plan {
        hide: Option<(TabId, Browser)>,
        show: Option<(TabId, Browser)>,
        overlay: bool,
    }
    let plan = {
        let Ok(mut guard) = REGISTRY.lock() else {
            return;
        };
        let Some(reg) = guard.as_mut() else {
            return;
        };
        let Some(state) = reg.window_mut(window) else {
            return;
        };
        let Some(s) = state.split else {
            return;
        };
        if s.second == tab_id {
            // Right pane leaves the split; active tab expands to full width.
            state.split = None;
            let hide = state
                .tab(s.second)
                .and_then(|t| t.browser.clone())
                .map(|b| (s.second, b));
            let show = state.active_browser().map(|b| (state.active, b));
            Plan {
                hide,
                show,
                overlay: state.overlay_visible,
            }
        } else if state.active == tab_id {
            // Left pane leaves the split; the right tab becomes active.
            state.split = None;
            state.active = s.second;
            if let Some(tab) = state.tab_mut(s.second) {
                tab.last_active = Instant::now();
            }
            let show = state
                .tab(s.second)
                .and_then(|t| t.browser.clone())
                .map(|b| (s.second, b));
            Plan {
                hide: None,
                show,
                overlay: state.overlay_visible,
            }
        } else {
            return;
        }
    };
    if let Some((tab, browser)) = plan.hide {
        host::show_content_browser(window, tab, &browser, false);
    }
    if !plan.overlay {
        match plan.show {
            Some((tab, browser)) => host::show_content_browser(window, tab, &browser, true),
            None => host::focus_ui(window),
        }
    }
    emit_tabs(window);
}

/// Updates the split ratio of `window` (left pane percentage, clamped to
/// 15..=85) and re-lays out the content browsers. Does not emit a tab
/// snapshot: the UI tracks the ratio locally while dragging the separator.
pub fn set_split_ratio(window: WindowId, ratio: u8) {
    let ratio = clamp_ratio(ratio);
    {
        let Ok(mut guard) = REGISTRY.lock() else {
            return;
        };
        let Some(reg) = guard.as_mut() else {
            return;
        };
        let Some(state) = reg.window_mut(window) else {
            return;
        };
        let Some(split) = state.split.as_mut() else {
            return;
        };
        if split.ratio == ratio {
            return;
        }
        split.ratio = ratio;
    }
    host::apply_current_layout(window);
}

/// Reorders `tab_id` in the tab strip of `window`: insert it at `index` among
/// the remaining tabs.
pub fn move_tab(window: WindowId, tab_id: TabId, index: usize) {
    let mut changed = false;
    {
        let Ok(mut guard) = REGISTRY.lock() else {
            return;
        };
        let Some(reg) = guard.as_mut() else {
            return;
        };
        let Some(state) = reg.window_mut(window) else {
            return;
        };
        if let Some(pos) = state.tabs.iter().position(|t| t.id == tab_id) {
            let tab = state.tabs.remove(pos);
            let target = index.min(state.tabs.len());
            if target != pos {
                state.tabs.insert(target, tab);
                changed = true;
            } else {
                state.tabs.insert(pos, tab);
            }
        }
    }
    if changed {
        emit_tabs(window);
    }
}

// ── CEF callbacks (content browsers) ────────────────────────────────────

/// Called when a content browser has been created for `tab_id`.
pub fn attach_browser(tab_id: TabId, browser: Browser) {
    let outcome = {
        let Ok(mut guard) = REGISTRY.lock() else {
            return;
        };
        let Some(reg) = guard.as_mut() else {
            return;
        };
        let window_of_tab = reg
            .windows
            .iter()
            .position(|w| w.tabs.iter().any(|t| t.id == tab_id));
        match window_of_tab {
            Some(wi) => {
                let state = &mut reg.windows[wi];
                let window = state.id;
                let visible;
                match state.tabs.iter_mut().find(|t| t.id == tab_id) {
                    Some(tab) => {
                        tab.browser_id = Some(browser.identifier());
                        tab.browser = Some(browser.clone());
                        tab.suspended = false;
                        tab.blocked.store(0, Ordering::Relaxed);
                        tab.audible.store(false, Ordering::Relaxed);
                        tab.last_active = Instant::now();
                        let counter = tab.blocked.clone();
                        let audible = tab.audible.clone();
                        visible = !state.overlay_visible && state.is_visible(tab_id);
                        Some((window, visible, counter, audible))
                    }
                    None => return,
                }
            }
            None => None,
        }
    };

    match outcome {
        Some((window, visible, counter, audible)) => {
            register_blocked_counter(browser.identifier(), window, counter);
            register_audible(browser.identifier(), audible);
            host::show_content_browser(window, tab_id, &browser, visible);
            emit_tabs(window);
        }
        None => {
            // The tab/window was closed while its browser was still starting.
            host::destroy_browser(&browser);
        }
    }
}

/// Called when a content browser is about to be destroyed.
pub fn detach_browser(tab_id: TabId, browser: &mut Browser) {
    let id = browser.identifier();
    unregister_blocked_counter(id);
    unregister_audible(id);
    let outcome = {
        let Ok(mut guard) = REGISTRY.lock() else {
            return;
        };
        let Some(reg) = guard.as_mut() else {
            return;
        };
        let mut found = None;
        for state in &mut reg.windows {
            if let Some(tab) = state.tabs.iter_mut().find(|t| t.id == tab_id) {
                if tab.browser_id == Some(id) {
                    tab.browser_id = None;
                    tab.browser = None;
                    let visible = !state.overlay_visible && state.is_visible(tab_id);
                    found = Some((state.id, visible));
                }
                break;
            }
        }
        found
    };
    if let Some((window, visible)) = outcome {
        if visible {
            // The page on screen went away (crash / external destroy).
            host::focus_ui(window);
            emit_tabs(window);
        }
    }
}

pub fn on_title_change(browser: &Browser, title: &str) {
    let id = browser.identifier();
    let visited = {
        let Ok(mut guard) = REGISTRY.lock() else {
            return;
        };
        let Some(reg) = guard.as_mut() else {
            return;
        };
        let Some((window, index)) = reg.find_browser(id) else {
            return;
        };
        let url = {
            let state = reg.window_mut(window).expect("window of found tab");
            let tab = &mut state.tabs[index];
            if tab.title == title {
                return;
            }
            tab.title = title.to_string();
            tab.url.clone()
        };
        (window, url)
    };
    let (window, url) = visited;
    emit_tabs(window);
    // History records the final page title of every web page visit.
    super::library::record_visit(&url, title);
}

pub fn on_address_change(browser: &Browser, url: &str) {
    let id = browser.identifier();
    let changed = {
        let Ok(mut guard) = REGISTRY.lock() else {
            return;
        };
        let Some(reg) = guard.as_mut() else {
            return;
        };
        let Some((window, index)) = reg.find_browser(id) else {
            return;
        };
        let state = reg.window_mut(window).expect("window of found tab");
        let tab = &mut state.tabs[index];
        if tab.url == url {
            return;
        }
        tab.url = url.to_string();
        window
    };
    emit_tabs(changed);
}

pub fn on_loading_state_change(
    browser: &Browser,
    loading: bool,
    can_go_back: bool,
    can_go_forward: bool,
) {
    let id = browser.identifier();
    let changed = {
        let Ok(mut guard) = REGISTRY.lock() else {
            return;
        };
        let Some(reg) = guard.as_mut() else {
            return;
        };
        let Some((window, index)) = reg.find_browser(id) else {
            return;
        };
        let state = reg.window_mut(window).expect("window of found tab");
        let tab = &mut state.tabs[index];
        if tab.loading == loading
            && tab.can_go_back == can_go_back
            && tab.can_go_forward == can_go_forward
        {
            return;
        }
        if loading && !tab.loading {
            // A new main-frame document started loading: the shield counter
            // belongs to the page, so it starts from zero.
            tab.blocked.store(0, Ordering::Relaxed);
        }
        tab.loading = loading;
        tab.can_go_back = can_go_back;
        tab.can_go_forward = can_go_forward;
        window
    };
    emit_tabs(changed);
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imported_settings_strip_scriptlet_rules() {
        let mut settings = Settings::default();
        settings.custom_filters = [
            "||ads.example^",
            "example.com##.banner",
            "example.com##+js(set-constant, adsEnabled, false)",
            "example.com#%#window.evil = 1",
            "#@#example.com##.allowed-exception",
        ]
        .join("\n");
        let clean = sanitize_imported_settings(settings);
        assert!(clean.custom_filters.contains("||ads.example^"));
        assert!(clean.custom_filters.contains("example.com##.banner"));
        assert!(!clean.custom_filters.contains("+js("));
        assert!(!clean.custom_filters.contains("#%#"));
    }

    #[test]
    fn custom_list_urls_must_be_https_or_loopback() {
        assert!(custom_list_url_allowed("https://filters.example.org/list.txt"));
        assert!(custom_list_url_allowed("http://127.0.0.1:8080/list.txt"));
        assert!(custom_list_url_allowed("http://localhost/list.txt"));
        assert!(custom_list_url_allowed("http://[::1]:8080/list.txt"));
        assert!(!custom_list_url_allowed("http://filters.example.org/list.txt"));
        assert!(!custom_list_url_allowed("file:///C:/filters.txt"));
        assert!(custom_list_url_allowed("https://127.0.0.1/list.txt"));
        assert!(custom_list_url_allowed("https://localhost/list.txt"));
        assert!(custom_list_url_allowed("https://[::1]/list.txt"));
        assert!(!custom_list_url_allowed("https://192.168.1.1/list.txt"));
        assert!(!custom_list_url_allowed("https://10.0.0.5/list.txt"));
    }

    #[test]
    fn restored_tab_urls_are_limited_to_web_and_newtab() {
        assert!(allowed_restored_url("https://example.com/a"));
        assert!(allowed_restored_url("http://example.com/"));
        assert!(allowed_restored_url(bam_core::url::NEWTAB_URL));
        assert!(!allowed_restored_url("file:///C:/Windows/win.ini"));
        assert!(!allowed_restored_url("javascript:alert(1)"));
        assert!(!allowed_restored_url("data:text/html,x"));
        assert!(!allowed_restored_url("bam://evil"));
    }
}
