use super::*;
use crate::download::{Control, PageDownload, Progress};
use tokio::sync::watch;
use webview2_com::{
    BytesReceivedChangedEventHandler, DownloadStartingEventHandler, StateChangedEventHandler,
};
use windows::core::HSTRING;

#[derive(Debug)]
struct Transfer {
    operation: ICoreWebView2DownloadOperation,
    args: ICoreWebView2DownloadStartingEventArgs,
    deferral: Option<ICoreWebView2Deferral>,
}

pub(super) fn install(core: &ICoreWebView2, view: ViewId, events: Events) -> Result<()> {
    // SAFETY: the WebView, event callbacks, deferral and controls all stay
    // on the GUI apartment. Never enter a file dialog from a COM callback.
    unsafe {
        core.cast::<ICoreWebView2_4>()?.add_DownloadStarting(
            &DownloadStartingEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                args.SetCancel(true)?;
                args.SetHandled(true)?;
                let operation = args.DownloadOperation()?;
                let mut raw = PWSTR::null();
                operation.Uri(&mut raw)?;
                let url = take_pwstr(raw);
                if crate::download::validate_url(&url).is_err() {
                    return Ok(());
                }
                let mut hint = PWSTR::null();
                args.ResultFilePath(&mut hint)?;
                let hint = PathBuf::from(take_pwstr(hint));
                let transfer = Transfer {
                    operation,
                    deferral: Some(args.GetDeferral()?),
                    args,
                };
                let _ = events.send(Event::Download {
                    view,
                    url,
                    hint,
                    transfer: Some(Box::new(transfer)),
                });
                Ok(())
            })),
            &mut 0,
        )?;
    }
    Ok(())
}

impl Drop for Transfer {
    fn drop(&mut self) {
        // A dismissed dialog, a closed window or automation keeps SetCancel(true).
        if let Some(deferral) = self.deferral.take() {
            // SAFETY: still on the apartment on which the callback was raised.
            let _ = unsafe { deferral.Complete() };
        }
    }
}

impl PageDownload for Transfer {
    fn start(&mut self, path: &std::path::Path, updates: watch::Sender<Progress>) -> Result<()> {
        // SAFETY: handlers take their operation from WebView2, never retaining
        // it in a callback. Only progress data is shared with the writer.
        unsafe {
            let mut token = 0;
            let progress = updates.clone();
            self.operation.add_BytesReceivedChanged(
                &BytesReceivedChangedEventHandler::create(Box::new(move |op, _| {
                    if let Some(op) = op {
                        let (mut bytes, mut total) = (0, -1);
                        op.BytesReceived(&mut bytes)?;
                        op.TotalBytesToReceive(&mut total)?;
                        progress.send_if_modified(|state| {
                            if !matches!(state, Progress::Writing(..)) {
                                return false;
                            }
                            *state = Progress::Writing(bytes, total);
                            true
                        });
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            self.operation.add_StateChanged(
                &StateChangedEventHandler::create(Box::new(move |op, _| {
                    let Some(op) = op else { return Ok(()) };
                    let mut state = COREWEBVIEW2_DOWNLOAD_STATE::default();
                    op.State(&mut state)?;
                    if state == COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED {
                        let _ = updates.send(Progress::Complete);
                    } else if state == COREWEBVIEW2_DOWNLOAD_STATE_INTERRUPTED {
                        let mut reason = COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON::default();
                        op.InterruptReason(&mut reason)?;
                        if reason != COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_PAUSED {
                            let _ = updates.send(Progress::Failed);
                        }
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            self.args
                .SetResultFilePath(&HSTRING::from(path.as_os_str()))?;
            self.args.SetCancel(false)?;
            self.deferral
                .take()
                .context("download already started")?
                .Complete()?;
        }
        Ok(())
    }

    fn control(&self, command: Control) -> Result<()> {
        // SAFETY: invoked from the UI on the creating apartment.
        unsafe {
            match command {
                Control::Running => self.operation.Resume()?,
                Control::Paused => self.operation.Pause()?,
                Control::Cancelled => self.operation.Cancel()?,
            }
        }
        Ok(())
    }

    fn can_pause(&self) -> bool {
        true
    }
}
