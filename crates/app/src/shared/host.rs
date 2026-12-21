//! Browser-process host: CEF application hooks, browser registry, and the
//! glue between CEF callbacks, the native window and the tab model.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use cef::wrapper::message_router::{
    MessageRouterConfig, MessageRouterRendererSide, MessageRouterRendererSideHandlerCallbacks,
    RendererSideRouter,
};
use cef::*;
use bun_ipc::TabId;

use super::tabs::WindowId;
use super::{adblock, bridge, extensions, findbar, tabs, tor, ui_server, window};

/// The rest of the host passes native window handles as `isize`; CEF has its
/// own handle types per platform, converted here.
#[cfg(target_os = "windows")]
pub(super) fn cef_window(raw: isize) -> sys::HWND {
    sys::HWND(raw as *mut _)
}

#[cfg(target_os = "windows")]
pub(super) fn raw_window(handle: sys::HWND) -> isize {
    handle.0 as isize
}

#[cfg(not(target_os = "windows"))]
pub(super) fn cef_window(raw: isize) -> sys::cef_window_handle_t {
    raw as _
}

#[cfg(not(target_os = "windows"))]
pub(super) fn raw_window(handle: sys::cef_window_handle_t) -> isize {
    handle as _
}

/// Browsers hosted by all windows. All CEF callbacks in the browser process
/// run on the UI thread, so the mutex is effectively uncontended.
static BROWSERS: Mutex<Vec<Entry>> = Mutex::new(Vec::new());

/// True for `--ephemeral` / `--private` sessions (throw-away profile).
static EPHEMERAL: AtomicBool = AtomicBool::new(false);

/// Loopback HTTP server that serves the UI bundle. Kept alive for the whole
/// process lifetime.
static UI_SERVER: OnceLock<ui_server::UiServer> = OnceLock::new();

/// Path of the window icon (`bun.ico` in the UI bundle) used for every window.
static WINDOW_ICON: OnceLock<std::path::PathBuf> = OnceLock::new();

/// Requests the main message loop to stop (CEF loop on Windows, our X11 +
/// CEF pump loop on Linux).
fn quit_loop() {
    #[cfg(target_os = "windows")]
    {
        quit_message_loop();
    }
    #[cfg(not(target_os = "windows"))]
    {
        window::quit_main_loop();
    }
}

/// What a hosted browser is used for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Role {
    /// Full-window UI browser (sidebar, toolbar, panels) of a window.
    Ui(WindowId),
    /// Page content of a tab (tab ids are globally unique).
    Content(TabId),
    /// The "⋮" menu popup of a window (own small top-level window).
    Menu(WindowId),
    /// The find-in-page bar popup of a window (own small top-level window).
    FindBar(WindowId),
    /// The bookmarks popup of a window (own small top-level window).
    Bookmarks(WindowId),
    /// An extension action popup (own small top-level window). The `u64` is
    /// the extension id hash.
    ExtPopup(WindowId, u64),
    /// Hidden background page of an extension.
    ExtBackground(WindowId, u64),
}

/// State of an open "⋮" menu popup. `browser` is `None` until CEF reports
/// `on_after_created` for the popup browser.
struct MenuState {
    hwnd: isize,
    browser: Option<Browser>,
    browser_hwnd: isize,
    x: i32,
    y: i32,
    width: i32,
}

/// `(window, state)` pairs for open menu popups (at most one per window).
static MENUS: Mutex<Vec<(WindowId, MenuState)>> = Mutex::new(Vec::new());

const MENU_WIDTH_CSS: i32 = 300;
const MENU_HEIGHT_CSS: i32 = 320;

/// State of an open bookmarks popup window.
struct BookmarksPanelState {
    hwnd: isize,
    browser: Option<Browser>,
    browser_hwnd: isize,
    anchor: bun_ipc::MenuAnchor,
    /// True when the popup opens below its anchor (Top-layout toolbar button)
    /// instead of above it (bottom-left sidebar button).
    below: bool,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
}

/// `(window, state)` pairs for open bookmarks popups (at most one per window).
static BOOKMARK_PANELS: Mutex<Vec<(WindowId, BookmarksPanelState)>> = Mutex::new(Vec::new());

const BOOKMARKS_PANEL_WIDTH_CSS: i32 = 340;
const BOOKMARKS_PANEL_INITIAL_HEIGHT_CSS: i32 = 280;
const BOOKMARKS_PANEL_MAX_HEIGHT_CSS: i32 = 460;
const BOOKMARKS_PANEL_MIN_HEIGHT_CSS: i32 = 120;

struct Entry {
    role: Role,
    browser: Browser,
}

// ── CEF application object ──────────────────────────────────────────────

wrap_app! {
    pub struct BunApp;

    impl App {
        fn browser_process_handler(&self) -> Option<BrowserProcessHandler> {
            Some(BunBrowserProcessHandler::new())
        }

        fn render_process_handler(&self) -> Option<RenderProcessHandler> {
            Some(BunRenderProcessHandler::new())
        }

        fn on_before_command_line_processing(
            &self,
            process_type: Option<&CefString>,
            command_line: Option<&mut CommandLine>,
        ) {
            // Browser process only; subprocesses inherit the switches.
            if process_type.is_some() {
                return;
            }
            let Some(cmd) = command_line else {
                return;
            };
            // Trim Chromium's own background chatter: no phone-home, no
            // component downloads, no pings/crash reports, no sync, and none
            // of the server-backed features a minimal browser does not use.
            for name in [
                "disable-background-networking",
                "disable-component-update",
                "disable-domain-reliability",
                "no-pings",
                "disable-breakpad",
                "disable-sync",
            ] {
                cmd.append_switch(Some(&CefString::from(name)));
            }
            // One renderer process per site instead of per tab: tabs of the
            // same site share a renderer (~35 MB private each saved). Trade-off:
            // a crashed renderer takes its same-site tabs down with it, and
            // same-site tabs are not isolated from each other. That is the same
            // model Chrome uses on Android and for memory-constrained devices.
            cmd.append_switch(Some(&CefString::from("process-per-site")));
            // SpareRendererForSitePerProcess: Chromium pre-spawns a spare
            // renderer (~30 MB) for faster navigations; we would rather not
            // pay that on every window.
            cmd.append_switch_with_value(
                Some(&CefString::from("disable-features")),
                Some(&CefString::from(
                    "Translate,MediaRouter,OptimizationHints,\
                     AutofillServerCommunication,InterestFeedContentSuggestions,\
                     SpareRendererForSitePerProcess,NetworkPrediction,\
                     PreconnectToSearch,PreconnectToSearchWithProxy,UseDnsHttpsSvcb",
                )),
            );
            // Network privacy: all browser traffic goes through Bun's local
            // SOCKS5 router (DoH resolution, no UDP bypass).
            if let Some((socks_port, _)) = super::net_router::ports() {
                let proxy = format!("socks5://127.0.0.1:{socks_port}");
                cmd.append_switch_with_value(
                    Some(&CefString::from("proxy-server")),
                    Some(&CefString::from(proxy.as_str())),
                );
                cmd.append_switch_with_value(
                    Some(&CefString::from("proxy-bypass-list")),
                    Some(&CefString::from("localhost;127.0.0.1;[::1]")),
                );
            }
            cmd.append_switch(Some(&CefString::from("disable-quic")));
            cmd.append_switch(Some(&CefString::from("dns-prefetch-disable")));
            // Privacy (M3): keep WebRTC from leaking local/public IPs over
            // non-proxied UDP (only relay/proxied candidates may be used).
            cmd.append_switch_with_value(
                Some(&CefString::from("webrtc-ip-handling-policy")),
                Some(&CefString::from("disable_non_proxied_udp")),
            );
        }
    }
}

wrap_browser_process_handler! {
    struct BunBrowserProcessHandler;

    impl BrowserProcessHandler {
        // Chromium copies only a whitelist of switches from the browser command
        // line to child processes, and the WebRTC IP handling policy is read
        // from the renderer's command line. Append it explicitly so
        // `disable_non_proxied_udp` actually reaches the renderer (otherwise
        // RTCPeerConnection still gathers host/srflx candidates with the real
        // local and public IPs).
        fn on_before_child_process_launch(&self, command_line: Option<&mut CommandLine>) {
            if let Some(cmd) = command_line {
                cmd.append_switch_with_value(
                    Some(&CefString::from("webrtc-ip-handling-policy")),
                    Some(&CefString::from("disable_non_proxied_udp")),
                );
                if let Some((socks_port, _)) = super::net_router::ports() {
                    let proxy = format!("socks5://127.0.0.1:{socks_port}");
                    cmd.append_switch_with_value(
                        Some(&CefString::from("proxy-server")),
                        Some(&CefString::from(proxy.as_str())),
                    );
                    cmd.append_switch_with_value(
                        Some(&CefString::from("proxy-bypass-list")),
                        Some(&CefString::from("localhost;127.0.0.1;[::1]")),
                    );
                }
                cmd.append_switch(Some(&CefString::from("disable-quic")));
                cmd.append_switch(Some(&CefString::from("dns-prefetch-disable")));
            }
        }

        fn on_context_initialized(&self) {
            on_context_initialized();
        }
    }
}

fn on_context_initialized() {
    let cmd = command_line_get_global().expect("global command line");

    window::enable_dpi_awareness();
    tor::mark_ui_ready();
    bridge::init_router();
    extensions::init();
    // Filter lists are parsed on a background thread; requests pass through
    // until the engine reports ready in host.log. The saved Shield
    // configuration (disabled lists, "My filters") is read up front.
    let initial_settings =
        bun_core::settings::Settings::load(&bun_core::ProfilePaths::active().settings_file());
    adblock::init(
        super::resolve_lists_dir(&cmd),
        adblock::ShieldLists {
            disabled: initial_settings.disabled_lists.clone(),
            custom_filters: initial_settings.custom_filters.clone(),
            extra_lists: super::tabs::shield_custom_list_texts(&initial_settings),
        },
    );

    // Session restore: skipped when `--url=` asks for an explicit start page.
    let start_url = super::start_url(&cmd);
    let session = if start_url.is_none() {
        bun_core::session::Session::load(&tabs::session_file())
    } else {
        None
    };

    let ui_dir = super::resolve_ui_dir(&cmd);
    let _ = WINDOW_ICON.set(ui_dir.join("bun.ico"));
    let ui_url = match ui_server::start(ui_dir) {
        Ok(server) => {
            let url = server.base_url.clone();
            let _ = UI_SERVER.set(server);
            url
        }
        Err(err) => {
            host_log(&format!("cannot start UI server: {err}"));
            quit_loop();
            return;
        }
    };
    host_log(&format!(
        "ui server: {}",
        ui_url.split("/s/").next().unwrap_or("loopback")
    ));

    let boots = tabs::init(start_url, session);
    let show_welcome = !boots.is_empty() && super::welcome::pending();
    for (index, boot) in boots.into_iter().enumerate() {
        let first = index == 0;
        let welcome = first && show_welcome;
        match boot_window(boot, first, welcome) {
            Ok(()) => {
                if welcome {
                    super::welcome::mark_shown();
                    host_log("welcome screen shown (marked in HKCU\\Software\\Bun)");
                }
            }
            Err(err) => {
                host_log(&format!("cannot create browser window: {err}"));
                if first {
                    quit_loop();
                    return;
                }
            }
        }
    }

    // Periodic memory housekeeping: unload idle / excess content browsers.
    let mut ticker = SuspendTicker::new();
    post_delayed_task(ThreadId::UI, Some(&mut ticker), ticker_interval_ms());

    host_log("context initialized");
}

