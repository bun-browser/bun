use super::*;
use crate::shortcuts::Shortcut;
use dioxus_desktop::{
    tao::window::Window,
    wry::{WebViewBuilderExtWindows, WebViewExtWindows},
};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use webview2_com::{
    take_pwstr, AcceleratorKeyPressedEventHandler, CapturePreviewCompletedHandler,
    ContainsFullScreenElementChangedEventHandler, FaviconChangedEventHandler,
    GetFaviconCompletedHandler, Microsoft::Web::WebView2::Win32::*,
    NavigationCompletedEventHandler, NavigationStartingEventHandler,
    NewWindowRequestedEventHandler, PermissionRequestedEventHandler, SourceChangedEventHandler,
    WebResourceRequestedEventHandler,
};
use windows::Win32::{
    Foundation::{HANDLE, WAIT_OBJECT_0},
    System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE},
};
use windows::{
    core::{w, Interface, BOOL, HSTRING, PWSTR},
    Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_MENU, VK_SHIFT},
    Win32::UI::Shell::{IStream_Read, IStream_Reset, IStream_Size, SHCreateMemStream},
};

#[path = "windows/corners.rs"]
mod corners;
#[path = "windows/downloads.rs"]
mod downloads;
#[path = "windows/startup.rs"]
mod startup;
pub(super) use corners::Corners;

pub(super) struct Parent {
    window: Arc<Window>,
    environment: std::cell::OnceCell<ICoreWebView2Environment>,
    first: std::cell::Cell<Option<startup::FirstPage>>,
}

pub(super) type BrowserProcesses = std::collections::HashMap<u32, OwnedHandle>;

fn verify_storage(
    expected: &std::path::Path,
    actual: &std::path::Path,
    in_private: bool,
) -> Result<()> {
    ensure!(
        in_private && actual.canonicalize()? == expected.canonicalize()?,
        "WebView2 did not confirm an isolated InPrivate profile"
    );
    Ok(())
}

#[test]
fn exit_cookie_cleanup_without_a_page_leaves_other_stores_untouched() {
    let root = tempfile::tempdir().unwrap();
    let web = root.path().join("web");
    let profile = PageProfile::new(
        web.clone(),
        PageStorage::Persistent,
        Policy::new(&Default::default(), vec![]),
        None,
    );
    let network = web.join("EBWebView/Default/Network");
    let shell = root.path().join("chrome/EBWebView/Default/Network");
    std::fs::create_dir_all(&network).unwrap();
    std::fs::create_dir_all(&shell).unwrap();
    for path in [
        network.join("Cookies"),
        network.join("Cookies-wal"),
        network.join("Preferences"),
        shell.join("Cookies"),
    ] {
        std::fs::write(path, b"fixture").unwrap();
    }
    profile.clear_cookies_on_exit().unwrap();
    assert!(!network.join("Cookies").exists());
    assert!(!network.join("Cookies-wal").exists());
    assert!(network.join("Preferences").exists());
    assert!(shell.join("Cookies").exists());
    assert!(profile.context.borrow().is_none());
}

#[test]
fn rejected_storage_cannot_be_used_for_private_navigation() {
    let standard = tempfile::tempdir().unwrap();
    let temp = tempfile::tempdir().unwrap();
    assert!(verify_storage(temp.path(), standard.path(), true).is_err());
    assert!(verify_storage(temp.path(), temp.path(), false).is_err());
    assert!(verify_storage(temp.path(), &temp.path().join("missing"), true).is_err());
    verify_storage(temp.path(), temp.path(), true).unwrap();
}

// A transient connection failure can precede even the site's HTTP 301.
// Retry a public entry point once, in the same controller. Never repeat a
// form submission, an OAuth callback, a redirect or a URL carrying a token.
#[derive(Default)]
struct MainNavigation {
    url: String,
    id: u64,
    candidate: Option<&'static str>,
    requested: bool,
    retried: bool,
}

