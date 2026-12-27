use super::{Event, Events, Navigation, Page, Rect, Renderer, Reply, ViewId, Viewport};
use crate::{profile::SiteData, shield::Policy};
use anyhow::{anyhow, bail, ensure, Context, Result};
use bun_automation::{web_url, Output};
use bun_transfer::StoredCookie;
use dioxus_desktop::{
    tao::dpi::{PhysicalPosition, PhysicalSize},
    DesktopContext,
};
use serde_json::Value;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::{
    cell::RefCell,
    path::PathBuf,
    rc::Rc,
    sync::{Arc, Mutex},
};
use wry::{PageLoadEvent, WebContext, WebView, WebViewBuilder};

#[cfg_attr(target_os = "linux", path = "linux.rs")]
#[cfg_attr(target_os = "macos", path = "macos.rs")]
#[cfg_attr(windows, path = "windows.rs")]
mod platform;
mod popup;
pub(crate) use popup::PopupHost;

/// Disable background browser services on both the isolated chrome profile
/// and the page profile. The Windows release ships a private Fixed Version.
pub const WEBVIEW_ARGS: &str = "--disable-background-networking --disable-component-update \
    --disable-sync --no-first-run --no-default-browser-check --disable-breakpad \
    --disable-crash-reporter --metrics-recording-only --disable-pings --disable-background-mode \
    --disable-domain-reliability --disable-client-side-phishing-detection \
    --force-webrtc-ip-handling-policy=disable_non_proxied_udp \
    --disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,AutofillServerCommunication,MediaRouter,OptimizationHints,Translate,InterestFeedContentSuggestions";

/// WebView2 can preconnect to the system proxy for an intercepted URL such
/// as dioxus.index.html. The shell and extension popups use local resources;
/// only the Dioxus event socket needs a network address. Page views keep
/// their own routing policy.
#[cfg(windows)]
pub(crate) fn local_webview_args() -> String {
    format!(
        r#"{WEBVIEW_ARGS} --no-proxy-server --dns-prefetch-disable --host-resolver-rules="MAP * ~NOTFOUND, EXCLUDE 127.0.0.1""#
    )
}