/// Creates the native window and its UI browser for a registry window (booted
/// from the saved session or freshly created with `tabs::create_window`).
fn boot_window(boot: tabs::WindowBoot, log_bounds: bool, welcome: bool) -> Result<(), String> {
    let mut ui_url = UI_SERVER
        .get()
        .map(|server| server.base_url.clone())
        .ok_or("ui server not running")?;
    let lang = tabs::language_preference();
    ui_url.push_str(&format!("?lang={lang}"));
    if welcome {
        ui_url.push_str("&welcome=1");
    }
    let width = 1280;
    let height = 800;
    let hwnd = window::create_main_window(bun_core::APP_NAME, width, height, boot.placement)?;
    tabs::attach_window(boot.id, hwnd);
    if let Some(icon) = WINDOW_ICON.get() {
        window::set_window_icon(hwnd, icon);
    }
    let (client_w, client_h) = window::client_size(hwnd);
    if log_bounds {
        host_log(&format!(
            "ui browser bounds: {client_w}x{client_h} (dpi scale {})",
            window::dpi_scale(hwnd)
        ));
    }
    let bounds = Rect {
        x: 0,
        y: 0,
        width: client_w,
        height: client_h,
    };

    // Alloy (chrome-less) runtime style gives us plain native child windows
    // with no Chromium-owned frame, toolbar or menus. The UI browser is
    // created first and covers the whole client area; content browsers are
    // created later and therefore sit above it inside `Layout::content`.
    let window_info = WindowInfo {
        runtime_style: RuntimeStyle::ALLOY,
        ..Default::default()
    }
    .set_as_child(cef_window(hwnd), &bounds);

    let browser_settings = BrowserSettings::default();
    let url = CefString::from(ui_url.as_str());
    let mut client = BunClient::new(Role::Ui(boot.id));
    browser_host_create_browser(
        Some(&window_info),
        Some(&mut client),
        Some(&url),
        Some(&browser_settings),
        None,
        None,
    );

    window::show_main_window(hwnd);
    if boot.maximized {
        window::show_main_window_maximized(hwnd);
    }
    Ok(())
}

/// Opens a new browser window with a fresh new-tab page (Ctrl+N / menu).
pub fn open_window() -> Option<WindowId> {
    let (id, _tab) = tabs::create_window()?;
    // Cascade the new window from the currently active one.
    let base_hwnd = active_hwnd();
    let placement = if base_hwnd != 0 {
        let (x, y, w, h) = window::window_rect(base_hwnd);
        window::sanitize_bounds(x + 32, y + 32, w, h).or(Some((x, y, w, h)))
    } else {
        None
    };
    let boot = tabs::WindowBoot {
        id,
        placement,
        maximized: false,
    };
    if let Err(err) = boot_window(boot, false, false) {
        host_log(&format!("new window failed: {err}"));
        tabs::remove_window(id);
        return None;
    }
    host_log(&format!("new window opened (id={id})"));
    Some(id)
}

fn ticker_interval_ms() -> i64 {
    // Tests shorten the idle timeout with BUN_TAB_IDLE_SECS; poll faster too.
    if super::dev_hooks_enabled() && std::env::var_os("BUN_TAB_IDLE_SECS").is_some() {
        2_000
    } else {
        30_000
    }
}

// ── Renderer-side message router ────────────────────────────────────────

static RENDERER_ROUTER: OnceLock<Arc<RendererSideRouter>> = OnceLock::new();

fn renderer_router() -> &'static Arc<RendererSideRouter> {
    RENDERER_ROUTER.get_or_init(|| {
        <RendererSideRouter as MessageRouterRendererSide>::new(MessageRouterConfig::default())
    })
}

wrap_render_process_handler! {
    struct BunRenderProcessHandler;

    impl RenderProcessHandler {
        fn on_context_created(
            &self,
            browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            context: Option<&mut V8Context>,
        ) {
            renderer_router().on_context_created(browser.cloned(), frame.cloned(), context.cloned());
        }

        fn on_context_released(
            &self,
            browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            context: Option<&mut V8Context>,
        ) {
            renderer_router().on_context_released(browser.cloned(), frame.cloned(), context.cloned());
        }

        fn on_process_message_received(
            &self,
            browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            source_process: ProcessId,
            message: Option<&mut ProcessMessage>,
        ) -> i32 {
            renderer_router().on_process_message_received(
                browser.cloned(),
                frame.cloned(),
                Some(source_process),
                message.cloned(),
            ) as i32
        }
    }
}

// ── Browser client & handlers ───────────────────────────────────────────

wrap_client! {
    pub(super) struct BunClient {
        role: Role,
    }

    impl Client {
        fn display_handler(&self) -> Option<DisplayHandler> {
            Some(BunDisplayHandler::new())
        }

        fn life_span_handler(&self) -> Option<LifeSpanHandler> {
            Some(BunLifeSpanHandler::new(self.role))
        }

        fn load_handler(&self) -> Option<LoadHandler> {
            Some(BunLoadHandler::new())
        }

        fn request_handler(&self) -> Option<RequestHandler> {
            Some(BunRequestHandler::new())
        }

        fn keyboard_handler(&self) -> Option<KeyboardHandler> {
            Some(BunKeyboardHandler::new())
        }

        fn permission_handler(&self) -> Option<PermissionHandler> {
            Some(BunPermissionHandler::new())
        }

        fn download_handler(&self) -> Option<DownloadHandler> {
            Some(BunDownloadHandler::new())
        }

        fn find_handler(&self) -> Option<FindHandler> {
            Some(BunFindHandler::new())
        }

        fn on_process_message_received(
            &self,
            browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            source_process: ProcessId,
            message: Option<&mut ProcessMessage>,
        ) -> i32 {
            bridge::router_on_process_message(
                browser.cloned(),
                frame.cloned(),
                source_process,
                message.cloned(),
            ) as i32
        }
    }
}

wrap_find_handler! {
    struct BunFindHandler;

    impl FindHandler {
        fn on_find_result(
            &self,
            browser: Option<&mut Browser>,
            _identifier: i32,
            count: i32,
            _selection_rect: Option<&Rect>,
            active_match_ordinal: i32,
            final_update: i32,
        ) {
            let Some(browser) = browser else {
                return;
            };
            let Some(window) = window_of_browser(browser.identifier()) else {
                return;
            };
            findbar::on_find_result(window, count, active_match_ordinal, final_update != 0);
        }
    }
}

wrap_display_handler! {
    struct BunDisplayHandler;

    impl DisplayHandler {
        fn on_title_change(&self, browser: Option<&mut Browser>, title: Option<&CefString>) {
            let (Some(browser), Some(title)) = (browser, title) else {
                return;
            };
            tabs::on_title_change(browser, &title.to_string());
        }

        fn on_address_change(
            &self,
            browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            url: Option<&CefString>,
        ) {
            let (Some(browser), Some(frame), Some(url)) = (browser, frame, url) else {
                return;
            };
            if frame.is_main() != 0 {
                tabs::on_address_change(browser, &url.to_string());
            }
        }
    }
}

wrap_load_handler! {
    struct BunLoadHandler;

    impl LoadHandler {
        fn on_loading_state_change(
            &self,
            browser: Option<&mut Browser>,
            is_loading: i32,
            can_go_back: i32,
            can_go_forward: i32,
        ) {
            let Some(browser) = browser else {
                return;
            };
            tabs::on_loading_state_change(
                browser,
                is_loading != 0,
                can_go_back != 0,
                can_go_forward != 0,
            );
        }

        fn on_load_end(
            &self,
            browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            _http_status_code: i32,
        ) {
            // Cosmetic filtering: hide elements matched by list selectors.
            // Injected once per main-frame document when loading finished.
            let (Some(browser), Some(frame)) = (browser, frame) else {
                return;
            };
            // The browser's own UI surfaces (main UI, menu, find bar)
            // are never filtered.
            if trusted_window(browser.identifier()).is_some() {
                return;
            }
            if frame.is_main() == 0 {
                return;
            }
            let page_url = CefString::from(&frame.url()).to_string();
            // A lazily-started background browser finished loading its
            // scripts: flush messages queued while it was starting.
            if let Some((ext_id, false)) = ext_browser_info(browser.identifier()) {
                extensions::on_background_ready(&ext_id);
            }
            // Extension pages and popups served by our loopback server never
            // get content scripts or shield filtering.
            if is_internal_url(&page_url) {
                return;
            }
            // Report the page's declared favicon URL so bookmarking can cache
            // the site icon locally (no third-party favicon service).
            let icon_probe = "(function(){try{var ls=document.querySelectorAll('link[rel~=\"icon\"],link[rel=\"apple-touch-icon\"]');var href='';for(var i=0;i<ls.length;i++){if(ls[i].href){href=ls[i].href;break;}}if(href&&window.cefQuery){window.cefQuery({request:JSON.stringify({type:'pageIcon',icon:href}),onSuccess:function(){},onFailure:function(){}});}}catch(e){}})();";
            let icon_code = CefString::from(icon_probe);
            frame.execute_java_script(Some(&icon_code), None, 0);
            // Track whether this page is playing audio/video so idle tabs that
            // are producing sound are never unloaded. Same-origin iframes are
            // inspected too; cross-origin iframes cannot be reached from here.
            let audible_probe = r#"(function(){
  if (window.__bunAudibleProbe) return;
  window.__bunAudibleProbe = true;
  function playing(doc) {
    try {
      var els = doc.querySelectorAll('audio,video');
      for (var i = 0; i < els.length; i++) {
        var e = els[i];
        if (!e.paused && !e.ended && e.readyState >= 2) return true;
      }
      var frames = doc.querySelectorAll('iframe,frame');
      for (var j = 0; j < frames.length; j++) {
        var d = null;
        try { d = frames[j].contentDocument; } catch (e) {}
        if (d && playing(d)) return true;
      }
    } catch (e) {}
    return false;
  }
  var last = null;
  function report() {
    var now = playing(document);
    if (now === last) return;
    last = now;
    try {
      if (typeof window.cefQuery === 'function') {
        window.cefQuery({request: JSON.stringify({type:'audible', audible: now}), onSuccess: function(){}, onFailure: function(){}});
      }
    } catch (e) {}
  }
  try {
    document.addEventListener('play', report, true);
    document.addEventListener('pause', report, true);
    document.addEventListener('ended', report, true);
  } catch (e) {}
  report();
  setInterval(report, 1000);
})();"#;
            let audible_code = CefString::from(audible_probe);
            frame.execute_java_script(Some(&audible_code), None, 0);
            // Extensions: matching content scripts and the Chrome Web Store
            // "Install in Bun" helper.
            extensions::inject_for_page(browser.identifier(), frame, &page_url);
            if !tabs::shield_active_for_url(&page_url) {
                return;
            }
            // Scriptlets (`##+js(...)` rules) first, then the cosmetic
            // bootstrap: it reports the page's classes/ids to the browser
            // process (CosmeticHandler) and applies the returned CSS +
            // procedural filters.
            let scriptlets = adblock::page_scriptlets(&page_url);
            if !scriptlets.is_empty() {
                let code = CefString::from(scriptlets.as_str());
                frame.execute_java_script(Some(&code), None, 0);
            }
            let code = CefString::from(adblock::cosmetic_bootstrap_script());
            frame.execute_java_script(Some(&code), None, 0);
        }
    }
}