impl MainNavigation {
    fn start(&mut self, id: u64, url: String, redirected: bool) {
        self.id = id;
        self.url = url;
        self.requested = false;
        self.candidate = if self.retried || redirected {
            None
        } else {
            match self.url.as_str() {
                "https://donationalerts.com/" | "https://www.donationalerts.com/" => {
                    Some("https://www.donationalerts.com/")
                }
                "https://donationalerts.com/dashboard"
                | "https://www.donationalerts.com/dashboard" => {
                    Some("https://www.donationalerts.com/dashboard")
                }
                "https://donationalerts.com/auth/login"
                | "https://www.donationalerts.com/auth/login" => {
                    Some("https://www.donationalerts.com/auth/login")
                }
                _ => None,
            }
        };
    }

    fn request(&mut self, method: &str) {
        if self.requested || method != "GET" {
            self.candidate = None;
        }
        self.requested = true;
    }

    // Error pages can trigger more NavigationStarting events. Only a
    // successful navigation in this controller restores the retry budget.
    fn completed(&mut self, id: u64) {
        if self.id == id {
            self.retried = false;
            self.candidate = None;
        }
    }

    fn retry(&mut self, id: u64, status: COREWEBVIEW2_WEB_ERROR_STATUS) -> Option<&'static str> {
        if self.id != id
            || !self.requested
            || !matches!(
                status,
                COREWEBVIEW2_WEB_ERROR_STATUS_TIMEOUT
                    | COREWEBVIEW2_WEB_ERROR_STATUS_CONNECTION_ABORTED
                    | COREWEBVIEW2_WEB_ERROR_STATUS_CONNECTION_RESET
                    | COREWEBVIEW2_WEB_ERROR_STATUS_DISCONNECTED
                    | COREWEBVIEW2_WEB_ERROR_STATUS_CANNOT_CONNECT
            )
        {
            return None;
        }
        let target = self.candidate.take()?;
        self.retried = true;
        Some(target)
    }
}

#[test]
fn donation_retry_is_bounded_and_only_for_public_gets() {
    let mut nav = MainNavigation::default();
    const HOME: &str = "https://www.donationalerts.com/";
    for (url, method, redirect) in [
        ("https://donationalerts.com/auth/twitch", "GET", false),
        ("https://donationalerts.com/?code=fixture", "GET", false),
        ("https://donationalerts.com.evil.test/", "GET", false),
        (HOME, "POST", false),
        (HOME, "GET", true),
    ] {
        nav.start(1, url.into(), redirect);
        nav.request(method);
        assert!(nav
            .retry(1, COREWEBVIEW2_WEB_ERROR_STATUS_TIMEOUT)
            .is_none());
    }
    nav.start(2, HOME.into(), false);
    nav.request("GET");
    assert!(nav
        .retry(2, COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_EXPIRED)
        .is_none());
    nav.start(3, "https://donationalerts.com/".into(), false);
    nav.request("GET");
    assert!(nav
        .retry(2, COREWEBVIEW2_WEB_ERROR_STATUS_TIMEOUT)
        .is_none());
    assert_eq!(
        nav.retry(3, COREWEBVIEW2_WEB_ERROR_STATUS_CONNECTION_RESET),
        Some(HOME)
    );
    nav.start(4, HOME.into(), false);
    nav.request("GET");
    assert!(nav
        .retry(4, COREWEBVIEW2_WEB_ERROR_STATUS_DISCONNECTED)
        .is_none());
    nav.start(5, HOME.into(), false);
    nav.request("GET");
    // Chromium can start its own automatic reloads of an error page.
    assert!(nav
        .retry(5, COREWEBVIEW2_WEB_ERROR_STATUS_TIMEOUT)
        .is_none());
    nav.completed(4);
    nav.start(6, HOME.into(), false);
    nav.request("GET");
    assert!(nav
        .retry(6, COREWEBVIEW2_WEB_ERROR_STATUS_TIMEOUT)
        .is_none());
    nav.completed(6);
    nav.start(7, HOME.into(), false);
    nav.request("GET");
    assert_eq!(
        nav.retry(7, COREWEBVIEW2_WEB_ERROR_STATUS_TIMEOUT),
        Some(HOME)
    );
}