#[cfg(windows)]
pub(crate) fn set_visibility(web: &WebView, visible: bool) -> Result<()> {
    use wry::{MemoryUsageLevel, WebViewExtWindows};
    web.set_visible(visible)?;
    // Older system runtimes may not support the memory target.
    let level = if visible {
        MemoryUsageLevel::Normal
    } else {
        MemoryUsageLevel::Low
    };
    let _ = web.set_memory_usage_level(level);
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum PageStorage {
    Persistent,
    TemporaryAutomation,
    Private,
}

impl PageStorage {
    fn temporary(self) -> bool {
        self != Self::Persistent
    }

    fn incognito(self) -> bool {
        // Wry ignores the supplied WebContext in GTK incognito mode. MCP
        // needs a shared jar inside its own temporary directory. Explicit
        // private and disposable pages always require engine isolation.
        match self {
            Self::Persistent => false,
            Self::TemporaryAutomation => !cfg!(target_os = "linux"),
            Self::Private => true,
        }
    }
}

/// Shared by the content views of all windows, never the trusted shell.
pub(crate) struct PageProfile {
    data: PathBuf,
    context: RefCell<Option<WebContext>>,
    pending: RefCell<SiteData>,
    import_revision: std::cell::Cell<u64>,
    writes: RefCell<std::collections::HashMap<String, std::rc::Weak<()>>>,
    live: RefCell<Vec<std::rc::Weak<SystemPage>>>,
    pub(crate) cleanups: Rc<DisposableCleanups>,
    #[cfg(target_os = "linux")]
    linux: platform::Shared,
    #[cfg(target_os = "macos")]
    store_id: Option<[u8; 16]>,
    storage: PageStorage,
    pub policy: Policy,
    #[cfg(windows)]
    pub restrict_cookies: bool,
    #[cfg(windows)]
    processes: Rc<RefCell<platform::BrowserProcesses>>,
    #[cfg(windows)]
    track_cookies: std::cell::Cell<bool>,
    proxy: Option<u16>,
}

#[cfg(all(test, target_arch = "x86_64", any(windows, target_os = "linux")))]
#[tokio::test]
async fn only_rejected_cookies_wait_for_another_view() {
    let profile = PageProfile::new(
        PathBuf::new(),
        PageStorage::Private,
        Policy::new(&Default::default(), vec![]),
        None,
    );
    let cookie = |name: &str| StoredCookie {
        name: name.into(),
        value: "fixture".into(),
        domain: "example.test".into(),
        path: "/".into(),
        secure: true,
        httponly: true,
        expires: None,
        same_site: None,
    };
    let import = |cookies| {
        profile.restore_sites(SiteData {
            cookies,
            ..Default::default()
        })
    };
    import(vec![cookie("ok"), cookie("retry")]);
    assert!(!profile.apply_cookies(|c| c.name == "ok"));
    assert_eq!(
        profile.capture_sites(true).await.unwrap().cookies,
        [cookie("retry")]
    );
    assert!(profile.apply_cookies(|c| c.name == "retry"));
    assert!(profile
        .capture_sites(true)
        .await
        .unwrap()
        .cookies
        .is_empty());
    // GTK may run the main loop in a synchronous cookie setter.
    import(vec![cookie("old"), cookie("stale")]);
    profile.apply_cookies(|c| {
        assert_eq!(c.name, "old");
        import(vec![cookie("new")]);
        false
    });
    assert!(profile
        .capture_sites(false)
        .await
        .unwrap()
        .cookies
        .is_empty());
    assert_eq!(
        profile.capture_sites(true).await.unwrap().cookies,
        [cookie("new")]
    );
}

impl PageProfile {
    pub fn new(
        data: PathBuf,
        storage: PageStorage,
        policy: Policy,
        proxy: Option<u16>,
        #[cfg(target_os = "macos")] store_id: Option<[u8; 16]>,
    ) -> Rc<Self> {
        #[cfg(windows)]
        let restrict_cookies = policy.read().restrict_cookies();
        Rc::new(Self {
            #[cfg(windows)]
            restrict_cookies,
            #[cfg(windows)]
            processes: Rc::default(),
            #[cfg(windows)]
            track_cookies: Default::default(),
            data,
            context: RefCell::default(),
            pending: RefCell::default(),
            import_revision: std::cell::Cell::new(0),
            writes: RefCell::default(),
            live: RefCell::default(),
            cleanups: Rc::default(),
            #[cfg(target_os = "linux")]
            linux: platform::Shared::default(),
            #[cfg(target_os = "macos")]
            store_id,
            storage,
            policy,
            proxy,
        })
    }

    pub fn update_policy(
        &self,
        settings: &bun_core::settings::Settings,
        extra: Vec<String>,
        force: bool,
    ) {
        if !self.policy.update(settings, extra, force) {
            return;
        }
        // Change just Shield's stylesheet, without reloading pages, replaying
        // extension scripts or waking suspended tabs in other windows.
        for page in self.live.borrow().iter().filter_map(std::rc::Weak::upgrade) {
            let Ok(url) = page.web.url() else { continue };
            if let Ok(url) = web_url(&url) {
                let script = self.policy.read().cosmetic_script(&url);
                let _ = page.web.evaluate_script(&script);
            }
        }
    }

    /// Ask one live document per origin, across all windows. Do not visit
    /// sleeping tabs. A page may lie about storage, never about its origin.
    pub async fn capture_sites(&self, include_cookies: bool) -> Result<SiteData> {
        let pages: Vec<_> = self
            .live
            .borrow()
            .iter()
            .filter_map(std::rc::Weak::upgrade)
            .collect();
        // An imported origin may still be asleep or have rejected a write.
        // Preserve the imported values until the WebView acknowledges them.
        let revision = self.import_revision.get();
        let mut sites = if include_cookies {
            self.pending.borrow().clone()
        } else {
            SiteData {
                local_storage: self.pending.borrow().local_storage.clone(),
                ..Default::default()
            }
        };
        if let Some(page) = pages.first().filter(|_| include_cookies) {
            let mut live = page.cookies()?;
            if !sites.cookies.is_empty() {
                fn key(c: &StoredCookie) -> (&str, &str, &str) {
                    (&c.domain, &c.path, &c.name)
                }
                let waiting: std::collections::HashSet<_> = sites.cookies.iter().map(key).collect();
                live.retain(|c| !waiting.contains(&key(c)));
            }
            sites.cookies.append(&mut live);
        }
        let mut total = serde_json::to_vec(&sites.local_storage)?.len();
        for page in pages {
            let Ok(url) = web_url(&page.web.url()?) else {
                continue;
            };
            let origin = url::Url::parse(&url)?.origin().ascii_serialization();
            if sites.local_storage.contains_key(&origin) {
                continue;
            }
            let (send, recv) = tokio::sync::oneshot::channel();
            let script = format!(
                r#"(()=>{{
                if(location.origin!=={}) throw Error('origin changed');
                const store=window.localStorage, rows=[];
                if(store.length>10000) throw Error('too many storage keys');
                for(let i=0;i<store.length;i++){{ const k=store.key(i); rows.push([k,store.getItem(k)]) }}
                return rows
            }})()"#,
                serde_json::json!(origin)
            );
            page.evaluate(&script, send);
            let Output::Json(values) =
                tokio::time::timeout(std::time::Duration::from_secs(8), recv).await???
            else {
                bail!("invalid storage response")
            };
            ensure!(page.web.url()? == url, "page moved during snapshot");
            total += serde_json::to_vec(&values)?.len();
            ensure!(
                total <= 32 * 1024 * 1024,
                "snapshot local storage exceeds 32 MiB"
            );
            let rows: Vec<(String, String)> = serde_json::from_value(values)?;
            if !rows.is_empty() {
                sites.local_storage.insert(origin, rows);
            }
        }
        ensure!(
            self.import_revision.get() == revision,
            "snapshot changed during export"
        );
        Ok(sites)
    }

    pub fn restore_sites(&self, sites: SiteData) {
        self.import_revision
            .set(self.import_revision.get().wrapping_add(1));
        self.writes.borrow_mut().clear();
        self.pending.replace(sites);
    }

    fn apply_cookies(&self, mut write: impl FnMut(&StoredCookie) -> bool) -> bool {
        // Wry may dispatch nested GTK events. Do not borrow the pending
        // data while calling the engine or overwrite a more recent import.
        let revision = self.import_revision.get();
        let mut waiting = self.pending.borrow().cookies.clone();
        waiting.retain(|c| self.import_revision.get() == revision && !write(c));
        if self.import_revision.get() != revision {
            return true;
        }
        let complete = waiting.is_empty();
        self.pending.borrow_mut().cookies = waiting;
        complete
    }

    /// Recheck the origin inside the document in case a redirect raced us.
    pub fn storage_script(&self, url: &str) -> Option<(String, String)> {
        let sites = self.pending.borrow();
        if sites.local_storage.is_empty() {
            return None;
        }
        let origin = url::Url::parse(url).ok()?.origin().ascii_serialization();
        let rows = sites.local_storage.get(&origin)?;
        let script = format!(
            r#"(()=>{{
                if(location.origin!=={})return false;
                const store=window.localStorage;
                for(const [k,v] of {}){{
                    store.setItem(k,v);
                    if(store.getItem(k)!==v)return false;
                }}
                return true
            }})()"#,
            serde_json::json!(origin),
            serde_json::json!(rows)
        );
        Some((origin, script))
    }

    /// A failed, cancelled or superseded write must not consume the import.
    /// The weak entry expires even if the initiating window goes away.
    pub fn apply_storage(
        self: &Rc<Self>,
        url: &str,
        page: &dyn Page,
    ) -> Option<impl std::future::Future<Output = Result<()>> + 'static> {
        let (origin, script) = self.storage_script(url)?;
        let ticket = Rc::new(());
        {
            let mut writes = self.writes.borrow_mut();
            if writes.get(&origin).is_some_and(|w| w.strong_count() > 0) {
                return None;
            }
            writes.insert(origin.clone(), Rc::downgrade(&ticket));
        }
        let (reply, result) = tokio::sync::oneshot::channel();
        page.evaluate(&script, reply);
        let profile = self.clone();
        Some(async move {
            let response = tokio::time::timeout(std::time::Duration::from_secs(8), result).await;
            let mut writes = profile.writes.borrow_mut();
            if !writes
                .get(&origin)
                .is_some_and(|w| w.ptr_eq(&Rc::downgrade(&ticket)))
            {
                // A newer snapshot owns this origin now.
                return Ok(());
            }
            writes.remove(&origin);
            ensure!(
                matches!(response???, Output::Json(Value::Bool(true))),
                "site storage was not restored"
            );
            profile.pending.borrow_mut().local_storage.remove(&origin);
            Ok(())
        })
    }
}

