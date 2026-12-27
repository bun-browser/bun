use super::*;
use dioxus_desktop::wry::{WebViewBuilderExtUnix, WebViewExtUnix};
use gtk::prelude::*;
use std::path::Path;
use webkit2gtk::{
    CacheModel, LoadEvent, PermissionRequestExt, SettingsExt, SnapshotOptions, SnapshotRegion,
    WebContextExt, WebViewExt, WebsiteDataManager, WebsiteDataManagerExt,
    WebsiteDataManagerExtManual, WebsiteDataTypes,
};

#[path = "linux/downloads.rs"]
mod downloads;
#[path = "gtk_filter.rs"]
mod gtk_filter;

pub(super) type Parent = gtk::Fixed;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Load {
    Idle,
    Document,
    Failed,
}

#[derive(Default)]
pub(super) struct Shared {
    filter: std::cell::OnceCell<gtk_filter::Filter>,
    owners: downloads::Owners,
    stores: Rc<RefCell<Vec<WebsiteDataManager>>>,
}

impl Shared {
    fn track_store(&self, view: &webkit2gtk::WebView, expected: &Path) -> Result<()> {
        let store = view
            .website_data_manager()
            .context("missing WebKit store")?;
        ensure!(
            store
                .base_data_directory()
                .is_some_and(|path| Path::new(path.as_str()) == expected),
            "WebKit did not confirm the profile directory"
        );
        self.stores.borrow_mut().push(store);
        Ok(())
    }
}

impl PageProfile {
    pub(crate) fn clear_cookies_on_exit(&self) -> Result<()> {
        if self.context.borrow().is_some() {
            ensure!(
                !self.linux.stores.borrow().is_empty(),
                "unverified WebKit cookie store"
            );
            self.store_cleanup(WebsiteDataTypes::COOKIES)(&self.data)?;
        } else {
            // Wry 0.53 uses a text jar here. No WebKit context was created.
            if !self.data.try_exists()? {
                return Ok(());
            }
            let root = self
                .data
                .parent()
                .context("missing profile root")?
                .canonicalize()?;
            ensure!(
                self.data.canonicalize()? == root.join("web"),
                "unexpected cookie directory"
            );
            if let Err(e) = std::fs::remove_file(self.data.join("cookies")) {
                if e.kind() != std::io::ErrorKind::NotFound {
                    return Err(e.into());
                }
            }
        }
        Ok(())
    }

    // Keep only the data managers until LoopDestroyed. WebKit's network process
    // can otherwise recreate storage/.../origin after remove_dir_all succeeds.
    pub(crate) fn private_cleanup(&self) -> impl Fn(&Path) + 'static {
        let clear = self.store_cleanup(WebsiteDataTypes::ALL);
        move |root| {
            if let Err(error) = clear(root) {
                eprintln!("WebKit storage cleanup: {error}");
            }
        }
    }

    fn store_cleanup(&self, types: WebsiteDataTypes) -> impl Fn(&Path) -> Result<()> + 'static {
        let stores = self.linux.stores.clone();
        move |root| {
            use gtk::glib;
            let stores = stores.take();
            let (done, mut pending) = tokio::sync::mpsc::unbounded_channel();
            for store in &stores {
                if !store
                    .base_data_directory()
                    .is_some_and(|path| Path::new(path.as_str()).starts_with(root))
                {
                    continue;
                }
                let done = done.clone();
                store.clear(
                    types,
                    glib::TimeSpan(0),
                    None::<&gtk::gio::Cancellable>,
                    move |result| {
                        let _ = done.send(result);
                    },
                );
            }
            drop(done);
            let flush = async {
                let mut status = Ok(());
                while let Some(result) = pending.recv().await {
                    if let Err(e) = result {
                        status = Err(anyhow!("WebKit failed to clear storage: {e}"));
                    }
                }
                status
            };
            glib::MainContext::default()
                .block_on(glib::future_with_timeout(
                    std::time::Duration::from_secs(5),
                    flush,
                ))
                .map_err(|_| anyhow!("WebKit storage cleanup timed out"))?
        }
    }
}