impl PageProfile {
    pub(super) fn track_browser(&self, web: &WebView) -> Result<()> {
        let mut pid = 0;
        // SAFETY: the WebView2 belongs to this STA. Open only a wait handle to
        // its browser while the controller is alive.
        unsafe {
            web.webview().BrowserProcessId(&mut pid)?;
            let mut list = self.processes.borrow_mut();
            list.retain(|_, p| WaitForSingleObject(HANDLE(p.as_raw_handle()), 0) != WAIT_OBJECT_0);
            // Pages in the same session can share a browser process.
            if let std::collections::hash_map::Entry::Vacant(slot) = list.entry(pid) {
                let handle = OpenProcess(PROCESS_SYNCHRONIZE, false, pid)?;
                slot.insert(OwnedHandle::from_raw_handle(handle.0));
            }
        }
        Ok(())
    }

    pub(crate) fn private_cleanup(&self) -> impl Fn(&std::path::Path) + 'static {
        let processes = self.processes.clone();
        move |_| {
            wait_for_shutdown(processes.take());
        }
    }

    pub(crate) fn track_cookie_store(&self, clear: bool) -> Result<()> {
        if clear {
            if let Some(page) = self.live.borrow().iter().find_map(std::rc::Weak::upgrade) {
                self.track_browser(&page.web)?;
            }
        } else {
            self.processes.borrow_mut().clear();
        }
        self.track_cookies.set(clear);
        Ok(())
    }

    pub(crate) fn clear_cookies_on_exit(&self) -> Result<()> {
        // At LoopDestroyed even the last tab can have been asleep. Do not
        // create a controller just to get a CookieManager, or race its writer.
        ensure!(
            wait_for_shutdown(self.processes.take()),
            "WebView2 is still using the cookie store"
        );
        let root = self
            .data
            .parent()
            .context("missing profile root")?
            .canonicalize()?;
        let profile = root.join("web").join("EBWebView").join("Default");
        for dir in [profile.join("Network"), profile] {
            if !dir.try_exists()? {
                continue;
            }
            ensure!(dir.canonicalize()? == dir, "unexpected cookie directory");
            for name in ["Cookies", "Cookies-journal", "Cookies-wal", "Cookies-shm"] {
                match std::fs::remove_file(dir.join(name)) {
                    Ok(()) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => return Err(e.into()),
                }
            }
        }
        Ok(())
    }
}

pub(super) fn wait_for_shutdown(processes: BrowserProcesses) -> bool {
    // Chromium can still be writing the profile after Controller::Close.
    // Wait for the browser to exit before touching its files.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(12);
    for process in processes.into_values() {
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        // SAFETY: the local OwnedHandle lives through the entire wait.
        if unsafe { WaitForSingleObject(HANDLE(process.as_raw_handle()), left.as_millis() as u32) }
            != WAIT_OBJECT_0
        {
            eprintln!("Bun: WebView2 is still shutting down");
            return false;
        }
    }
    true
}

pub(super) fn parent(window: &DesktopContext, profile: &PageProfile) -> Result<Parent> {
    // The Dioxus shell is a second, local-only WebView. It owns password
    // inputs, so its native password manager and developer tools must be off.
    // SAFETY: all WebView2 calls are made on the owner STA.
    unsafe {
        let settings = window.webview.webview().Settings()?;
        settings.SetAreDevToolsEnabled(false)?;
        let input = settings.cast::<ICoreWebView2Settings4>()?;
        input.SetIsPasswordAutosaveEnabled(false)?;
        input.SetIsGeneralAutofillEnabled(false)?;
        if profile.storage.temporary() {
            let mut raw = PWSTR::null();
            window
                .webview
                .environment()
                .cast::<ICoreWebView2Environment7>()?
                .UserDataFolder(&mut raw)?;
            let actual = PathBuf::from(take_pwstr(raw));
            let root = profile.data.parent().context("missing private root")?;
            ensure!(
                actual.canonicalize()? == root.join("chrome").canonicalize()?,
                "WebView2 did not confirm the temporary shell profile"
            );
            profile.track_browser(&window.webview)?;
        }
    }
    Ok(Parent {
        window: window.window.clone(),
        environment: std::cell::OnceCell::new(),
        first: std::cell::Cell::new(startup::take(&window.window)),
    })
}