wrap_request_handler! {
    struct BunRequestHandler;

    impl RequestHandler {
        fn on_before_browse(
            &self,
            browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            request: Option<&mut Request>,
            _user_gesture: i32,
            _is_redirect: i32,
        ) -> i32 {
            let browser_id = browser.as_ref().map(|b| b.identifier());
            let target_url = request
                .as_ref()
                .map(|req| CefString::from(&req.url()).to_string());
            if let (Some(browser), Some(frame)) = (browser.cloned(), frame.cloned()) {
                bridge::router_on_before_browse(browser, frame);
            }
            if let (Some(id), Some(url)) = (browser_id, target_url) {
                if !extensions::allow_extension_navigation(id, &url) {
                    host_log(&format!(
                        "blocked external navigation from extension browser: {url}"
                    ));
                    return 1;
                }
            }
            0
        }

        fn resource_request_handler(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            _request: Option<&mut Request>,
            _is_navigation: i32,
            _is_download: i32,
            _request_initiator: Option<&CefString>,
            _disable_default_handling: Option<&mut i32>,
        ) -> Option<ResourceRequestHandler> {
            // Network-level ad/tracker blocking (see `BunResourceRequestHandler`).
            Some(BunResourceRequestHandler::new())
        }
    }
}

wrap_resource_request_handler! {
    struct BunResourceRequestHandler;

    impl ResourceRequestHandler {
        fn cookie_access_filter(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            _request: Option<&mut Request>,
        ) -> Option<CookieAccessFilter> {
            Some(BunCookieFilter::new())
        }

        // Runs on CEF's IO thread, before the request is sent.
        fn on_before_resource_load(
            &self,
            browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            request: Option<&mut Request>,
            _callback: Option<&mut Callback>,
        ) -> ReturnValue {
            let (Some(browser), Some(frame), Some(request)) = (browser, frame, request) else {
                return ReturnValue::CONTINUE;
            };
            // Never filter the browser's own UI bundle.
            if trusted_window(browser.identifier()).is_some() {
                return ReturnValue::CONTINUE;
            }
            // Privacy: opt-out signals (Global Privacy Control + legacy DNT).
            if tabs::send_dnt() {
                request.set_header_by_name(
                    Some(&CefString::from("DNT")),
                    Some(&CefString::from("1")),
                    1,
                );
                request.set_header_by_name(
                    Some(&CefString::from("Sec-GPC")),
                    Some(&CefString::from("1")),
                    1,
                );
            }
            let resource_type = request.resource_type();
            // Never cancel top-level navigations: a typed URL should always
            // load (filter lists occasionally contain document rules).
            if resource_type == ResourceType::MAIN_FRAME {
                return ReturnValue::CONTINUE;
            }
            let url = CefString::from(&request.url()).to_string();
            let frame_url = CefString::from(&frame.url()).to_string();
            // For resources inside iframes CEF passes the subframe here; shield
            // site rules and `$domain=` matching belong to the top document.
            let page_url = if frame.is_main() != 0 {
                frame_url
            } else {
                browser
                    .main_frame()
                    .map(|f| CefString::from(&f.url()).to_string())
                    .unwrap_or(frame_url)
            };
            if !tabs::shield_active_for_url(&page_url)
                || is_internal_url(&page_url)
                || is_internal_url(&url)
            {
                return ReturnValue::CONTINUE;
            }
            match adblock::decide(&url, &page_url, resource_type) {
                adblock::Decision::Allow => ReturnValue::CONTINUE,
                adblock::Decision::Block => {
                    tabs::on_request_blocked(browser.identifier());
                    ReturnValue::CANCEL
                }
                adblock::Decision::Redirect(target) => {
                    request.set_url(Some(&CefString::from(target.as_str())));
                    tabs::on_request_blocked(browser.identifier());
                    ReturnValue::CONTINUE
                }
                adblock::Decision::Rewrite(target) => {
                    request.set_url(Some(&CefString::from(target.as_str())));
                    ReturnValue::CONTINUE
                }
            }
        }
    }
}

// Third-party cookie blocking: a cookie is only sent/saved when its site
// (registrable-domain approximation) matches the top-level document's site.
wrap_cookie_access_filter! {
    struct BunCookieFilter;

    impl CookieAccessFilter {
        fn can_send_cookie(
            &self,
            browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            request: Option<&mut Request>,
            cookie: Option<&Cookie>,
        ) -> i32 {
            cookie_decision(browser, frame, request, cookie)
        }

        fn can_save_cookie(
            &self,
            browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            request: Option<&mut Request>,
            _response: Option<&mut Response>,
            cookie: Option<&Cookie>,
        ) -> i32 {
            cookie_decision(browser, frame, request, cookie)
        }
    }
}

/// Shared decision for [`BunCookieFilter`]. Runs on the IO thread.
fn cookie_decision(
    browser: Option<&mut Browser>,
    frame: Option<&mut Frame>,
    request: Option<&mut Request>,
    cookie: Option<&Cookie>,
) -> i32 {
    if !tabs::block_third_party_cookies() {
        return 1;
    }
    let (Some(browser), Some(cookie)) = (browser, cookie) else {
        return 1;
    };
    // The browser's own UI bundle (loopback HTTP) needs its cookies/state.
    if trusted_window(browser.identifier()).is_some() {
        return 1;
    }
    // First-party site of this request:
    //  * top-level navigations: the URL being navigated to. The main frame's
    //    current URL still points at the *previous* document while a
    //    navigation is in flight, so comparing against it would wrongly block
    //    first-party cookies whenever the user moves to another site.
    //  * subresources / subframes: the URL of the top-level document.
    let is_main_frame_request = frame.map(|f| f.is_main() == 1).unwrap_or(false);
    let top_url = if is_main_frame_request {
        request.map(|req| CefString::from(&req.url()).to_string())
    } else {
        browser
            .main_frame()
            .map(|frame| CefString::from(&frame.url()).to_string())
    };
    // Requests without an HTTP(S) page context are left alone.
    let Some(top_url) = top_url else {
        return 1;
    };
    let Some(page_host) = bun_core::url::host_of(&top_url) else {
        return 1;
    };
    let cookie_domain = cookie
        .domain
        .to_string()
        .trim_start_matches('.')
        .to_ascii_lowercase();
    if cookie_domain.is_empty() {
        return 1;
    }
    let page_site = bun_core::url::site_key_from_host(&page_host);
    let cookie_site = bun_core::url::site_key_from_host(&cookie_domain);
    if page_site == cookie_site {
        1
    } else {
        0
    }
}

// Deny-by-default permissions: geolocation, notifications, camera/microphone,
// MIDI, etc. are refused without prompting; the denial is logged.
wrap_permission_handler! {
    struct BunPermissionHandler;

    impl PermissionHandler {
        fn on_request_media_access_permission(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            requesting_origin: Option<&CefString>,
            _requested_permissions: u32,
            callback: Option<&mut MediaAccessCallback>,
        ) -> i32 {
            if let Some(callback) = callback {
                callback.cancel();
            }
            host_log(&format!(
                "permission denied: media for {}",
                requesting_origin.map(|origin| origin.to_string()).unwrap_or_default()
            ));
            1
        }

        fn on_show_permission_prompt(
            &self,
            _browser: Option<&mut Browser>,
            _prompt_id: u64,
            requesting_origin: Option<&CefString>,
            _requested_permissions: u32,
            callback: Option<&mut PermissionPromptCallback>,
        ) -> i32 {
            if let Some(callback) = callback {
                callback.cont(PermissionRequestResult::DENY);
            }
            host_log(&format!(
                "permission denied for {}",
                requesting_origin.map(|origin| origin.to_string()).unwrap_or_default()
            ));
            1
        }
    }
}

// CEF event-flag bits (include/internal/cef_types.h): SHIFT = 2, CTRL = 4, ALT = 8.
const KEY_SHIFT: u32 = 0x2;
const KEY_CTRL: u32 = 0x4;
const KEY_ALT: u32 = 0x8;

// Native OS event type: MSG on Windows, XEvent on Linux.
#[cfg(target_os = "windows")]
type NativeOsEvent = sys::MSG;
#[cfg(target_os = "linux")]
type NativeOsEvent = sys::XEvent;

