use super::{Event, Rc, RefCell, Result, ViewId};
use crate::download::{Control, PageDownload, Progress};
use std::collections::HashMap;
use tokio::sync::{mpsc::WeakUnboundedSender, watch};
use webkit2gtk::{
    Download, DownloadExt, URIRequestExt, URIResponseExt, WebContext, WebContextExt, WebViewExt,
};

pub(super) type Owners = Rc<RefCell<HashMap<u64, (ViewId, WeakUnboundedSender<Event>)>>>;

pub(super) fn navigation_policy(
    page: &webkit2gtk::WebView,
    db: crate::phishing::Database,
    view: ViewId,
    events: crate::engine::Events,
) {
    use gtk::glib::Cast;
    use webkit2gtk::{
        NavigationPolicyDecision, NavigationPolicyDecisionExt, PolicyDecisionExt,
        PolicyDecisionType,
    };
    page.connect_decide_policy(move |_, decision, kind| {
        if kind != PolicyDecisionType::NavigationAction {
            return false;
        }
        let uri = decision
            .dynamic_cast_ref::<NavigationPolicyDecision>()
            .and_then(|d| d.navigation_action())
            .and_then(|a| a.request())
            .and_then(|r| r.uri());
        if let Some(url) = uri {
            if db.blocked(&url) {
                let _ = events.send(Event::Failed(view, crate::phishing::BLOCKED.into()));
                decision.ignore();
                return true;
            }
            if bun_automation::web_url(&url).is_ok() {
                return false;
            }
            // A blob may only become a download, never a document with
            // the old tab's URL. The originating WebView resolves its data.
            if url.starts_with("blob:") && crate::download::validate_url(&url).is_ok() {
                decision.download();
                return true;
            }
        }
        decision.ignore();
        true
    });
}

pub(super) fn install(context: &WebContext, owners: Owners) {
    context.connect_download_started(move |_, download| {
        let owner = download.web_view().and_then(|v| {
            let owners = owners.borrow();
            let (view, sender) = owners.get(&v.page_id())?;
            Some((*view, sender.upgrade()?))
        });
        download.connect_decide_destination(move |d, name| {
            let url = d.request().and_then(|r| r.uri()).map(|u| u.to_string());
            if let (Some((view, events)), Some(url)) = (&owner, url) {
                if crate::download::validate_url(&url).is_ok() {
                    // WebKitGTK 2.40+ waits for set_destination or cancel
                    // when we return true without immediately setting a path.
                    let _ = events.send(Event::Download {
                        view: *view,
                        url,
                        hint: name.into(),
                        transfer: Some(Box::new(Transfer {
                            download: d.clone(),
                            pending: true,
                        })),
                    });
                    return true;
                }
            }
            d.cancel();
            true
        });
    });
}

#[derive(Debug)]
struct Transfer {
    download: Download,
    pending: bool,
}

impl Drop for Transfer {
    fn drop(&mut self) {
        if self.pending {
            self.download.cancel();
        }
    }
}

impl PageDownload for Transfer {
    fn start(&mut self, path: &std::path::Path, updates: watch::Sender<Progress>) -> Result<()> {
        let uri = gtk::glib::filename_to_uri(path, None)?;
        let total = self
            .download
            .response()
            .and_then(|r| i64::try_from(r.content_length()).ok())
            .unwrap_or(-1);
        let progress = updates.clone();
        self.download.connect_received_data(move |d, _| {
            let _ = progress.send(Progress::Writing(d.received_data_length() as i64, total));
        });
        let failed = updates.clone();
        self.download.connect_failed(move |_, _| {
            let _ = failed.send(Progress::Failed);
        });
        self.download.connect_finished(move |_| {
            // WebKit emits finished after failed as well.
            updates.send_if_modified(|status| {
                if matches!(status, Progress::Failed) {
                    return false;
                }
                *status = Progress::Complete;
                true
            });
        });
        self.download.set_allow_overwrite(false);
        self.download.set_destination(&uri);
        self.pending = false;
        Ok(())
    }

    fn control(&self, command: Control) -> Result<()> {
        anyhow::ensure!(
            command == Control::Cancelled,
            "WebKit downloads cannot be paused"
        );
        self.download.cancel();
        Ok(())
    }

    fn can_pause(&self) -> bool {
        false
    }
}