pub(super) fn build<'a>(
    parent: &'a Parent,
    builder: WebViewBuilder<'a>,
    first: Option<WebView>,
    view: ViewId,
    events: Events,
    profile: &PageProfile,
    blocked: Arc<AtomicUsize>,
) -> Result<WebView> {
    let policy = profile.policy.clone();
    let isolated = profile
        .storage
        .incognito()
        .then_some(profile.data.as_path());
    let builder = match parent.environment.get().filter(|_| isolated.is_none()) {
        Some(env) => builder.with_environment(env.clone()),
        None => builder,
    };
    let web = match first {
        Some(web) => web,
        None => builder
            .with_visible(false)
            .with_browser_accelerator_keys(false)
            .build_as_child(parent.window.as_ref())?,
    };
    if isolated.is_none() {
        parent.environment.get_or_init(|| web.environment());
    }
    let core = web.webview();
    let private = isolated.is_some();
    // SAFETY: all interfaces are owned by this WebView on the creating STA.
    unsafe {
        if let Some(expected) = isolated {
            let mut raw = PWSTR::null();
            web.environment()
                .cast::<ICoreWebView2Environment7>()?
                .UserDataFolder(&mut raw)?;
            let actual = PathBuf::from(take_pwstr(raw));
            let profile = core.cast::<ICoreWebView2_13>()?.Profile()?;
            let mut enabled = BOOL::default();
            profile.IsInPrivateModeEnabled(&mut enabled)?;
            verify_storage(expected, &actual, enabled.as_bool())?;
        }
        let settings = core.Settings()?;
        settings.SetAreHostObjectsAllowed(false)?;
        settings.SetIsWebMessageEnabled(false)?;
        if let Ok(s) = settings.cast::<ICoreWebView2Settings4>() {
            s.SetIsPasswordAutosaveEnabled(false)?;
            s.SetIsGeneralAutofillEnabled(false)?;
        }
        let mut token = 0;
        downloads::install(&core, view, events.clone())?;
        // WebView2 expands the element inside its own bounds. The host must
        // separately expand the window, including for players inside frames.
        let fullscreen = events.clone();
        core.add_ContainsFullScreenElementChanged(
            &ContainsFullScreenElementChangedEventHandler::create(Box::new(move |source, _| {
                if let Some(source) = source {
                    let mut active = BOOL::default();
                    source.ContainsFullScreenElement(&mut active)?;
                    let _ = fullscreen.send(Event::PageFullscreen(view, active.as_bool()));
                }
                Ok(())
            })),
            &mut token,
        )?;
        // Request the already decoded site icon from WebView2. Bun does not
        // contact an icon provider or revisit bookmarked URLs on startup.
        if let Ok(icons) = core.cast::<ICoreWebView2_15>() {
            let sender = events.clone();
            icons.add_FaviconChanged(
                &FaviconChangedEventHandler::create(Box::new(move |source, _| {
                    let Some(source) = source else { return Ok(()) };
                    let mut raw = PWSTR::null();
                    source.Source(&mut raw)?;
                    let Ok(url) = web_url(&take_pwstr(raw)) else {
                        return Ok(());
                    };
                    let sender = sender.clone();
                    source.cast::<ICoreWebView2_15>()?.GetFavicon(
                        COREWEBVIEW2_FAVICON_IMAGE_FORMAT_PNG,
                        &GetFaviconCompletedHandler::create(Box::new(move |status, stream| {
                            if let (Ok(()), Some(stream)) = (status, stream) {
                                let len = IStream_Size(&stream)?;
                                if (33..=96_000).contains(&len) {
                                    let mut png = vec![0; len as usize];
                                    IStream_Reset(&stream)?;
                                    IStream_Read(&stream, png.as_mut_ptr().cast(), len as u32)?;
                                    let _ = sender.send(Event::Favicon(view, url, png));
                                }
                            }
                            Ok(())
                        })),
                    )
                })),
                &mut token,
            )?;
        }
        let environment = web.environment();
        // WebView2 labels frames and top-level loads alike as DOCUMENT. Remember
        // the top-level target (including redirects) before its request arrives.
        let main = Rc::new(RefCell::new(MainNavigation::default()));
        let navigating = main.clone();
        core.add_NavigationStarting(
            &NavigationStartingEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let mut raw = PWSTR::null();
                args.Uri(&mut raw)?;
                let url = take_pwstr(raw);
                let mut id = 0;
                let mut redirect = BOOL::default();
                args.NavigationId(&mut id)?;
                args.IsRedirected(&mut redirect)?;
                navigating.borrow_mut().start(id, url, redirect.as_bool());
                Ok(())
            })),
            &mut token,
        )?;
        // The legacy filter misses requests made by shared and service workers.
        // Never start a private navigation with incomplete request coverage.
        if let Ok(v22) = core.cast::<ICoreWebView2_22>() {
            v22.AddWebResourceRequestedFilterWithRequestSourceKinds(
                w!("*"),
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
                COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
            )?;
        } else {
            ensure!(
                !private,
                "Private browsing requires a newer WebView2 runtime"
            );
            core.AddWebResourceRequestedFilter(w!("*"), COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL)?;
        }
        let requested = main.clone();
        core.add_WebResourceRequested(
            &WebResourceRequestedEventHandler::create(Box::new(move |source, args| {
                let (Some(source), Some(args)) = (source, args) else {
                    return Ok(());
                };
                let request = args.Request()?;
                let mut raw = PWSTR::null();
                request.Uri(&mut raw)?;
                let url = take_pwstr(raw);
                if !(url.starts_with("https://")
                    || url.starts_with("http://")
                    || url.starts_with("wss://")
                    || url.starts_with("ws://"))
                {
                    return Ok(());
                }
                let mut raw = PWSTR::null();
                source.Source(&mut raw)?;
                let page = take_pwstr(raw);
                let mut context = COREWEBVIEW2_WEB_RESOURCE_CONTEXT::default();
                args.ResourceContext(&mut context)?;
                let kind = match context {
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT
                        if url.split('#').next() != requested.borrow().url.split('#').next() =>
                    {
                        "subdocument"
                    }
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT => "document",
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_SCRIPT => "script",
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_IMAGE => "image",
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_STYLESHEET => "stylesheet",
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FONT => "font",
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_MEDIA => "media",
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_XML_HTTP_REQUEST
                    | COREWEBVIEW2_WEB_RESOURCE_CONTEXT_EVENT_SOURCE
                    | COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FETCH => "xmlhttprequest",
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_WEBSOCKET => "websocket",
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_PING => "ping",
                    _ => "other",
                };
                let mut raw = PWSTR::null();
                request.Method(&mut raw)?;
                let method = take_pwstr(raw);
                if kind == "document" {
                    requested.borrow_mut().request(&method);
                }
                let rules = policy.read();
                if (matches!(kind, "document" | "subdocument") && policy.phishing().blocked(&url))
                    || rules.blocks_request(&url, &page, kind, &method)
                {
                    let denied = environment.CreateWebResourceResponse(
                        None,
                        403,
                        w!("Blocked by Bun"),
                        w!("Cache-Control: no-store"),
                    )?;
                    args.SetResponse(&denied)?;
                    blocked.fetch_add(1, Ordering::Relaxed);
                    return Ok(());
                }
                let headers = request.Headers()?;
                if private {
                    headers.SetHeader(w!("Referer"), w!(""))?;
                }
                if rules.dnt() {
                    headers.SetHeader(w!("DNT"), w!("1"))?;
                    headers.SetHeader(w!("Sec-GPC"), w!("1"))?;
                }
                Ok(())
            })),
            &mut token,
        )?;
        let keys = events.clone();
        web.controller().add_AcceleratorKeyPressed(
            &AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let mut kind = COREWEBVIEW2_KEY_EVENT_KIND::default();
                args.KeyEventKind(&mut kind)?;
                if matches!(
                    kind,
                    COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN
                        | COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN
                ) {
                    let mut code = 0;
                    args.VirtualKey(&mut code)?;
                    if let Some(shortcut) = shortcut(code) {
                        args.SetHandled(true)?;
                        let _ = keys.send(Event::Shortcut(view, shortcut));
                    }
                }
                Ok(())
            })),
            &mut token,
        )?;
        let location = events.clone();
        core.add_SourceChanged(
            &SourceChangedEventHandler::create(Box::new(move |source, args| {
                if let (Some(source), Some(args)) = (source, args) {
                    let mut new_doc = BOOL::default();
                    args.IsNewDocument(&mut new_doc)?;
                    if !new_doc.as_bool() {
                        let mut raw = PWSTR::null();
                        source.Source(&mut raw)?;
                        if let Ok(url) = web_url(&take_pwstr(raw)) {
                            let _ = location.send(Event::Location(view, url));
                        }
                    }
                }
                Ok(())
            })),
            &mut token,
        )?;
        core.add_NavigationCompleted(
            &NavigationCompletedEventHandler::create(Box::new(move |source, args| {
                let (Some(source), Some(args)) = (source, args) else {
                    return Ok(());
                };
                let mut ok = BOOL::default();
                args.IsSuccess(&mut ok)?;
                if ok.as_bool() {
                    if main.borrow().retried {
                        let mut id = 0;
                        if args.NavigationId(&mut id).is_ok() {
                            main.borrow_mut().completed(id);
                        }
                    }
                    let mut raw = PWSTR::null();
                    source.Source(&mut raw)?;
                    if let Ok(url) = web_url(&take_pwstr(raw)) {
                        let _ = events.send(Event::Loaded(view, url));
                    }
                } else {
                    let mut status = COREWEBVIEW2_WEB_ERROR_STATUS::default();
                    args.WebErrorStatus(&mut status)?;
                    if main.borrow().candidate.is_some() {
                        let mut id = 0;
                        let mut http = 0;
                        if args.NavigationId(&mut id).is_ok()
                            && args
                                .cast::<ICoreWebView2NavigationCompletedEventArgs2>()
                                .and_then(|a| a.HttpStatusCode(&mut http))
                                .is_ok()
                            && http == 0
                        {
                            let retry = main.borrow_mut().retry(id, status);
                            if retry.is_some_and(|url| source.Navigate(&HSTRING::from(url)).is_ok())
                            {
                                return Ok(());
                            }
                        }
                    }
                    if status == COREWEBVIEW2_WEB_ERROR_STATUS_CONNECTION_ABORTED {
                        // WebView2 sends this before DownloadStarting for
                        // attachments, even when the response is successful.
                        let _ = events.send(Event::Interrupted(view));
                    } else if status != COREWEBVIEW2_WEB_ERROR_STATUS_OPERATION_CANCELED {
                        let _ = events.send(Event::Failed(
                            view,
                            format!("WebView2 navigation failed (status {})", status.0),
                        ));
                    }
                }
                Ok(())
            })),
            &mut token,
        )?;
    }
    deny_permissions(&web)?;
    Ok(web)
}