// Global browser shortcuts (work no matter which browser has focus).
wrap_keyboard_handler! {
    struct BunKeyboardHandler;

    impl KeyboardHandler {
        fn on_pre_key_event(
            &self,
            browser: Option<&mut Browser>,
            event: Option<&KeyEvent>,
            _os_event: Option<&mut NativeOsEvent>,
            _is_keyboard_shortcut: Option<&mut i32>,
        ) -> i32 {
            let Some(event) = event else {
                return 0;
            };
            if event.type_ != KeyEventType::KEYDOWN && event.type_ != KeyEventType::RAWKEYDOWN {
                return 0;
            }
            let ctrl = event.modifiers & KEY_CTRL != 0;
            let shift = event.modifiers & KEY_SHIFT != 0;
            let alt = event.modifiers & KEY_ALT != 0;
            let vk = event.windows_key_code;
            let browser_id = browser.as_ref().map(|b| b.identifier());
            let Some(window) = browser_id.and_then(window_of_browser) else {
                return 0;
            };
            let from_findbar = browser_id
                .map(|id| findbar::browser_id_of(window) == Some(id))
                .unwrap_or(false);
            if ctrl || alt {
                host_log(&format!(
                    "key: vk=0x{vk:02x} mods=0x{:x} type={}",
                    event.modifiers,
                    event.type_.get_raw()
                ));
            }

            // F11: toggle fullscreen (covers the monitor, chrome hidden).
            if vk == 0x7A && !ctrl && !alt && !shift {
                toggle_fullscreen(window);
                return 1;
            }
            // Esc leaves fullscreen.
            if vk == 0x1B
                && !ctrl
                && !alt
                && window::is_fullscreen(tabs::window_hwnd(window))
            {
                toggle_fullscreen(window);
                return 1;
            }
            // Esc inside the find bar closes it.
            if vk == 0x1B && !ctrl && !alt && from_findbar && findbar::is_open(window) {
                findbar::close(window);
                return 1;
            }
            // F3 / Shift+F3: next / previous match while the find bar is open.
            if vk == 0x72 && !ctrl && !alt && findbar::is_open(window) {
                findbar::next(window, if shift { -1 } else { 1 });
                return 1;
            }

            if ctrl && alt {
                return 0;
            }

            if ctrl {
                match vk {
                    0x4E => {
                        // Ctrl+N: new window
                        open_window();
                        return 1;
                    }
                    0x54 => {
                        // Ctrl+T
                        tabs::new_tab(window, None);
                        return 1;
                    }
                    0x57 => {
                        // Ctrl+W
                        tabs::close_active(window);
                        return 1;
                    }
                    0x4C => {
                        // Ctrl+L
                        tabs::focus_omnibox(window);
                        return 1;
                    }
                    0x52 => {
                        // Ctrl+R
                        tabs::reload_active(window);
                        return 1;
                    }
                    0xBC => {
                        // Ctrl+, : open Settings
                        let _ = tabs::open_settings(window, "general");
                        return 1;
                    }
                    0x42 => {
                        // Ctrl+B: toggle the bookmarks popup (the UI knows the
                        // current position of its corner/toolbar button).
                        ui_eval(
                            window,
                            "window.__bunToggleBookmarks && window.__bunToggleBookmarks();",
                        );
                        return 1;
                    }
                    0x48 => {
                        // Ctrl+H: history
                        let _ = tabs::open_page(window, "history");
                        return 1;
                    }
                    0x4A => {
                        // Ctrl+J: downloads
                        let _ = tabs::open_page(window, "downloads");
                        return 1;
                    }
                    0x46 => {
                        // Ctrl+F: find in page (opens / focuses the find bar)
                        findbar::toggle_or_open(window);
                        return 1;
                    }
                    0x45 if shift => {
                        // Ctrl+Shift+E: block an element on the page
                        start_element_picker(window);
                        return 1;
                    }
                    0x09 => {
                        // Ctrl+Tab / Ctrl+Shift+Tab
                        tabs::cycle_tab(window, if shift { -1 } else { 1 });
                        return 1;
                    }
                    _ => {}
                }
                // Ctrl+1 .. Ctrl+9
                if (0x31..=0x39).contains(&vk) {
                    tabs::activate_index(window, vk - 0x31);
                    return 1;
                }
            } else if alt && !shift {
                match vk {
                    0x25 => {
                        // Alt+Left: back
                        tabs::back_active(window);
                        return 1;
                    }
                    0x27 => {
                        // Alt+Right: forward
                        tabs::forward_active(window);
                        return 1;
                    }
                    _ => {}
                }
            } else if !ctrl && !shift && !alt && vk == 0x74 {
                // F5: reload
                tabs::reload_active(window);
                return 1;
            }
            0
        }
    }
}

wrap_life_span_handler! {
    struct BunLifeSpanHandler {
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
            0
        }

        fn on_before_close(&self, browser: Option<&mut Browser>) {
            if let Some(mut browser) = browser.cloned() {
                on_browser_closed(&mut browser);
            }
        }

        fn on_before_popup(
            &self,
            browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            _popup_id: i32,
            target_url: Option<&CefString>,
            _target_frame_name: Option<&CefString>,
            _target_disposition: WindowOpenDisposition,
            _user_gesture: i32,
            _popup_features: Option<&PopupFeatures>,
            _window_info: Option<&mut WindowInfo>,
            _client: Option<&mut Option<Client>>,
            _settings: Option<&mut BrowserSettings>,
            _extra_info: Option<&mut Option<DictionaryValue>>,
            _no_javascript_access: Option<&mut i32>,
        ) -> i32 {
            // target=_blank / window.open: open the URL in a new Bun tab of
            // the same window instead of letting CEF create a popup window.
            // Script-initiated popups without a user gesture are ignored.
            if _user_gesture == 0 {
                return 1;
            }
            if let Some(url) = target_url {
                let url = url.to_string();
                if bun_core::url::normalize_input(&url).is_some() {
                    let window = browser
                        .as_ref()
                        .map(|b| b.identifier())
                        .and_then(window_of_browser)
                        .unwrap_or_else(tabs::active_window);
                    tabs::new_tab(window, Some(&url));
                }
            }
            1
        }
    }
}

// ── Registry & lifecycle ────────────────────────────────────────────────

// Re-broadcasts the live network/DoH status on the CEF UI thread when the
// background resolver changes state (DoH active / fallback / error).
wrap_task! {
    struct EmitNetworkStateTask;

    impl Task {
        fn execute(&self) {
            tabs::emit_network_state();
        }
    }
}

pub fn schedule_network_state_emit() {
    let mut task = EmitNetworkStateTask::new();
    post_task(ThreadId::UI, Some(&mut task));
}

// Posted right after a UI browser is created so the initial state and the
// `--url=` target are handled outside of `on_after_created`.
wrap_task! {
    struct StartUrlTask {
        window: WindowId,
    }

    impl Task {
        fn execute(&self) {
            let window = self.window;
            // If the previous run imported a full snapshot, its cookies are
            // imported first (delete old jar, set cookies, flush) and only
            // then is the start URL / restored session opened.
            super::transfer::process_pending_cookies_then(move || tabs::open_start_url(window));
        }
    }
}

// Re-arms itself: unloads tabs that have been idle for too long.
wrap_task! {
    struct SuspendTicker;

    impl Task {
        fn execute(&self) {
            tabs::suspend_idle_tabs();
            let mut next = SuspendTicker::new();
            post_delayed_task(ThreadId::UI, Some(&mut next), ticker_interval_ms());
        }
    }
}

/// Window that owns `role` (content browsers resolve their window by tab id).
fn window_of_role(role: Role) -> Option<WindowId> {
    match role {
        Role::Ui(window)
        | Role::Menu(window)
        | Role::FindBar(window)
        | Role::Bookmarks(window)
        | Role::ExtPopup(window, _)
        | Role::ExtBackground(window, _) => Some(window),
        Role::Content(tab_id) => tabs::window_of_tab(tab_id),
    }
}

/// Window of the browser with CEF identifier `browser_id` (any role).
pub fn window_of_browser(browser_id: i32) -> Option<WindowId> {
    enum Owner {
        Window(WindowId),
        Tab(TabId),
    }
    let owner = {
        let browsers = BROWSERS.lock().ok()?;
        let entry = browsers
            .iter()
            .find(|entry| entry.browser.identifier() == browser_id)?;
        match entry.role {
            Role::Ui(window)
            | Role::Menu(window)
            | Role::FindBar(window)
            | Role::Bookmarks(window)
            | Role::ExtPopup(window, _)
            | Role::ExtBackground(window, _) => Owner::Window(window),
            Role::Content(tab_id) => Owner::Tab(tab_id),
        }
    };
    match owner {
        Owner::Window(window) => Some(window),
        Owner::Tab(tab_id) => tabs::window_of_tab(tab_id),
    }
}

/// Window whose own UI surface (main UI, menu popup, find bar) owns
/// `browser_id` — the only browsers allowed to drive the shell or receive
/// shell events. (Content browsers return `None`.)
pub fn trusted_window(browser_id: i32) -> Option<WindowId> {
    let browsers = BROWSERS.lock().ok()?;
    let entry = browsers
        .iter()
        .find(|entry| entry.browser.identifier() == browser_id)?;
    match entry.role {
        Role::Ui(window) | Role::Menu(window) | Role::FindBar(window) | Role::Bookmarks(window) => {
            Some(window)
        }
        Role::Content(_) | Role::ExtPopup(_, _) | Role::ExtBackground(_, _) => None,
    }
}

/// Whether `browser_id` is an extension action popup browser.
pub fn is_ext_popup_browser(browser_id: i32) -> bool {
    let Ok(browsers) = BROWSERS.lock() else {
        return false;
    };
    browsers.iter().any(|entry| {
        entry.browser.identifier() == browser_id && matches!(entry.role, Role::ExtPopup(_, _))
    })
}

/// Whether `browser_id` is a regular web-content browser (a tab).
pub fn is_content_browser(browser_id: i32) -> bool {
    let Ok(browsers) = BROWSERS.lock() else {
        return false;
    };
    browsers
        .iter()
        .any(|entry| entry.browser.identifier() == browser_id && matches!(entry.role, Role::Content(_)))
}

/// `(extension id, is_popup)` for an extension popup/background browser.
pub fn ext_browser_info(browser_id: i32) -> Option<(String, bool)> {
    let (hash, is_popup) = {
        let browsers = BROWSERS.lock().ok()?;
        let entry = browsers
            .iter()
            .find(|entry| entry.browser.identifier() == browser_id)?;
        match entry.role {
            Role::ExtPopup(_, hash) => (hash, true),
            Role::ExtBackground(_, hash) => (hash, false),
            _ => return None,
        }
    };
    extensions::ext_id_for_hash(hash).map(|ext_id| (ext_id, is_popup))
}

