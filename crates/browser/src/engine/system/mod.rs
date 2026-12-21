use super::{Event, Events, Navigation, Page, Rect, Renderer, Reply, ViewId};
use anyhow::{anyhow, bail, ensure, Context, Result};
use bun_automation::{web_url, Output};
use dioxus_desktop::{
    tao::dpi::{PhysicalPosition, PhysicalSize},
    wry::{self, NewWindowResponse, PageLoadEvent, WebContext, WebView, WebViewBuilder},
    DesktopContext,
};
use serde_json::Value;
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};

#[cfg_attr(target_os = "linux", path = "linux.rs")]
#[cfg_attr(target_os = "macos", path = "macos.rs")]
#[cfg_attr(windows, path = "windows.rs")]
mod platform;

/// Disable background browser services on both the isolated chrome profile
/// and the page profile. The system runtime still owns its update policy.
pub const WEBVIEW_ARGS: &str = "--disable-background-networking --disable-component-update \
    --disable-sync --no-first-run --no-default-browser-check --disable-breakpad \
    --disable-domain-reliability --disable-client-side-phishing-detection \
    --force-webrtc-ip-handling-policy=disable_non_proxied_udp \
    --disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,AutofillServerCommunication,MediaRouter,OptimizationHints,Translate,InterestFeedContentSuggestions";

pub struct SystemRenderer {
    parent: platform::Parent,
    context: WebContext,
    events: Events,
    ephemeral: bool,
}

impl SystemRenderer {
    pub fn new(
        window: &DesktopContext,
        data: PathBuf,
        ephemeral: bool,
        events: Events,
    ) -> Result<Self> {
        Ok(Self {
            parent: platform::parent(window)?,
            context: WebContext::new(Some(data)),
            events,
            ephemeral,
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
    fn create(&mut self, view: ViewId, url: &str, area: Rect) -> Result<Box<dyn Page>> {
        let url = web_url(url)?;
        let titles = self.events.clone();
        let load = self.events.clone();
        let opened = self.events.clone();
        let downloads = self.events.clone();
        let builder = WebViewBuilder::new_with_web_context(&mut self.context)
            .with_bounds(bounds(area))
            .with_incognito(self.ephemeral)
            .with_autoplay(false)
            .with_clipboard(false)
            .with_devtools(false)
            .with_focused(false)
            .with_navigation_handler(|url| web_url(&url).is_ok())
            .with_document_title_changed_handler(move |title| {
                let _ = titles.send(Event::Title(view, title.chars().take(512).collect()));
            })
            .with_on_page_load_handler(move |event, url| {
                if web_url(&url).is_err() {
                    return;
                }
                let _ = load.send(match event {
                    PageLoadEvent::Started => Event::Started(view, url),
                    PageLoadEvent::Finished => Event::Loaded(view, url),
                });
            })
            .with_new_window_req_handler(move |url, _| {
                if let Ok(url) = web_url(&url) {
                    let _ = opened.send(Event::Open(url));
                }
                NewWindowResponse::Deny
            })
            .with_download_started_handler(move |url, path| {
                if let Ok(url) = web_url(&url) {
                    let _ = downloads.send(Event::Download(url, path.clone()));
                }
                false
            });
        let web = platform::build(&self.parent, builder, view, self.events.clone())?;
        // Install platform permission and resource handlers before navigation.
        web.load_url(&url)?;
        Ok(Box::new(SystemPage { web }))
    }
}

struct SystemPage {
    web: WebView,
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

    fn place(&self, viewport: Option<Rect>) -> Result<()> {
        if let Some(r) = viewport.filter(|r| !r.is_empty()) {
            platform::place(&self.web, r)?;
            self.web.set_visible(true)?;
        } else {
            self.web.set_visible(false)?;
        }
        Ok(())
    }

    fn focus(&self) -> Result<()> {
        Ok(self.web.focus()?)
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

    fn screenshot(&self, reply: Reply) {
        let result = Completion::new(reply);
        if let Err(error) = platform::capture(&self.web, result.clone()) {
            result.finish(Err(error));
        }
    }
}