// Wry's new-window callback omits IsUserInitiated. Handle the request on
// the WebView thread, sending allowed destinations to the normal tab queue.
pub(super) fn handle_popups(
    web: &WebView,
    opened: Option<tokio::sync::mpsc::Sender<String>>,
    policy: Policy,
    blocked: Arc<AtomicUsize>,
) -> Result<()> {
    // SAFETY: the WebView and event arguments stay on their creating STA.
    unsafe {
        let mut token = 0;
        web.webview().add_NewWindowRequested(
            &NewWindowRequestedEventHandler::create(Box::new(move |source, args| {
                let (Some(source), Some(args)) = (source, args) else {
                    return Ok(());
                };
                args.SetHandled(true)?;
                let Some(opened) = &opened else { return Ok(()) };
                let mut raw = PWSTR::null();
                args.Uri(&mut raw)?;
                let Ok(url) = web_url(&take_pwstr(raw)) else {
                    return Ok(());
                };
                let mut raw = PWSTR::null();
                source.Source(&mut raw)?;
                let page = take_pwstr(raw);
                let mut user = BOOL::default();
                args.IsUserInitiated(&mut user)?;
                if policy.read().blocks_popup(&url, &page, user.as_bool()) {
                    blocked.fetch_add(1, Ordering::Relaxed);
                } else {
                    let _ = opened.try_send(url);
                }
                Ok(())
            })),
            &mut token,
        )?;
    }
    Ok(())
}