/// Whether `browser_id` is a content browser or an extension surface (popup
/// or hidden background page) — the browsers allowed to send `extRpc`.
pub fn is_ext_or_content_browser(browser_id: i32) -> bool {
    let Ok(browsers) = BROWSERS.lock() else {
        return false;
    };
    let Some(entry) = browsers
        .iter()
        .find(|entry| entry.browser.identifier() == browser_id)
    else {
        return false;
    };
    matches!(
        entry.role,
        Role::Content(_) | Role::ExtPopup(_, _) | Role::ExtBackground(_, _)
    )
}

/// Whether `id` belongs to one of the browser's own UI surfaces.
pub fn is_trusted_ui(id: i32) -> bool {
    trusted_window(id).is_some()
}

fn on_browser_created(role: Role, browser: Browser) {
    let total = match BROWSERS.lock() {
        Ok(mut browsers) => {
            browsers.push(Entry {
                role,
                browser: browser.clone(),
            });
            browsers.len()
        }
        Err(_) => 0,
    };
    host_log(&format!("browser created ({role:?}), total={total}"));

    // `on_after_created` can arrive after the window was shown/resized (CEF
    // creates browsers asynchronously), so re-apply the current layout to the
    // window's browsers before the new one is shown.
    if let Some(window) = window_of_role(role) {
        apply_current_layout(window);
    }

    match role {
        Role::Ui(window) => {
            if let Some(host) = browser.host() {
                host.set_focus(1);
            }
            let mut task = StartUrlTask::new(window);
            post_task(ThreadId::UI, Some(&mut task));
        }
        Role::Menu(window) => {
            let mut guard = MENUS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some((_, state)) = guard.iter_mut().find(|(id, _)| *id == window) {
                state.browser_hwnd = browser
                    .host()
                    .map(|host| raw_window(host.window_handle()))
                    .unwrap_or(0);
                state.browser = Some(browser.clone());
                if let Some(host) = browser.host() {
                    host.was_hidden(0);
                    host.set_focus(1);
                }
            } else if let Some(host) = browser.host() {
                // The menu was closed before its browser finished starting.
                window::destroy_child(raw_window(host.window_handle()));
            }
        }
        Role::Content(tab_id) => tabs::attach_browser(tab_id, browser),
        Role::FindBar(window) => findbar::on_browser_created(window, browser),
        Role::Bookmarks(window) => {
            let mut guard = BOOKMARK_PANELS
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some((_, state)) = guard.iter_mut().find(|(id, _)| *id == window) {
                state.browser_hwnd = browser
                    .host()
                    .map(|host| raw_window(host.window_handle()))
                    .unwrap_or(0);
                state.browser = Some(browser.clone());
                if let Some(host) = browser.host() {
                    // The popup window is already shown by the time CEF reports
                    // the browser: notify CEF so rAF/ResizeObserver run (the
                    // page auto-sizes the native popup to its content).
                    host.was_hidden(0);
                    host.set_focus(1);
                }
            } else if let Some(host) = browser.host() {
                window::destroy_child(raw_window(host.window_handle()));
            }
        }
        Role::ExtPopup(window, hash) => extensions::on_popup_created(window, hash, browser),
        Role::ExtBackground(window, hash) => {
            extensions::on_background_created(window, hash, browser)
        }
    }
}

fn on_browser_closed(browser: &mut Browser) {
    extensions::forget_browser(browser.identifier());
    bridge::router_on_before_close(browser.clone());

    let (remaining, role) = {
        let Ok(mut browsers) = BROWSERS.lock() else {
            return;
        };
        let role = browsers
            .iter()
            .find(|entry| {
                let candidate = entry.browser.clone();
                candidate.is_same(Some(browser)) != 0
            })
            .map(|entry| entry.role);
        browsers.retain(|entry| {
            let candidate = entry.browser.clone();
            candidate.is_same(Some(browser)) == 0
        });
        (browsers.len(), role)
    };
    host_log(&format!("browser closed ({role:?}), remaining={remaining}"));

    match role {
        Some(Role::Content(tab_id)) => tabs::detach_browser(tab_id, browser),
        Some(Role::Menu(window)) => {
            if let Ok(mut guard) = MENUS.lock() {
                if let Some((_, state)) = guard.iter_mut().find(|(id, _)| *id == window) {
                    state.browser = None;
                    state.browser_hwnd = 0;
                }
            }
        }
        Some(Role::FindBar(window)) => findbar::on_browser_closed(window),
        Some(Role::Bookmarks(window)) => {
            let hwnd = BOOKMARK_PANELS.lock().ok().and_then(|mut guard| {
                let pos = guard.iter().position(|(id, _)| *id == window)?;
                Some(guard.remove(pos).1.hwnd)
            });
            if let Some(hwnd) = hwnd {
                if hwnd != 0 {
                    window::destroy_bookmarks_popup_window(hwnd);
                }
                ui_eval(
                    window,
                    "window.__bunBookmarksClosed && window.__bunBookmarksClosed();",
                );
            }
        }
        Some(Role::ExtPopup(window, hash)) => extensions::on_popup_browser_closed(window, hash),
        Some(Role::ExtBackground(_window, hash)) => {
            extensions::on_background_closed(hash, browser.identifier())
        }
        _ => {}
    }
    if remaining == 0 {
        quit_loop();
    }
}

// ── "⋮" menu popup ──────────────────────────────────────────────────────

/// Toggles the "⋮" menu popup of `window` next to `anchor` (CSS px relative
/// to the window's UI page). Anchored to the button's bottom-right corner and
/// clamped to the monitor's work area.
pub fn toggle_menu(window: WindowId, anchor: bun_ipc::MenuAnchor) {
    let open = MENUS
        .lock()
        .map(|guard| guard.iter().any(|(id, _)| *id == window))
        .unwrap_or(false);
    if open {
        close_menu(window);
        return;
    }
    if let Err(err) = open_menu(window, anchor) {
        host_log(&format!("menu open failed: {err}"));
    }
}

/// Base URL prefix of the UI server (`http://127.0.0.1:<port>/s/<token>/`).
pub(crate) fn ui_prefix() -> Option<String> {
    UI_SERVER
        .get()
        .map(|server| server.base_url.replace("index.html", ""))
}

/// True for URLs served by our loopback servers (the UI itself, its popups,
/// and extension pages/background pages on the separate extension origin).
pub(crate) fn is_internal_url(url: &str) -> bool {
    ui_prefix()
        .map(|prefix| url.starts_with(&prefix))
        .unwrap_or(false)
        || extensions::is_extension_url(url)
}

/// Closes the extension popup whose native window is `hwnd` (called from the
/// popup window procedure on WM_CLOSE).
pub fn close_ext_popup_by_hwnd(hwnd: isize) {
    extensions::close_popup_by_hwnd(hwnd);
}

/// URL of a popup page (`menu.html`, `findbar.html`) served by the UI server,
/// carrying the active theme as query parameters (popups are separate
/// documents and do not share the UI page's DOM/CSS variables).
pub(super) fn popup_page_url(page: &str) -> Option<String> {
    let server = UI_SERVER.get()?;
    let mut url = server.base_url.replace("index.html", page);
    let ui = tabs::ui_state();
    let style = serde_json::to_value(ui.surface_style)
        .ok()
        .and_then(|v| v.as_str().map(|s| s.to_string()))
        .unwrap_or_else(|| "matte".to_string());
    let pastel = serde_json::to_value(ui.pastel_mode)
        .ok()
        .and_then(|v| v.as_str().map(|s| s.to_string()))
        .unwrap_or_else(|| "light".to_string());
    let lang = tabs::language_preference();
    url.push_str(&format!(
        "?accent={}&style={style}&pastel={pastel}&lang={lang}",
        ui.accent_color.replace('#', "%23")
    ));
    Some(url)
}

fn open_menu(window: WindowId, anchor: bun_ipc::MenuAnchor) -> Result<(), String> {
    let main = tabs::window_hwnd(window);
    if main == 0 {
        return Err("no window".into());
    }
    extensions::close_popup();
    close_bookmarks_panel(window);
    let Some(menu_url) = popup_page_url("menu.html") else {
        return Err("ui server not running".into());
    };
    let scale = window::dpi_scale(main);
    let px = |v: i32| (v as f32 * scale).round() as i32;
    let width = px(MENU_WIDTH_CSS).max(120);
    let height = px(MENU_HEIGHT_CSS).max(60);
    let (mx, my, _mw, _mh) = window::window_rect(main);
    let (wx, wy, ww, wh) = window::work_area(main);
    let gap = px(4);
    let mut x = mx + px(anchor.x) + px(anchor.width) - width;
    let mut y = my + px(anchor.y) + px(anchor.height) + gap;
    x = x.clamp(wx + gap, (wx + ww - width - gap).max(wx + gap));
    if y + height > wy + wh - gap {
        y = (wy + wh - height - gap).max(wy + gap);
    }
    let hwnd = window::create_popup_window(x, y, width, height, main, scale)?;
    {
        let mut guard = MENUS.lock().map_err(|_| "menu state poisoned")?;
        guard.retain(|(id, _)| *id != window);
        guard.push((
            window,
            MenuState {
                hwnd,
                browser: None,
                browser_hwnd: 0,
                x,
                y,
                width,
            },
        ));
    }
    host_log(&format!("menu opened at {x},{y} ({width}x{height})"));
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
    .set_as_child(cef_window(hwnd), &bounds);
    let browser_settings = BrowserSettings::default();
    let url = CefString::from(menu_url.as_str());
    let mut client = BunClient::new(Role::Menu(window));
    browser_host_create_browser(
        Some(&window_info),
        Some(&mut client),
        Some(&url),
        Some(&browser_settings),
        None,
        None,
    );
    window::show_popup_window(hwnd);
    Ok(())
}

/// Closes the "⋮" menu popup of `window`, if open, and tells its UI to drop
/// the active state. Safe to call at any time (no-op when closed).
pub fn close_menu(window: WindowId) {
    let state = match MENUS.lock() {
        Ok(mut guard) => {
            let pos = guard.iter().position(|(id, _)| *id == window);
            pos.map(|index| guard.remove(index).1)
        }
        Err(_) => None,
    };
    let Some(state) = state else {
        return;
    };
    host_log("menu closed");
    if state.browser_hwnd != 0 {
        window::destroy_child(state.browser_hwnd);
    }
    if state.hwnd != 0 {
        window::destroy_popup_window(state.hwnd);
    }
    ui_eval(window, "window.__bunMenuClosed && window.__bunMenuClosed();");
}

