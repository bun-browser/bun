use super::*;
use dioxus_desktop::wry::{WebViewBuilderExtUnix, WebViewExtUnix};
use gtk::prelude::*;
use webkit2gtk::{PermissionRequestExt, SettingsExt, SnapshotOptions, SnapshotRegion, WebViewExt};

pub(super) type Parent = gtk::Fixed;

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
) -> Result<WebView> {
    let web = builder.build_gtk(parent)?;
    let native = web.webview();
    if let Some(settings) = WebViewExt::settings(&native) {
        settings.set_enable_webrtc(false);
        settings.set_javascript_can_access_clipboard(false);
        settings.set_allow_file_access_from_file_urls(false);
    }
    native.connect_permission_request(|_, request| {
        request.deny();
        true
    });
    native.connect_load_failed(move |_, _, _, err| {
        let _ = events.send(Event::Failed(view, err.to_string()));
        false
    });
    Ok(web)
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