pub(super) fn popup<'a>(parent: &'a Parent, builder: WebViewBuilder<'a>) -> Result<WebView> {
    let web = builder.build_as_child(parent.window.as_ref())?;
    deny_permissions(&web)?;
    Ok(web)
}

fn deny_permissions(web: &WebView) -> Result<()> {
    let mut token = 0;
    // SAFETY: the WebView and event handler are owned by the UI thread.
    unsafe {
        web.webview().add_PermissionRequested(
            &PermissionRequestedEventHandler::create(Box::new(|_, args| {
                if let Some(args) = args {
                    args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY)?;
                }
                Ok(())
            })),
            &mut token,
        )?;
    }
    Ok(())
}

fn shortcut(key: u32) -> Option<Shortcut> {
    let name = match key {
        0x09 => "Tab",
        0x1b => "Escape",
        0x25 => "ArrowLeft",
        0x27 => "ArrowRight",
        0x72 => "F3",
        0x74 => "F5",
        0x79 => "F10",
        0x7a => "F11",
        0xbc => "Comma",
        0xbb | 0x6b => "Equal",
        0xbd | 0x6d => "Minus",
        0x30..=0x39 | 0x41..=0x5a => &char::from_u32(key)?.to_string(),
        _ => return None,
    };
    // SAFETY: reads the keyboard state of the STA currently dispatching the event.
    unsafe {
        Shortcut::from_key(
            name,
            GetKeyState(VK_CONTROL.0.into()) < 0,
            GetKeyState(VK_SHIFT.0.into()) < 0,
            GetKeyState(VK_MENU.0.into()) < 0,
        )
    }
}

