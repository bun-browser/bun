use super::*;
use dioxus_desktop::{
    tao::window::Window,
    wry::{WebViewBuilderExtWindows, WebViewExtWindows},
};
use webview2_com::{
    CapturePreviewCompletedHandler, Microsoft::Web::WebView2::Win32::*,
    PermissionRequestedEventHandler,
};
use windows::{
    core::{Interface, BOOL},
    Win32::UI::Shell::{IStream_Read, IStream_Reset, IStream_Size, SHCreateMemStream},
};

pub(super) type Parent = Arc<Window>;

pub(super) fn parent(window: &DesktopContext) -> Result<Parent> {
    Ok(window.window.clone())
}

pub(super) fn build<'a>(
    parent: &'a Parent,
    builder: WebViewBuilder<'a>,
    _view: ViewId,
    _events: Events,
) -> Result<WebView> {
    let web = builder
        .with_additional_browser_args(WEBVIEW_ARGS)
        .with_browser_accelerator_keys(false)
        .build_as_child(parent.as_ref())?;
    let core = web.webview();
    // SAFETY: all interfaces are owned by this WebView on the creating STA.
    unsafe {
        let settings = core.Settings()?;
        settings.SetAreHostObjectsAllowed(false)?;
        settings.SetIsWebMessageEnabled(false)?;
        if let Ok(s) = settings.cast::<ICoreWebView2Settings4>() {
            s.SetIsPasswordAutosaveEnabled(false)?;
            s.SetIsGeneralAutofillEnabled(false)?;
        }
        let mut token = 0;
        core.add_PermissionRequested(
            &PermissionRequestedEventHandler::create(Box::new(|_, args| {
                if let Some(args) = args {
                    args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY)?;
                }
                Ok(())
            })),
            &mut token,
        )?;
    }
    Ok(web)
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