pub(crate) type PageSetup = Box<dyn Fn(&WebView, ViewId)>;

pub struct SystemRenderer {
    parent: Rc<platform::Parent>,
    profile: Rc<PageProfile>,
    events: Events,
    opened: tokio::sync::mpsc::Sender<String>,
    setup: PageSetup,
}

impl SystemRenderer {
    pub(crate) fn new(
        window: &DesktopContext,
        profile: Rc<PageProfile>,
        events: Events,
        opened: tokio::sync::mpsc::Sender<String>,
        setup: PageSetup,
    ) -> Result<Self> {
        Ok(Self {
            parent: Rc::new(platform::parent(
                window,
                #[cfg(any(windows, target_os = "linux"))]
                &profile,
            )?),
            profile,
            events,
            opened,
            setup,
        })
    }
}

pub(super) fn bounds(r: Rect) -> wry::Rect {
    wry::Rect {
        position: PhysicalPosition::new(r.x, r.y).into(),
        size: PhysicalSize::new(r.w.max(1) as u32, r.h.max(1) as u32).into(),
    }
}

impl Renderer for SystemRenderer {
    fn create(&mut self, view: ViewId, url: &str, viewport: Viewport) -> Result<Rc<dyn Page>> {
        self.create_in(view, url, viewport, None)
    }