pub(super) fn playing_audio(web: &WebView) -> bool {
    let mut playing = BOOL::default();
    // SAFETY: the BOOL lives until this synchronous WebView2 call returns.
    unsafe {
        web.webview()
            .cast::<ICoreWebView2_8>()
            .and_then(|v| v.IsDocumentPlayingAudio(&mut playing))
            .is_err()
            || playing.as_bool()
    }
}

pub(super) fn place(web: &WebView, r: Rect) -> Result<()> {
    Ok(web.set_bounds(bounds(r))?)
}

pub(super) fn navigate(web: &WebView, direction: Navigation) -> Result<()> {
    let core = web.webview();
    let mut allowed = BOOL::default();
    // SAFETY: synchronous calls made on the GUI thread with a valid BOOL out pointer.
    unsafe {
        match direction {
            Navigation::Back => {
                core.CanGoBack(&mut allowed)?;
                ensure!(allowed.as_bool(), "no previous page");
                core.GoBack()?;
            }
            Navigation::Forward => {
                core.CanGoForward(&mut allowed)?;
                ensure!(allowed.as_bool(), "no next page");
                core.GoForward()?;
            }
            Navigation::Stop => core.Stop()?,
            Navigation::Reload => core.Reload()?,
        }
    }
    Ok(())
}

pub(super) fn capture(web: &WebView, done: Completion) -> Result<()> {
    // SAFETY: CapturePreview owns a reference to its callback. The cloned stream
    // lives through completion and is read into an exactly sized, bounded Vec.
    unsafe {
        let stream = SHCreateMemStream(None).context("could not create capture stream")?;
        let output = stream.clone();
        let callback = CapturePreviewCompletedHandler::create(Box::new(move |status| {
            done.finish((|| -> Result<Output> {
                status?;
                let length = IStream_Size(&output)?;
                ensure!(
                    (33..=10 * 1024 * 1024).contains(&length),
                    "unexpected PNG size: {length}"
                );
                let mut data = vec![0; length as usize];
                IStream_Reset(&output)?;
                IStream_Read(&output, data.as_mut_ptr().cast(), length as u32)?;
                Ok(Output::Png(data))
            })());
            Ok(())
        }));
        web.webview().CapturePreview(
            COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG,
            &stream,
            &callback,
        )?;
    }
    Ok(())
}
