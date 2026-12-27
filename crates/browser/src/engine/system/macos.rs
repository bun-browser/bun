use super::*;
use block2::RcBlock;
use dioxus_desktop::{tao::window::Window, wry::WebViewExtMacOS};
use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep, NSImage};
use objc2_foundation::{NSDictionary, NSError};

pub(super) type Parent = Arc<Window>;

impl PageProfile {
    pub(crate) fn clear_cookies_on_exit(&self) -> Result<()> {
        use objc2::MainThreadMarker;
        use objc2_foundation::{NSDate, NSDefaultRunLoopMode, NSRunLoop, NSSet, NSUUID};
        use objc2_web_kit::{WKWebsiteDataStore, WKWebsiteDataTypeCookies};

        let mtm = MainThreadMarker::new().context("cookie cleanup requires the main thread")?;
        let id = NSUUID::from_bytes(self.store_id.context("missing profile identifier")?);
        let done = Rc::new(std::cell::Cell::new(false));
        let finished = done.clone();
        let callback = RcBlock::new(move || finished.set(true));
        // SAFETY: use only this profile's named store on the AppKit thread.
        // WebKit copies the completion block and returns on the same thread.
        unsafe {
            let store = WKWebsiteDataStore::dataStoreForIdentifier(&id, mtm);
            store.removeDataOfTypes_modifiedSince_completionHandler(
                &NSSet::from_slice(&[WKWebsiteDataTypeCookies]),
                &NSDate::dateWithTimeIntervalSince1970(0.0),
                &callback,
            );
            let deadline = NSDate::dateWithTimeIntervalSinceNow(5.0);
            let run_loop = NSRunLoop::currentRunLoop();
            while !done.get() && deadline.timeIntervalSinceNow() > 0.0 {
                if !run_loop.runMode_beforeDate(NSDefaultRunLoopMode, &deadline) {
                    break;
                }
            }
        }
        ensure!(done.get(), "WebKit cookie cleanup timed out");
        Ok(())
    }
}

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