    #[cfg(any(windows, target_os = "linux"))]
    fn create_disposable(
        &mut self,
        view: ViewId,
        url: &str,
        viewport: Viewport,
    ) -> Result<Rc<dyn Page>> {
        let dir = crate::isolation::PrivateDir::create()?;
        let profile = PageProfile::new(
            dir.path().join("web"),
            PageStorage::Private,
            self.profile.policy.clone(),
            self.profile.proxy,
        );
        self.create_in(
            view,
            url,
            viewport,
            Some(Disposable {
                profile,
                dir: Some(dir),
                cleanups: self.profile.cleanups.clone(),
            }),
        )
    }
}

struct Disposable {
    profile: Rc<PageProfile>,
    dir: Option<crate::isolation::PrivateDir>,
    cleanups: Rc<DisposableCleanups>,
}

// Tao exits the process when the last window closes, without draining Tokio.
// Each worker holds a sender until deletion finishes. A single deadline covers
// all tabs and no channel is allocated unless a disposable view was created.
#[derive(Default)]
pub(crate) struct DisposableCleanups {
    pending: RefCell<Option<(std::sync::mpsc::Sender<()>, std::sync::mpsc::Receiver<()>)>>,
}

impl DisposableCleanups {
    fn schedule(&self, cleanup: impl FnOnce() + Send + 'static) {
        let guard = self
            .pending
            .borrow_mut()
            .get_or_insert_with(std::sync::mpsc::channel)
            .0
            .clone();
        tokio::task::spawn_blocking(move || {
            cleanup();
            drop(guard);
        });
    }