pub(super) fn parent(window: &DesktopContext, profile: &PageProfile) -> Result<Parent> {
    // Use real GTK children, so page positioning also works without XEmbed.
    let shell = window.webview.webview();
    let shared = &profile.linux;
    if profile.storage.temporary() {
        let expected = profile
            .data
            .parent()
            .context("missing private root")?
            .join("chrome");
        shared.track_store(&shell, &expected)?;
    }
    let settings = WebViewExt::settings(&shell).context("missing shell settings")?;
    settings.set_enable_developer_extras(false);
    settings.set_enable_dns_prefetching(false);
    settings.set_enable_webrtc(false);
    // The shell displays a single local document.
    if let Some(context) = WebViewExt::context(&shell) {
        context.set_cache_model(CacheModel::DocumentViewer);
    }
    let container = shell
        .parent()
        .context("missing GTK parent")?
        .downcast::<gtk::Box>()
        .map_err(|_| anyhow!("unexpected shell container"))?;
    let overlay = gtk::Overlay::new();
    let fixed = gtk::Fixed::new();
    container.remove(&shell);
    overlay.add(&shell);
    overlay.add_overlay(&fixed);
    // Let clicks outside the page WebViews reach the toolbar and its menu.
    overlay.set_overlay_pass_through(&fixed, true);
    container.pack_start(&overlay, true, true, 0);
    overlay.show_all();
    Ok(fixed)
}

pub(super) fn build<'a>(
    parent: &'a Parent,
    builder: WebViewBuilder<'a>,
    view: ViewId,
    events: Events,
    policy: Policy,
    profile: &PageProfile,
    blocked: Arc<AtomicUsize>,
) -> Result<WebView> {
    let shared = &profile.linux;
    let incognito = profile.storage.incognito();
    let first = shared.filter.get().is_none();
    let filter = if first {
        let private_root = if profile.storage.temporary() {
            Some(profile.data.parent().context("missing private root")?)
        } else {
            None
        };
        Some(gtk_filter::Filter::new(policy.clone(), private_root)?)
    } else {
        None
    };
    let builder = if let Some(filter) = filter
        .as_ref()
        .or_else(|| shared.filter.get().filter(|_| incognito))
    {
        builder.with_extensions_path(filter.directory.path())
    } else {
        builder
    };
    let web = builder.build_gtk(parent)?;
    let native = web.webview();
    if incognito {
        ensure!(
            native.is_ephemeral()
                && WebViewExt::context(&native).is_some_and(|c| c.is_ephemeral())
                && native
                    .website_data_manager()
                    .is_some_and(|m| m.is_ephemeral()),
            "WebKit did not confirm an ephemeral context"
        );
    } else if first {
        if let Err(error) = shared.track_store(&native, &profile.data) {
            if profile.storage.temporary() {
                return Err(error);
            }
            // Refuse to clear an unverified store, but keep ordinary pages usable.
            eprintln!("Bun: cookie cleanup unavailable: {error}");
        }
    }
    downloads::navigation_policy(&native, policy.phishing().clone(), view, events.clone());
    if let Some(filter) = filter {
        let _ = shared.filter.set(filter);
    }
    if first || incognito {
        // On GTK the download signal belongs to the entire context. Connecting
        // one handler per tab would prompt multiple times for the same file.
        let context = WebViewExt::context(&native).context("missing content context")?;
        if profile.storage.temporary() {
            // WebKit's network process can outlive the window. Avoid late
            // writes of HTTP cache records into a removed temporary profile.
            context.set_cache_model(CacheModel::DocumentViewer);
        }
        if let Some(base) = context
            .website_data_manager()
            .and_then(|m| m.base_data_directory())
        {
            context.set_favicon_database_directory(Some(&format!("{base}/icons")));
        }
        downloads::install(&context, shared.owners.clone());
    }
    let page = native.page_id();
    shared
        .filter
        .get()
        .context("missing web process filter")?
        .register(page, &blocked);
    shared
        .owners
        .borrow_mut()
        .insert(page, (view, events.downgrade()));
    let owners = shared.owners.clone();
    native.connect_destroy(move |_| {
        owners.borrow_mut().remove(&page);
    });
    cookie_policy(&web, policy.read().restrict_cookies());
    let icons = events.clone();
    native.connect_favicon_notify(move |page| {
        if let (Some(url), Some(image)) =
            (page.uri().and_then(|s| web_url(&s).ok()), page.favicon())
        {
            let mut png = Vec::new();
            if image.write_to_png(&mut png).is_ok() && png.len() <= 96_000 {
                let _ = icons.send(Event::Favicon(view, url, png));
            }
        }
    });
    {
        let settings = WebViewExt::settings(&native).context("missing WebKit privacy settings")?;
        settings.set_enable_webrtc(false);
        settings.set_enable_dns_prefetching(false);
        settings.set_javascript_can_access_clipboard(false);
        settings.set_allow_file_access_from_file_urls(false);
    }
    native.connect_permission_request(|_, request| {
        request.deny();
        true
    });
    let keys = events.clone();
    native.connect_key_press_event(move |_, e| {
        use gtk::gdk::ModifierType;
        let modifiers = e.state();
        let key = e.keyval();
        let symbol = key.name().unwrap_or_default();
        let name = match symbol.as_str() {
            "Left" => "ArrowLeft",
            "Right" => "ArrowRight",
            "ISO_Left_Tab" => "Tab",
            "comma" => "Comma",
            "minus" | "KP_Subtract" => "Minus",
            "plus" | "equal" | "KP_Add" => "Equal",
            s if s.len() == 1 => &s.to_ascii_uppercase(),
            s => s,
        };
        let command = crate::shortcuts::Shortcut::from_key(
            name,
            modifiers.contains(ModifierType::CONTROL_MASK),
            modifiers.contains(ModifierType::SHIFT_MASK),
            modifiers.contains(ModifierType::MOD1_MASK),
        );
        if let Some(shortcut) = command {
            let _ = keys.send(Event::Shortcut(view, shortcut));
            gtk::glib::Propagation::Stop
        } else {
            gtk::glib::Propagation::Proceed
        }
    });
    // A fragment change can set is-loading, notify the new URI, then clear
    // is-loading without emitting any load-changed event. A document load
    // clears the same flag *before* Finished, including on network errors.
    let load = Rc::new(std::cell::Cell::new(Load::Idle));
    let state = load.clone();
    let location = events.clone();
    let same_document = move |page: &webkit2gtk::WebView| {
        if !page.is_loading() && state.get() == Load::Idle {
            if let Some(url) = page.uri().and_then(|uri| web_url(&uri).ok()) {
                let _ = location.send(Event::Location(view, url));
            }
        }
    };
    native.connect_uri_notify(same_document.clone());
    native.connect_is_loading_notify(same_document);
    // WebKit emits Finished even after a load-failed signal.
    let error = load.clone();
    let complete = events.clone();
    native.connect_load_changed(move |page, state| match state {
        LoadEvent::Started => load.set(Load::Document),
        LoadEvent::Finished if load.replace(Load::Idle) == Load::Document => {
            if let Some(url) = page.uri().and_then(|uri| web_url(&uri).ok()) {
                let _ = complete.send(Event::Loaded(view, url));
            }
        }
        _ => {}
    });
    native.connect_load_failed(move |_, _, _, err| {
        error.set(Load::Failed);
        if err.matches(webkit2gtk::NetworkError::Cancelled) {
            return false;
        }
        if err.matches(webkit2gtk::PolicyError::FrameLoadInterruptedByPolicyChange) {
            // A navigation promoted to a download keeps the old document.
            let _ = events.send(Event::Interrupted(view));
            return true;
        }
        let _ = events.send(Event::Failed(view, err.to_string()));
        true
    });
    Ok(web)
}