/// Closes the menu popup whose native window is `hwnd` (called from the popup
/// window procedure on WM_CLOSE).
pub fn close_menu_by_popup_hwnd(hwnd: isize) {
    let window = MENUS
        .lock()
        .ok()
        .and_then(|guard| guard.iter().find(|(_, s)| s.hwnd == hwnd).map(|(w, _)| *w));
    if let Some(window) = window {
        close_menu(window);
    }
}

/// Closes the find bar popup whose native window is `hwnd` (called from the
/// popup window procedure on WM_CLOSE).
pub fn close_findbar_by_popup_hwnd(hwnd: isize) {
    findbar::close_by_hwnd(hwnd);
}

// ── Bookmarks popup ─────────────────────────────────────────────────────

fn bookmarks_panel_position(
    window: WindowId,
    anchor: bun_ipc::MenuAnchor,
    height: i32,
    below: bool,
) -> (i32, i32) {
    let main = tabs::window_hwnd(window);
    if main == 0 {
        return (0, 0);
    }
    let scale = window::dpi_scale(main);
    let px = |v: i32| (v as f32 * scale).round() as i32;
    let width = px(BOOKMARKS_PANEL_WIDTH_CSS);
    let (mx, my, _mw, _mh) = window::window_rect(main);
    let (wx, wy, ww, wh) = window::work_area(main);
    let gap = px(6);
    let ax = mx + px(anchor.x);
    let ay = my + px(anchor.y);
    let ah = px(anchor.height);
    let mut x = ax;
    // The side is chosen once when the popup opens (above the bottom-left
    // corner button, below the Top toolbar button) and kept while resizing.
    let mut y = if below {
        ay + ah + gap
    } else {
        ay - height - gap
    };
    if y < wy + gap {
        y = wy + gap;
    }
    if y + height > wy + wh - gap {
        y = (wy + wh - height - gap).max(wy + gap);
    }
    x = x.clamp(wx + gap, (wx + ww - width - gap).max(wx + gap));
    (x, y)
}

/// Toggles the bookmarks popup of `window` anchored to the bottom-left button.
pub fn toggle_bookmarks_panel(window: WindowId, anchor: bun_ipc::MenuAnchor) {
    let open = BOOKMARK_PANELS
        .lock()
        .map(|guard| guard.iter().any(|(id, _)| *id == window))
        .unwrap_or(false);
    if open {
        close_bookmarks_panel(window);
        return;
    }
    if let Err(err) = open_bookmarks_panel(window, anchor) {
        host_log(&format!("bookmarks panel open failed: {err}"));
    }
}

fn open_bookmarks_panel(window: WindowId, anchor: bun_ipc::MenuAnchor) -> Result<(), String> {
    let main = tabs::window_hwnd(window);
    if main == 0 {
        return Err("no window".into());
    }
    close_menu(window);
    super::library::ensure_bookmark_icons();
    let Some(page_url) = popup_page_url("bookmarks.html") else {
        return Err("ui server not running".into());
    };
    let scale = window::dpi_scale(main);
    let px = |v: i32| (v as f32 * scale).round() as i32;
    let width = px(BOOKMARKS_PANEL_WIDTH_CSS).max(200);
    let height = px(BOOKMARKS_PANEL_INITIAL_HEIGHT_CSS).max(100);
    let (_mx, my, _mw, mh) = window::window_rect(main);
    let below = my + px(anchor.y) + px(anchor.height) / 2 < my + mh / 2;
    let (x, y) = bookmarks_panel_position(window, anchor, height, below);
    let hwnd = window::create_bookmarks_popup_window(x, y, width, height, main, scale)?;
    {
        let mut guard = BOOKMARK_PANELS
            .lock()
            .map_err(|_| "bookmarks panel state poisoned")?;
        guard.retain(|(id, _)| *id != window);
        guard.push((
            window,
            BookmarksPanelState {
                hwnd,
                browser: None,
                browser_hwnd: 0,
                anchor,
                below,
                x,
                y,
                width,
                height,
            },
        ));
    }
    host_log(&format!(
        "bookmarks panel opened at {x},{y} ({width}x{height})"
    ));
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
    .set_as_child(cef_window(hwnd), &bounds);
    let browser_settings = BrowserSettings::default();
    let url = CefString::from(page_url.as_str());
    let mut client = BunClient::new(Role::Bookmarks(window));
    browser_host_create_browser(
        Some(&window_info),
        Some(&mut client),
        Some(&url),
        Some(&browser_settings),
        None,
        None,
    );
    window::show_bookmarks_popup_window(hwnd);
    Ok(())
}

/// Closes the bookmarks popup of `window`, if open.
pub fn close_bookmarks_panel(window: WindowId) {
    let state = match BOOKMARK_PANELS.lock() {
        Ok(mut guard) => guard
            .iter()
            .position(|(id, _)| *id == window)
            .map(|index| guard.remove(index).1),
        Err(_) => None,
    };
    let Some(state) = state else {
        return;
    };
    host_log("bookmarks panel closed");
    if state.browser_hwnd != 0 {
        window::destroy_child(state.browser_hwnd);
    }
    if state.hwnd != 0 {
        window::destroy_bookmarks_popup_window(state.hwnd);
    }
    ui_eval(
        window,
        "window.__bunBookmarksClosed && window.__bunBookmarksClosed();",
    );
}

/// Closes the bookmarks popup whose native window is `hwnd` (window proc).
pub fn close_bookmarks_by_popup_hwnd(hwnd: isize) {
    let window = BOOKMARK_PANELS
        .lock()
        .ok()
        .and_then(|guard| guard.iter().find(|(_, s)| s.hwnd == hwnd).map(|(w, _)| *w));
    if let Some(window) = window {
        close_bookmarks_panel(window);
    }
}

/// Resizes the bookmarks popup to the height (CSS px) reported by its page.
pub fn resize_bookmarks_panel(window: WindowId, height_css: i32) {
    let main = tabs::window_hwnd(window);
    let scale = window::dpi_scale(main);
    let px = |v: i32| (v as f32 * scale).round() as i32;
    let height = px(
        height_css.clamp(
            BOOKMARKS_PANEL_MIN_HEIGHT_CSS,
            BOOKMARKS_PANEL_MAX_HEIGHT_CSS,
        ),
    )
    .max(80);
    let (hwnd, x, y, width, browser_hwnd) = {
        let Ok(mut guard) = BOOKMARK_PANELS.lock() else {
            return;
        };
        let Some((_, state)) = guard.iter_mut().find(|(id, _)| *id == window) else {
            return;
        };
        if state.height == height {
            return;
        }
        let (x, y) = bookmarks_panel_position(window, state.anchor, height, state.below);
        state.height = height;
        state.x = x;
        state.y = y;
        (state.hwnd, x, y, state.width, state.browser_hwnd)
    };
    window::resize_bookmarks_popup_window(hwnd, x, y, width, height, scale);
    if browser_hwnd != 0 {
        window::move_child(
            browser_hwnd,
            &bun_shell::Rect {
                x: 0,
                y: 0,
                w: width,
                h: height,
            },
        );
    }
}

/// Resizes the menu popup of `window` to the height (CSS px) reported by the
/// menu page.
pub fn resize_menu(window: WindowId, height_css: i32) {
    let main = tabs::window_hwnd(window);
    let scale = window::dpi_scale(main);
    let px = |v: i32| (v as f32 * scale).round() as i32;
    let height = px(height_css.clamp(60, 720)).max(40);
    let (hwnd, x, y, width, browser_hwnd) = {
        let Ok(mut guard) = MENUS.lock() else {
            return;
        };
        let Some((_, state)) = guard.iter_mut().find(|(id, _)| *id == window) else {
            return;
        };
        if main != 0 {
            let (_wx, wy, _ww, wh) = window::work_area(main);
            let gap = px(4);
            if state.y + height > wy + wh - gap {
                state.y = (wy + wh - height - gap).max(wy + gap);
            }
        }
        (state.hwnd, state.x, state.y, state.width, state.browser_hwnd)
    };
    window::resize_popup_window(hwnd, x, y, width, height, scale);
    if browser_hwnd != 0 {
        window::move_child(
            browser_hwnd,
            &bun_shell::Rect {
                x: 0,
                y: 0,
                w: width,
                h: height,
            },
        );
    }
}

/// Closes the find-in-page bar of `window` if it is open.
pub fn close_findbar(window: WindowId) {
    findbar::close(window);
}

/// Runs a find request from the find bar on the active content browser.
pub fn find_in_active(window: WindowId, text: &str, forward: bool, match_case: bool, find_next: bool) {
    let Some(browser) = tabs::active_content_browser(window) else {
        findbar::report(window, 0, 0);
        return;
    };
    let Some(host) = browser.host() else {
        return;
    };
    if text.is_empty() {
        host.stop_finding(1);
        findbar::report(window, 0, 0);
        return;
    }
    let text = CefString::from(text);
    host.find(
        Some(&text),
        forward as i32,
        match_case as i32,
        find_next as i32,
    );
}

// ── Element picker (Shield "Block element...") ──────────────────────────

/// One-shot token of the active element picker session. Rules sent by the
/// page must carry it, so page scripts cannot add filters on their own.
static PICKER_TOKEN: Mutex<Option<String>> = Mutex::new(None);

/// Starts the interactive element picker on the active page of `window`.
pub fn start_element_picker(window: WindowId) {
    let Some(browser) = tabs::active_content_browser(window) else {
        return;
    };
    let Some(frame) = browser.main_frame() else {
        return;
    };
    let page_url = CefString::from(&frame.url()).to_string();
    if !(page_url.starts_with("http://") || page_url.starts_with("https://")) {
        return;
    }
    let Some(host) = bun_core::url::host_of(&page_url) else {
        return;
    };
    if host.is_empty() {
        return;
    }
    // Unguessable-enough one-shot token (time + pid + counter, hashed).
    let mut token: u64 = 0xcbf2_9ce4_8422_2325;
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    for byte in nanos.to_le_bytes().iter().chain(std::process::id().to_le_bytes().iter()) {
        token ^= *byte as u64;
        token = token.wrapping_mul(0x1000_0000_01b3);
    }
    let token = format!("{token:016x}");
    if let Ok(mut guard) = PICKER_TOKEN.lock() {
        *guard = Some(token.clone());
    }
    host_log(&format!("shield picker started on {host}"));
    let js = adblock::element_picker_script(&token, &host);
    let code = CefString::from(js.as_str());
    frame.execute_java_script(Some(&code), None, 0);
}