    pub(crate) fn finish(&self) {
        if let Some((sender, done)) = self.pending.take() {
            drop(sender);
            let limit = std::time::Duration::from_secs(if cfg!(windows) { 23 } else { 4 });
            if done.recv_timeout(limit) == Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
                eprintln!("Bun: disposable cleanup deferred until next launch");
            }
        }
    }
}

impl Drop for Disposable {
    fn drop(&mut self) {
        // A WebView2 process may keep its files open briefly after Close.
        // Never block the GUI thread while waiting for it.
        if let Some(dir) = self.dir.take() {
            #[cfg(windows)]
            let processes = self.profile.processes.take();
            self.cleanups.schedule(move || {
                #[cfg(windows)]
                platform::wait_for_shutdown(processes);
                dir.cleanup()
            });
        }
    }
}

impl PageProfile {
    fn page_builder<'a>(
        &self,
        context: &'a mut Option<WebContext>,
        area: Rect,
        single: bool,
        target: impl Fn() -> Option<(ViewId, Events)> + Clone + 'static,
        #[cfg(not(windows))] opened: tokio::sync::mpsc::Sender<String>,
        count: Arc<AtomicUsize>,
    ) -> WebViewBuilder<'a> {
        let incognito = self.storage.incognito();
        if context.is_none() {
            self.policy.prepare();
            if !cfg!(target_os = "linux") || !incognito {
                *context = Some(WebContext::new(Some(self.data.clone())));
            }
        }
        // Wry defaults to accepting downloads. On GTK that installs the first
        // decide-destination handler and saves files before Bun can veto them.
        // Leave destination selection to the platform handlers below.
        let builder = WebViewBuilder::new_with_attributes(wry::WebViewAttributes {
            context: context.as_mut(),
            download_started_handler: None,
            ..Default::default()
        })
        .with_bounds(bounds(area))
        .with_incognito(incognito)
        .with_autoplay(false)
        .with_clipboard(false)
        .with_devtools(false)
        .with_focused(false);
        // Never install a page-visible global just to track edits. Pages that
        // cannot be discarded do not need even these listeners.
        let builder = if single || (cfg!(target_os = "linux") && incognito) {
            builder
        } else {
            builder.with_initialization_script_for_main_only(
                r#"(()=>{
                    const clean = e => e.preventDefault();
                    const dirty = () => removeEventListener("bun:unedited", clean, true);
                    addEventListener("bun:unedited", clean, true);
                    addEventListener("input", dirty, {capture:true,once:true});
                    addEventListener("change", dirty, {capture:true,once:true});
                })()"#,
                false,
            )
        };
        // GTK also routes download links through the navigation policy.
        #[cfg(not(target_os = "linux"))]
        let builder = {
            let db = self.policy.phishing().clone();
            let notify = target.clone();
            builder.with_navigation_handler(move |url| {
                if db.blocked(&url) {
                    if let Some((view, events)) = notify() {
                        let _ = events.send(Event::Failed(view, crate::phishing::BLOCKED.into()));
                    }
                    return false;
                }
                web_url(&url).is_ok()
            })
        };
        #[cfg(windows)]
        let builder = {
            use wry::WebViewBuilderExtWindows;
            let mut args=match self.proxy{
                Some(port)=>format!("{WEBVIEW_ARGS} --proxy-server=socks5://127.0.0.1:{port} --proxy-bypass-list=<-loopback> --disable-quic --dns-prefetch-disable --host-resolver-rules=\"MAP * ~NOTFOUND, EXCLUDE 127.0.0.1\""),
                None=>WEBVIEW_ARGS.into(),
            };
            // Removing the outgoing Cookie header does not stop third-party
            // frames from reading document.cookie. Apply the engine policy to
            // the entire content environment, including SameSite=None cookies.
            if self.restrict_cookies {
                args.push_str(" --test-third-party-cookie-phaseout");
            }
            let builder = if incognito {
                args.push_str(" --disable-blink-features=WebRTC --disable-quic --dns-prefetch-disable --no-referrers");
                // Chromium's IP handling policy alone does not remove ICE.
                builder.with_initialization_script_for_main_only(r#"(()=>{
                    for (const name of ['RTCPeerConnection','webkitRTCPeerConnection','RTCIceCandidate','RTCDataChannel','RTCSessionDescription']) {
                        try { Object.defineProperty(globalThis,name,{value:undefined,writable:false,configurable:false}); } catch {}
                    }
                })()"#, false)
            } else {
                builder
            };
            builder.with_additional_browser_args(&args)
        };
        let titles = target.clone();
        // WebView2 supplies the user gesture and opener in its native handler.
        #[cfg(not(windows))]
        let (builder, committed) = {
            let opener = Arc::new(Mutex::new(String::new()));
            let committed = opener.clone();
            let policy = self.policy.clone();
            let blocked = count.clone();
            let builder = builder.with_new_window_req_handler(move |url, _| {
                if single {
                    return wry::NewWindowResponse::Deny;
                }
                if let Ok(url) = web_url(&url) {
                    let page = opener.lock().unwrap_or_else(|e| e.into_inner()).clone();
                    if policy.read().blocks(&url, &page, "popup") {
                        blocked.fetch_add(1, Ordering::Relaxed);
                    } else {
                        let _ = opened.try_send(url);
                    }
                }
                wry::NewWindowResponse::Deny
            });
            (builder, committed)
        };
        builder
            .with_document_title_changed_handler(move |title| {
                if let Some((view, events)) = titles() {
                    let _ = events.send(Event::Title(view, title.chars().take(512).collect()));
                }
            })
            .with_on_page_load_handler(move |event, url| {
                if web_url(&url).is_err() {
                    return;
                }
                let Some((view, events)) = target() else {
                    return;
                };
                let _ = events.send(match event {
                    PageLoadEvent::Started => {
                        #[cfg(not(windows))]
                        {
                            *committed.lock().unwrap_or_else(|e| e.into_inner()) = url.clone();
                        }
                        count.store(0, Ordering::Relaxed);
                        Event::Started(view, url)
                    }
                    // WebView2 also reports this callback for network errors.
                    // Its native NavigationCompleted exposes the actual result.
                    #[cfg(any(windows, target_os = "linux"))]
                    PageLoadEvent::Finished => return,
                    #[cfg(target_os = "macos")]
                    PageLoadEvent::Finished => Event::Loaded(view, url),
                });
            })
    }
}

