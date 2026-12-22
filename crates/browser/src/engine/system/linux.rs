use super::*;
use dioxus_desktop::wry::{WebViewBuilderExtUnix, WebViewExtUnix};
use gtk::prelude::*;
use webkit2gtk::{
    LoadEvent, PermissionRequestExt, SettingsExt, SnapshotOptions, SnapshotRegion, WebViewExt,
};

#[path = "gtk_filter.rs"]
mod gtk_filter;

pub(super) type Parent = gtk::Fixed;

#[derive(Default)]
pub(super) struct Shared {
    filter: std::cell::OnceCell<gtk_filter::Filter>,
    owners:
        Rc<RefCell<std::collections::HashMap<u64, tokio::sync::mpsc::WeakUnboundedSender<Event>>>>,
}

pub(super) fn parent(window: &DesktopContext) -> Result<Parent> {
    // Use real GTK children, so page positioning also works without XEmbed.
    let shell = window.webview.webview();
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
    shared: &Shared,
    blocked: Arc<AtomicUsize>,
) -> Result<WebView> {
    let first = shared.filter.get().is_none();
    let filter = if first {
        Some(gtk_filter::Filter::new(policy.clone())?)
    } else {
        None
    };
    let builder = if let Some(filter) = &filter {
        builder.with_extensions_path(filter.directory.path())
    } else {
        builder
    };
    let web = builder.build_gtk(parent)?;
    let native = web.webview();
    if let Some(filter) = filter {
        use webkit2gtk::{DownloadExt, URIRequestExt, WebContextExt, WebsiteDataManagerExt};
        let _ = shared.filter.set(filter);
        // On GTK the download signal belongs to the entire context. Connecting
        // one handler per tab would prompt multiple times for the same file.
        let owners = shared.owners.clone();
        let context = WebViewExt::context(&native).context("missing content context")?;
        if let Some(base) = context
            .website_data_manager()
            .and_then(|m| m.base_data_directory())
        {
            context.set_favicon_database_directory(Some(&format!("{base}/icons")));
        }
        context.connect_download_started(move |_, download| {
            let owner = download
                .web_view()
                .and_then(|v| owners.borrow().get(&v.page_id())?.upgrade());
            download.connect_decide_destination(move |d, name| {
                let url = d
                    .request()
                    .and_then(|r| r.uri())
                    .and_then(|u| web_url(&u).ok());
                d.cancel();
                if let (Some(events), Some(url)) = (&owner, url) {
                    let _ = events.send(Event::Download(url, name.into()));
                }
                true
            });
        });
    }
    let page = native.page_id();
    shared
        .filter
        .get()
        .context("missing web process filter")?
        .register(page, &blocked);
    shared.owners.borrow_mut().insert(page, events.downgrade());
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
    if let Some(settings) = WebViewExt::settings(&native) {
        settings.set_enable_webrtc(false);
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
    let location = events.clone();
    native.connect_uri_notify(move |page| {
        if !page.is_loading() {
            if let Some(url) = page.uri().and_then(|uri| web_url(&uri).ok()) {
                let _ = location.send(Event::Location(view, url));
            }
        }
    });
    // WebKit emits Finished even after a load-failed signal.
    let failed = std::rc::Rc::new(std::cell::Cell::new(false));
    let error = failed.clone();
    let complete = events.clone();
    native.connect_load_changed(move |page, state| match state {
        LoadEvent::Started => failed.set(false),
        LoadEvent::Finished if !failed.get() => {
            if let Some(url) = page.uri().and_then(|uri| web_url(&uri).ok()) {
                let _ = complete.send(Event::Loaded(view, url));
            }
        }
        _ => {}
    });
    native.connect_load_failed(move |_, _, _, err| {
        error.set(true);
        if err.matches(webkit2gtk::NetworkError::Cancelled) {
            return false;
        }
        let _ = events.send(Event::Failed(view, err.to_string()));
        true
    });
    Ok(web)
}

pub(super) fn cookie_policy(web: &WebView, restrict: bool) {
    use webkit2gtk::{CookieAcceptPolicy, CookieManagerExt, WebContextExt, WebsiteDataManagerExt};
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