/// Validates a rule sent by the element picker (one-shot token + the rule
/// must be a cosmetic filter for the page's own hostname) and appends it to
/// "My filters".
pub fn accept_picker_rule(token: &str, rule: &str, page_host: &str) -> bool {
    let expected = PICKER_TOKEN
        .lock()
        .ok()
        .and_then(|mut guard| guard.take());
    let Some(expected) = expected else {
        return false;
    };
    if expected != token {
        return false;
    }
    let prefix = format!("{page_host}##");
    if !rule.starts_with(&prefix)
        || rule.len() > 600
        || rule.len() <= prefix.len()
        || rule.contains('\n')
        || rule.contains('\r')
    {
        return false;
    }
    let added = tabs::append_custom_filter(rule);
    if added {
        host_log(&format!("shield picker rule added: {rule}"));
    }
    added
}

/// Clears the search highlights in the active page of `window`.
pub fn stop_finding_active(window: WindowId) {
    if let Some(browser) = tabs::active_content_browser(window) {
        if let Some(host) = browser.host() {
            host.stop_finding(1);
        }
    }
}

// ── Helpers for tabs / bridge / window ──────────────────────────────────

/// Raw handle of the most recently used window (for native file dialogs).
pub fn active_hwnd() -> isize {
    let hwnd = tabs::window_hwnd(tabs::active_window());
    if hwnd != 0 {
        hwnd
    } else {
        tabs::all_hwnds().into_iter().next().unwrap_or(0)
    }
}

/// Marks this session as ephemeral (`--ephemeral` / `--private`).
pub fn set_ephemeral(value: bool) {
    EPHEMERAL.store(value, Ordering::SeqCst);
}

/// Whether this is a throw-away ephemeral session.
pub fn is_ephemeral() -> bool {
    EPHEMERAL.load(Ordering::SeqCst)
}

/// Runs pending full-snapshot export/import jobs after CEF shut down. Called
/// from `run_main` right after `shutdown()` + window destruction.
pub fn run_post_shutdown() {
    super::transfer::run_pending_after_shutdown();
}

/// Toggles F11 fullscreen for `window`: the native window covers the monitor,
/// the UI chrome hides and the content browsers fill the whole client area.
pub fn toggle_fullscreen(window: WindowId) {
    let hwnd = tabs::window_hwnd(window);
    if hwnd == 0 {
        return;
    }
    // Only one window can be fullscreen at a time: leave fullscreen first if
    // another window currently owns it.
    let current = window::fullscreen_hwnd();
    if current != 0 && current != hwnd {
        window::toggle_fullscreen(current);
        if let Some(other) = tabs::window_for_hwnd(current) {
            ui_eval(
                other,
                "window.__bunFullscreen && window.__bunFullscreen(false);",
            );
            apply_current_layout(other);
        }
    }
    let on = window::toggle_fullscreen(hwnd);
    host_log(&format!("fullscreen: {on}"));
    ui_eval(
        window,
        &format!("window.__bunFullscreen && window.__bunFullscreen({on});"),
    );
    apply_current_layout(window);
}

/// Milliseconds since the first `host_log` call in this process. Startup
/// phases can be read straight from the log (`[+  123ms] ...`).
fn elapsed_ms() -> u128 {
    static START: OnceLock<std::time::Instant> = OnceLock::new();
    START
        .get_or_init(std::time::Instant::now)
        .elapsed()
        .as_millis()
}

/// Appends a line to `logs/host.log` of the default profile. There is no
/// console attached in sandbox mode, so this is how the host reports lifecycle
/// events.
pub fn host_log(msg: &str) {
    use std::io::Write;
    let path = bun_core::ProfilePaths::active().logs.join("host.log");
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(file, "[+{:>5}ms] {msg}", elapsed_ms());
    }
}

fn ui_browser(window: WindowId) -> Option<Browser> {
    let browsers = BROWSERS.lock().ok()?;
    browsers
        .iter()
        .find(|entry| entry.role == Role::Ui(window))
        .map(|entry| entry.browser.clone())
}

/// CEF identifier of the UI browser of `window`, if it exists.
pub fn ui_browser_id(window: WindowId) -> Option<i32> {
    ui_browser(window).map(|browser| browser.identifier())
}

pub fn focus_browser(browser: &Browser) {
    if let Some(host) = browser.host() {
        host.set_focus(1);
    }
}

/// Gives keyboard focus back to the UI browser (sidebar / toolbar) of `window`.
pub fn focus_ui(window: WindowId) {
    if let Some(browser) = ui_browser(window) {
        focus_browser(&browser);
    }
}

/// Evaluates a script in the UI browser's main frame of `window`.
pub fn ui_eval(window: WindowId, js: &str) {
    if let Some(browser) = ui_browser(window) {
        if let Some(frame) = browser.main_frame() {
            let code = CefString::from(js);
            frame.execute_java_script(Some(&code), None, 0);
        }
    }
}

/// Evaluates a script in the UI browsers of every window (global events:
/// settings changes, bookmarks, history, downloads, transfer status).
pub fn broadcast_eval(js: &str) {
    let targets: Vec<Browser> = {
        let Ok(browsers) = BROWSERS.lock() else {
            return;
        };
        browsers
            .iter()
            .filter(|entry| matches!(entry.role, Role::Ui(_) | Role::Bookmarks(_)))
            .map(|entry| entry.browser.clone())
            .collect()
    };
    for browser in targets {
        if let Some(frame) = browser.main_frame() {
            let code = CefString::from(js);
            frame.execute_java_script(Some(&code), None, 0);
        }
    }
}

/// Content rectangle of `window` in physical pixels.
pub(super) fn content_rect(window: WindowId) -> bun_shell::Rect {
    let hwnd = tabs::window_hwnd(window);
    if hwnd == 0 {
        return bun_shell::Rect::default();
    }
    let (width, height) = window::client_size(hwnd);
    current_layout(window, width, height).content
}

/// Splits the content rectangle into left/right panes separated by a 6 CSS px
/// gap (drawn by the UI page, where the draggable split handle lives).
fn split_panes(
    window: WindowId,
    content: bun_shell::Rect,
    ratio: u8,
) -> (bun_shell::Rect, bun_shell::Rect) {
    let scale = window::dpi_scale(tabs::window_hwnd(window));
    let gap = ((6.0 * scale).round() as i32).max(2);
    let usable = (content.w - gap).max(0);
    let left_w = ((usable as f32) * (ratio.clamp(15, 85) as f32 / 100.0)).round() as i32;
    let left = bun_shell::Rect {
        x: content.x,
        y: content.y,
        w: left_w,
        h: content.h,
    };
    let right = bun_shell::Rect {
        x: content.x + left_w + gap,
        y: content.y,
        w: (usable - left_w).max(0),
        h: content.h,
    };
    (left, right)
}

/// Rectangle of the pane currently showing `tab_id` in `window`.
pub fn pane_rect(window: WindowId, tab_id: TabId) -> bun_shell::Rect {
    let hwnd = tabs::window_hwnd(window);
    if hwnd == 0 {
        return bun_shell::Rect::default();
    }
    let (width, height) = window::client_size(hwnd);
    let layout = current_layout(window, width, height);
    let Some((active, split)) = tabs::window_chrome(window) else {
        return layout.content;
    };
    match split {
        Some(info) => {
            let (left, right) = split_panes(window, layout.content, info.ratio);
            if info.second == tab_id {
                right
            } else if active == tab_id {
                left
            } else {
                layout.content
            }
        }
        None => layout.content,
    }
}

/// Creates the content browser of `tab_id` and loads `url` into it.
pub fn create_content_browser(tab_id: TabId, url: &str) {
    let Some(window) = tabs::window_of_tab(tab_id) else {
        return;
    };
    let hwnd = tabs::window_hwnd(window);
    if hwnd == 0 {
        return;
    }
    let rect = pane_rect(window, tab_id);
    let bounds = Rect {
        x: rect.x,
        y: rect.y,
        width: rect.w.max(1),
        height: rect.h.max(1),
    };
    let window_info = WindowInfo {
        runtime_style: RuntimeStyle::ALLOY,
        ..Default::default()
    }
    .set_as_child(cef_window(hwnd), &bounds);

    let browser_settings = BrowserSettings::default();
    let url = CefString::from(url);
    let mut client = BunClient::new(Role::Content(tab_id));
    browser_host_create_browser(
        Some(&window_info),
        Some(&mut client),
        Some(&url),
        Some(&browser_settings),
        None,
        None,
    );
}

/// Shows or hides a content browser. Showing repositions it to its pane
/// (whole content area, or one half of a split view) and gives it focus.
pub fn show_content_browser(window: WindowId, tab_id: TabId, browser: &Browser, visible: bool) {
    let Some(host) = browser.host() else {
        return;
    };
    let child = raw_window(host.window_handle());
    if visible {
        let rect = pane_rect(window, tab_id);
        if !rect.is_empty() {
            window::move_child(child, &rect);
            window::set_child_round_region(child, rect.w, rect.h, content_radius(window));
        }
        window::set_child_visible(child, true);
        // Content browsers must stay above the full-window UI browser.
        window::raise_child(child);
        host.was_hidden(0);
        host.was_resized();
        host.set_focus(1);
    } else {
        host.was_hidden(1);
        window::set_child_visible(child, false);
    }
}

/// Layout for the given client size of `window` using the user's customisable
/// chrome metrics (sidebar side/width, toolbar height) scaled by the window
/// DPI.
fn current_layout(window: WindowId, width: i32, height: i32) -> bun_shell::Layout {
    use bun_core::settings::SidebarSide;
    // F11 fullscreen: no chrome, the active page covers the whole client area.
    let hwnd = tabs::window_hwnd(window);
    if hwnd != 0 && window::is_fullscreen(hwnd) {
        let full = bun_shell::Rect {
            x: 0,
            y: 0,
            w: width.max(0),
            h: height.max(0),
        };
        return bun_shell::Layout {
            ui: full,
            sidebar: bun_shell::Rect::default(),
            content: full,
            sidebar_width: 0,
        };
    }
    let ui = tabs::ui_state();
    let placement = match ui.sidebar_side {
        SidebarSide::Top => bun_shell::SidebarPlacement::Top,
        SidebarSide::Left => bun_shell::SidebarPlacement::Left,
        SidebarSide::Right => bun_shell::SidebarPlacement::Right,
    };
    let mut layout = bun_shell::Layout::for_window(
        width,
        height,
        window::dpi_scale(hwnd),
        ui.sidebar_width as i32,
        ui.toolbar_height as i32,
        ui.tab_height as i32,
        placement,
    );
    // Zen-style sidebar layouts: the page sits as a rounded card inset from
    // the unified chrome panel (sidebar + toolbar) on every side.
    if placement != bun_shell::SidebarPlacement::Top && layout.sidebar_width > 0 {
        let gap = ((bun_shell::CONTENT_GAP as f32) * window::dpi_scale(hwnd)).round() as i32;
        layout = layout.inset_content(gap);
    }
    layout
}