impl SystemRenderer {
    fn create_in(
        &self,
        view: ViewId,
        url: &str,
        viewport: Viewport,
        disposable: Option<Disposable>,
    ) -> Result<Rc<dyn Page>> {
        let area = viewport.bounds;
        let url = web_url(url)?;
        let single = disposable.is_some();
        let profile = disposable.as_ref().map_or(&self.profile, |d| &d.profile);
        let mut context = profile
            .context
            .try_borrow_mut()
            .context("another page is opening")?;
        #[cfg(windows)]
        let first = if profile.storage.temporary() {
            None
        } else {
            self.parent.take_first(view, &self.events, area)
        };
        #[cfg(windows)]
        let (first, blocked) = match first {
            Some((web, count)) => (Some(web), count),
            None => (None, Arc::default()),
        };
        #[cfg(not(windows))]
        let blocked = Arc::new(AtomicUsize::new(0));
        let events = self.events.clone();
        let builder = profile.page_builder(
            &mut context,
            area,
            single,
            move || Some((view, events.clone())),
            #[cfg(not(windows))]
            self.opened.clone(),
            blocked.clone(),
        );
        #[cfg(target_os = "macos")]
        let downloads = self.events.clone();
        #[cfg(target_os = "macos")]
        let builder = builder.with_download_started_handler(move |url, path| {
            if let Ok(url) = web_url(&url) {
                let _ = downloads.send(Event::Download {
                    view,
                    url,
                    hint: path.clone(),
                    transfer: None,
                });
            }
            false
        });
        #[cfg(not(windows))]
        let builder = match profile.proxy {
            Some(port) => builder.with_proxy_config(wry::ProxyConfig::Socks5(wry::ProxyEndpoint {
                host: "127.0.0.1".into(),
                port: port.to_string(),
            })),
            None => builder,
        };
        #[cfg(target_os = "macos")]
        let builder = {
            use wry::WebViewBuilderExtDarwin;
            match profile.store_id {
                Some(id) => builder.with_data_store_identifier(id),
                None => builder.with_incognito(true),
            }
        };
        let web = platform::build(
            &self.parent,
            builder,
            #[cfg(windows)]
            first,
            view,
            self.events.clone(),
            #[cfg(not(windows))]
            profile.policy.clone(),
            #[cfg(any(windows, target_os = "linux"))]
            profile,
            blocked.clone(),
        )?;
        #[cfg(windows)]
        let corners = platform::Corners::default();
        #[cfg(windows)]
        {
            if profile.storage.temporary() || profile.track_cookies.get() {
                profile.track_browser(&web)?;
            }
            corners.place(&web, viewport);
            web.set_visible(true)?;
            platform::handle_popups(
                &web,
                (!single).then(|| self.opened.clone()),
                profile.policy.clone(),
                blocked.clone(),
            )?;
        }
        (self.setup)(&web, view);
        let accepted = profile.apply_cookies(|item| {
            use wry::cookie::{Cookie, SameSite};
            let mut cookie = Cookie::build((item.name.as_str(), item.value.as_str()))
                .domain(item.domain.as_str())
                .path(item.path.as_str())
                .secure(item.secure)
                .http_only(item.httponly);
            if let Some(expires) = item
                .expires
                .and_then(|s| time::OffsetDateTime::from_unix_timestamp(s).ok())
            {
                cookie = cookie.expires(expires);
            }
            if let Some(site) = &item.same_site {
                cookie = cookie.same_site(match site.to_lowercase().as_str() {
                    "strict" => SameSite::Strict,
                    "none" | "norestriction" => SameSite::None,
                    _ => SameSite::Lax,
                });
            }
            web.set_cookie(&cookie.build()).is_ok()
        });
        if !accepted {
            let _ = self.events.send(Event::RestoreFailed(
                "Some cookies were rejected. Bun will retry when a new page view opens.",
            ));
        }
        // Install platform permission and resource handlers before navigation.
        web.load_url(&url)?;
        drop(context);
        let page = Rc::new(SystemPage {
            #[cfg(windows)]
            corners,
            #[cfg(windows)]
            visible: std::cell::Cell::new(true),
            web,
            blocked,
            _disposable: disposable,
        });
        if single {
            return Ok(page);
        }
        let profile = &self.profile;
        let mut pages = profile.live.borrow_mut();
        pages.retain(|entry| entry.strong_count() > 0);
        pages.push(Rc::downgrade(&page));
        Ok(page)
    }
}