pub(super) fn cookie_policy(web: &WebView, restrict: bool) {
    use webkit2gtk::{CookieAcceptPolicy, CookieManagerExt};
    let Some(ctx) = WebViewExt::context(&web.webview()) else {
        return;
    };
    // The Soup acceptance policy alone allows a frame to reuse cookies
    // previously set as first party. WebKit's tracking prevention also
    // controls access to the existing jar, including document.cookie.
    if let Some(manager) = ctx.website_data_manager() {
        if manager.is_itp_enabled() != restrict {
            manager.set_itp_enabled(restrict);
        }
    }
    if let Some(cookies) = ctx.cookie_manager() {
        cookies.set_accept_policy(if restrict {
            CookieAcceptPolicy::NoThirdParty
        } else {
            CookieAcceptPolicy::Always
        });
    }
}

pub(super) fn playing_audio(web: &WebView) -> bool {
    web.webview().is_playing_audio()
}

pub(super) fn place(web: &WebView, r: Rect) -> Result<()> {
    let native = web.webview();
    let scale = native.scale_factor().max(1);
    if let Some(fixed) = native
        .parent()
        .and_then(|p| p.downcast::<gtk::Fixed>().ok())
    {
        fixed.move_(&native, r.x / scale, r.y / scale);
        native.set_size_request(r.w / scale, r.h / scale);
    }
    Ok(web.set_bounds(bounds(r))?)
}

pub(super) fn navigate(web: &WebView, direction: Navigation) -> Result<()> {
    let native = web.webview();
    match direction {
        Navigation::Back if native.can_go_back() => native.go_back(),
        Navigation::Forward if native.can_go_forward() => native.go_forward(),
        Navigation::Stop => native.stop_loading(),
        Navigation::Reload => native.reload(),
        _ => bail!("no page in this direction"),
    }
    Ok(())
}

pub(super) fn capture(web: &WebView, done: Completion) -> Result<()> {
    web.webview().snapshot(
        SnapshotRegion::Visible,
        SnapshotOptions::empty(),
        None::<&gtk::gio::Cancellable>,
        move |surface| {
            done.finish((|| -> Result<Output> {
                let mut bytes = Vec::new();
                surface?
                    .write_to_png(&mut bytes)
                    .map_err(|e| anyhow!("PNG encoding: {e}"))?;
                Ok(Output::Png(bytes))
            })());
        },
    );
    Ok(())
}