/// Corner radius (physical px) of the rounded page card of `window`; 0 when
/// the content is rectangular (Top layout, collapsed sidebar, fullscreen).
fn content_radius(window: WindowId) -> i32 {
    use bun_core::settings::SidebarSide;
    let hwnd = tabs::window_hwnd(window);
    if hwnd == 0 || window::is_fullscreen(hwnd) {
        return 0;
    }
    let ui = tabs::ui_state();
    if matches!(ui.sidebar_side, SidebarSide::Top) {
        return 0;
    }
    let scale = window::dpi_scale(hwnd);
    let (w, _h) = window::client_size(hwnd);
    let sidebar_w = ((ui.sidebar_width as f32) * scale).round() as i32;
    if w - sidebar_w < bun_shell::MIN_CONTENT_WIDTH {
        return 0;
    }
    ((bun_shell::CONTENT_RADIUS as f32) * scale).round() as i32
}

/// Re-applies the layout for the window's current client size.
pub fn apply_current_layout(window: WindowId) {
    let hwnd = tabs::window_hwnd(window);
    if hwnd == 0 {
        return;
    }
    let (width, height) = window::client_size(hwnd);
    layout_browsers(window, width, height);
    findbar::reposition(window);
}

/// Re-applies the layout of every window (settings changes are global).
pub fn apply_current_layout_all() {
    for window in tabs::window_ids() {
        apply_current_layout(window);
    }
}

/// Called from the window procedure on `WM_SIZE`.
pub fn on_window_resized(hwnd: isize, width: i32, height: i32) {
    let Some(window) = tabs::window_for_hwnd(hwnd) else {
        return;
    };
    host_log(&format!("WM_SIZE {width}x{height}"));
    layout_browsers(window, width, height);
    findbar::reposition(window);
}

fn layout_browsers(window: WindowId, width: i32, height: i32) {
    let layout = current_layout(window, width, height);
    let chrome = tabs::window_chrome(window);
    let owners = tabs::content_owners();
    let pane_for = |tab_id: TabId| -> Option<bun_shell::Rect> {
        match chrome {
            Some((active, Some(info))) => {
                let (left, right) = split_panes(window, layout.content, info.ratio);
                if info.second == tab_id {
                    Some(right)
                } else if active == tab_id {
                    Some(left)
                } else {
                    None
                }
            }
            Some((active, None)) => (active == tab_id).then_some(layout.content),
            None => None,
        }
    };
    let radius = content_radius(window);
    let moves: Vec<(isize, bun_shell::Rect, bool)> = {
        let Ok(browsers) = BROWSERS.lock() else {
            return;
        };
        browsers
            .iter()
            .filter_map(|entry| {
                let host = entry.browser.host()?;
                let is_content = matches!(entry.role, Role::Content(_));
                let rect = match entry.role {
                    Role::Ui(w) if w == window => layout.ui,
                    Role::Ui(_) => return None,
                    Role::Content(tab_id) => {
                        let owner = owners
                            .iter()
                            .find(|(id, _)| *id == tab_id)
                            .map(|(_, w)| *w);
                        if owner != Some(window) {
                            return None;
                        }
                        pane_for(tab_id)?
                    }
                    // Popups and hidden extension browsers manage their own
                    // rectangles / stay hidden.
                    Role::Menu(_)
                    | Role::FindBar(_)
                    | Role::Bookmarks(_)
                    | Role::ExtPopup(_, _)
                    | Role::ExtBackground(_, _) => return None,
                };
                if rect.is_empty() {
                    return None;
                }
                host.was_resized();
                Some((raw_window(host.window_handle()), rect, is_content))
            })
            .collect()
    };
    for (child, rect, is_content) in moves {
        window::move_child(child, &rect);
        if is_content {
            window::set_child_round_region(child, rect.w, rect.h, radius);
        }
    }
    // Keep the resize borders of the main window reachable through the CEF
    // child windows that cover the client area (also picks up newly created
    // nested CEF windows).
    window::forward_resize_hit_tests(tabs::window_hwnd(window));
}

/// Closes one content browser by destroying its child window. CEF then fires
/// `on_before_close` for that browser only.
///
/// Note: `CefBrowserHost::CloseBrowser` must NOT be used here: for Alloy
/// child browsers it closes the top-level owner window, i.e. the whole app.
pub fn destroy_browser(browser: &Browser) {
    let Some(host) = browser.host() else {
        return;
    };
    let child = raw_window(host.window_handle());
    if child != 0 {
        window::destroy_child(child);
    }
}

/// Called from the window procedure on `WM_CLOSE` of a browser window.
pub fn on_close_requested(hwnd: isize) {
    let Some(window) = tabs::window_for_hwnd(hwnd) else {
        window::destroy_main_window(hwnd);
        return;
    };
    host_log(&format!("close requested (window {window})"));
    close_menu(window);
    close_findbar(window);
    close_bookmarks_panel(window);
    extensions::on_window_closing(window);
    let last_window = tabs::window_ids().len() <= 1;
    if last_window {
        // Closing the last window: persist all its tabs + placement so the
        // next launch restores the session, then drop it from the registry.
        tabs::save_session();
        tabs::remove_window(window);
    } else {
        // Closing one of several windows: it is gone from the saved session;
        // persist the remaining windows while their placements are valid.
        tabs::remove_window(window);
        tabs::save_session();
    }
    // The browsers are child windows, so CEF does not own the top-level
    // window: destroying it destroys the CEF child windows, which fires
    // on_before_close for each browser; the last one ends the message loop.
    window::destroy_main_window(hwnd);
}

/// Closes every open browser window (menu "Exit", transfer relaunch). The
/// full multi-window session is saved first so the next launch restores it.
pub fn close_all_windows() {
    let hwnds = tabs::all_hwnds();
    if hwnds.is_empty() {
        quit_loop();
        return;
    }
    tabs::save_session();
    extensions::on_all_windows_closing();
    for hwnd in hwnds {
        if let Some(window) = tabs::window_for_hwnd(hwnd) {
            close_menu(window);
            close_findbar(window);
            close_bookmarks_panel(window);
            tabs::remove_window(window);
            window::destroy_main_window(hwnd);
        }
    }
}

/// Destroys any native window still registered. Called after the CEF message
/// loop returned (all windows have normally been destroyed by then).
pub fn destroy_window() {
    let hwnds = tabs::all_hwnds();
    for hwnd in hwnds {
        window::destroy_main_window(hwnd);
        host_log("main window destroyed");
    }
}

// ── Downloads ───────────────────────────────────────────────────────────

/// CEF download callbacks kept per download id for pause/resume/cancel.
static DOWNLOAD_CALLBACKS: Mutex<Vec<(u32, DownloadItemCallback)>> = Mutex::new(Vec::new());

fn remember_download_callback(id: u32, callback: DownloadItemCallback) {
    if let Ok(mut list) = DOWNLOAD_CALLBACKS.lock() {
        list.retain(|(existing, _)| *existing != id);
        list.push((id, callback));
        if list.len() > 64 {
            let overflow = list.len() - 64;
            list.drain(..overflow);
        }
    }
}

pub fn download_pause(id: u32) {
    if let Ok(list) = DOWNLOAD_CALLBACKS.lock() {
        if let Some((_, callback)) = list.iter().find(|(existing, _)| *existing == id) {
            callback.pause();
        }
    }
}

pub fn download_resume(id: u32) {
    if let Ok(list) = DOWNLOAD_CALLBACKS.lock() {
        if let Some((_, callback)) = list.iter().find(|(existing, _)| *existing == id) {
            callback.resume();
        }
    }
}

pub fn download_cancel(id: u32) {
    if let Ok(list) = DOWNLOAD_CALLBACKS.lock() {
        if let Some((_, callback)) = list.iter().find(|(existing, _)| *existing == id) {
            callback.cancel();
        }
    }
}

wrap_download_handler! {
    struct BunDownloadHandler;

    impl DownloadHandler {
        fn can_download(
            &self,
            _browser: Option<&mut Browser>,
            _url: Option<&CefString>,
            _request_method: Option<&CefString>,
        ) -> i32 {
            1
        }

        fn on_before_download(
            &self,
            browser: Option<&mut Browser>,
            download_item: Option<&mut DownloadItem>,
            suggested_name: Option<&CefString>,
            callback: Option<&mut BeforeDownloadCallback>,
        ) -> i32 {
            let (Some(item), Some(callback)) = (download_item, callback) else {
                return 0;
            };
            let window = browser
                .as_ref()
                .map(|b| b.identifier())
                .and_then(window_of_browser)
                .unwrap_or_else(tabs::active_window);
            tabs::touch_window(window);
            let id = item.id();
            let url = CefString::from(&item.url()).to_string();
            let suggested = suggested_name
                .map(|name| name.to_string())
                .filter(|name| !name.is_empty())
                .unwrap_or_else(|| "download".to_string());
            match super::library::prepare_download(id, &url, &suggested) {
                Some(path) => {
                    let path_string = CefString::from(path.to_string_lossy().as_ref());
                    callback.cont(Some(&path_string), 0);
                    1
                }
                None => 0,
            }
        }

        fn on_download_updated(
            &self,
            _browser: Option<&mut Browser>,
            download_item: Option<&mut DownloadItem>,
            callback: Option<&mut DownloadItemCallback>,
        ) {
            let Some(item) = download_item else {
                return;
            };
            let id = item.id();
            if let Some(callback) = callback {
                remember_download_callback(id, callback.clone());
            }
            let url = CefString::from(&item.url()).to_string();
            let path = CefString::from(&item.full_path()).to_string();
            let total = item.total_bytes();
            let received = item.received_bytes();
            let state = if item.is_complete() != 0 {
                "completed"
            } else if item.is_canceled() != 0 {
                "cancelled"
            } else if item.is_interrupted() != 0 {
                "interrupted"
            } else if item.is_paused() != 0 {
                "paused"
            } else {
                "progress"
            };
            super::library::download_updated(id, &url, &path, total, received, state);
        }
    }
}