struct SystemPage {
    #[cfg(windows)]
    corners: platform::Corners,
    #[cfg(windows)]
    visible: std::cell::Cell<bool>,
    web: WebView,
    blocked: Arc<AtomicUsize>,
    _disposable: Option<Disposable>,
}

/// WebView callbacks are asynchronous. A submission error and a completion
/// race to answer the same request; a closed receiver just means cancellation.
#[derive(Clone)]
struct Completion(Arc<Mutex<Option<Reply>>>);

impl Completion {
    fn new(reply: Reply) -> Self {
        Self(Arc::new(Mutex::new(Some(reply))))
    }

    fn finish(&self, value: Result<Output>) {
        if let Some(reply) = self.0.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = reply.send(value);
        }
    }
}

fn decode_response(raw: &str) -> Result<Output> {
    // Wry on WebKitGTK supplies an empty string on a native evaluation
    // failure. Even a JavaScript null in our wrapper is a JSON object.
    ensure!(
        !raw.is_empty(),
        bun_automation::PageNotReady::NoScriptResult
    );
    ensure!(raw.len() <= 8 * 1024 * 1024, "page result exceeds 8 MiB");
    let mut response: Value = serde_json::from_str(raw).context("invalid script result")?;
    if let Some(message) = response["error"].as_str() {
        bail!("JavaScript: {message}");
    }
    let value = response
        .get_mut("value")
        .context("script returned no value (syntax or serialization error)")?;
    Ok(Output::Json(value.take()))
}

