use super::*;
use block2::RcBlock;
use dioxus_desktop::{tao::window::Window, wry::WebViewExtMacOS};
use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep, NSImage};
use objc2_foundation::{NSDictionary, NSError};

pub(super) type Parent = Arc<Window>;

// Keep inactive tabs alive if their audio state cannot be established.
pub(super) fn playing_audio(_: &WebView) -> bool {
    true
}

pub(super) fn parent(window: &DesktopContext) -> Result<Parent> {
    Ok(window.window.clone())
}

pub(super) fn build<'a>(
    parent: &'a Parent,
    builder: WebViewBuilder<'a>,
    _view: ViewId,
    _events: Events,
    _policy: Policy,
    _blocked: Arc<AtomicUsize>,
) -> Result<WebView> {
    Ok(builder.build_as_child(parent.as_ref())?)
}

pub(super) fn place(web: &WebView, r: Rect) -> Result<()> {
    Ok(web.set_bounds(bounds(r))?)
}

pub(super) fn navigate(web: &WebView, direction: Navigation) -> Result<()> {
    let native = web.webview();
    // SAFETY: WKWebView is retained and accessed on the AppKit thread.
    unsafe {
        match direction {
            Navigation::Back if native.canGoBack() => {
                native.goBack();
            }
            Navigation::Forward if native.canGoForward() => {
                native.goForward();
            }
            Navigation::Stop => native.stopLoading(),
            Navigation::Reload => {
                native.reload();
            }
            _ => bail!("no page in this direction"),
        }
    }
    Ok(())
}

pub(super) fn capture(web: &WebView, done: Completion) -> Result<()> {
    let handler = RcBlock::new(move |image: *mut NSImage, error: *mut NSError| {
        // SAFETY: WKWebView supplies borrowed AppKit objects for this invocation.
        // Copy data before leaving it; no Objective-C object leaves this thread.
        done.finish((|| unsafe {
            ensure!(error.is_null(), "WKWebView snapshot failed");
            let tiff = image
                .as_ref()
                .and_then(|img| img.TIFFRepresentation())
                .context("empty snapshot")?;
            let bitmap = NSBitmapImageRep::imageRepWithData(&tiff).context("invalid snapshot")?;
            let data = bitmap
                .representationUsingType_properties(
                    NSBitmapImageFileType::PNG,
                    &NSDictionary::new(),
                )
                .context("PNG encoding failed")?;
            Ok(Output::Png(data.to_vec()))
        })());
    });
    // SAFETY: the completion block is copied by WebKit until it fires.
    unsafe {
        web.webview()
            .takeSnapshotWithConfiguration_completionHandler(None, &handler);
    }
    Ok(())
}