impl Page for SystemPage {
    fn load(&self, url: &str) -> Result<()> {
        self.web.load_url(&web_url(url)?)?;
        Ok(())
    }

    fn navigate(&self, direction: Navigation) -> Result<()> {
        match direction {
            Navigation::Reload => Ok(self.web.reload()?),
            other => platform::navigate(&self.web, other),
        }
    }

    fn place(&self, viewport: Option<Viewport>) -> Result<()> {
        let viewport = viewport.filter(|v| !v.bounds.is_empty());
        if let Some(viewport) = viewport {
            platform::place(&self.web, viewport.bounds)?;
            #[cfg(windows)]
            self.corners.place(&self.web, viewport);
        }
        #[cfg(windows)]
        {
            // Moving a split divider changes bounds, not visibility or memory policy.
            let visible = viewport.is_some();
            if self.visible.get() != visible {
                set_visibility(&self.web, visible)?;
                self.visible.set(visible);
                if !visible {
                    self.corners.clear();
                }
            }
        }
        #[cfg(not(windows))]
        self.web.set_visible(viewport.is_some())?;
        Ok(())
    }

    fn focus(&self) -> Result<()> {
        Ok(self.web.focus()?)
    }

    fn zoom(&self, scale: f64) -> Result<()> {
        Ok(self.web.zoom(scale)?)
    }
    fn print(&self) -> Result<()> {
        Ok(self.web.print()?)
    }
    fn playing_audio(&self) -> bool {
        platform::playing_audio(&self.web)
    }
    fn blocked(&self) -> usize {
        self.blocked.load(Ordering::Relaxed)
    }
    fn cookies(&self) -> Result<Vec<StoredCookie>> {
        Ok(self
            .web
            .cookies()?
            .iter()
            .filter_map(|c| {
                Some(StoredCookie {
                    name: c.name().into(),
                    value: c.value().into(),
                    domain: c.domain()?.into(),
                    path: c.path().unwrap_or("/").into(),
                    secure: c.secure().unwrap_or(false),
                    httponly: c.http_only().unwrap_or(false),
                    expires: c.expires_datetime().map(|t| t.unix_timestamp()),
                    same_site: c.same_site().map(|s| s.to_string()),
                })
            })
            .collect())
    }

    #[cfg(target_os = "linux")]
    fn restrict_cookies(&self, enabled: bool) {
        platform::cookie_policy(&self.web, enabled);
    }

    fn evaluate(&self, expression: &str, reply: Reply) {
        let result = Completion::new(reply);
        let callback = result.clone();
        // A synchronous expression avoids exposing an IPC object to arbitrary
        // pages. Serialization errors and exceptions are returned to the caller.
        let script = format!(
            "(()=>{{try{{const v=(\n{expression}\n);if(v&&typeof v.then==='function')throw Error('Promise returned; use wait_for');\
             const r={{value:v??null}};if(JSON.stringify(r).length>6000000)throw Error('result too large');return r;\
             }}catch(e){{return {{error:String(e).slice(0,2048)}}}}}})()"
        );
        if let Err(e) = self.web.evaluate_script_with_callback(&script, move |raw| {
            callback.finish(decode_response(&raw));
        }) {
            result.finish(Err(anyhow!("could not execute script: {e}")));
        }
    }

    fn inject(&self, script: &str) {
        // Shield and extension scripts never return data to the host. Avoid
        // copying the entire script into the MCP JSON response wrapper.
        let _ = self.web.evaluate_script(script);
    }

    fn screenshot(&self, reply: Reply) {
        let result = Completion::new(reply);
        if let Err(error) = platform::capture(&self.web, result.clone()) {
            result.finish(Err(error));
        }
    }
}
