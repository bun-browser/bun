//! UI <-> shell bridge built on CEF's message router.
//!
//! * UI -> shell: `window.cefQuery({ request: JSON(UiCommand) })`. Only the
//!   UI browser may drive the shell; queries from web content are ignored.
//! * shell -> UI: [`push_event`] executes `window.__kazeEmit(JSON(ShellEvent))`
//!   in the UI browser.

use std::sync::{Arc, Mutex, OnceLock};

use cef::wrapper::message_router::{
    BrowserSideCallback, BrowserSideHandler, BrowserSideRouter, MessageRouterBrowserSide,
    MessageRouterBrowserSideHandlerCallbacks, MessageRouterConfig,
};
use cef::*;
use kaze_ipc::{ShellEvent, UiCommand};

// Runs a `cefQuery` command outside of the router callback.
//
// cef-rs's `BrowserSideRouter::on_process_message_received` holds its internal
// mutexes (handlers + query map) while calling `BrowserSideHandler::on_query_str`.
// Executing the command there would self-deadlock twice over:
// * calling the callback synchronously re-locks the query map;
// * CEF callbacks triggered synchronously by the command (e.g. `LoadURL` ->
//   `OnBeforeBrowse` -> `router.on_before_browse`) try to lock it as well.
// So the handler only enqueues this task and returns; the task runs once the
// router has released everything.
wrap_task! {
    struct RunQuery {
        callback: Arc<Mutex<dyn BrowserSideCallback>>,
        request: String,
    }

    impl Task {
        fn execute(&self) {
            let result = match serde_json::from_str::<UiCommand>(&self.request) {
                Ok(command) => tabs::handle_command(command),
                Err(err) => Err(format!("bad command: {err}")),
            };
            let callback = self
                .callback
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            match result {
                Ok(()) => callback.success_str("{}"),
                Err(message) => callback.failure(-1, &message),
            }
        }
    }
}

use super::tabs;

static ROUTER: OnceLock<Arc<BrowserSideRouter>> = OnceLock::new();

/// Creates the browser-side router and registers the shell command handler.
/// Call on the browser-process UI thread during context initialisation.
pub fn init_router() {
    let router: Arc<BrowserSideRouter> =
        <BrowserSideRouter as MessageRouterBrowserSide>::new(MessageRouterConfig::default());
    router.add_handler(Arc::new(ShellHandler), true);
    let _ = ROUTER.set(router);
}

fn router() -> Option<&'static Arc<BrowserSideRouter>> {
    ROUTER.get()
}

/// Must be called from `CefClient::OnProcessMessageReceived` (browser process).
pub fn router_on_process_message(
    browser: Option<Browser>,
    frame: Option<Frame>,
    source_process: ProcessId,
    message: Option<ProcessMessage>,
) -> bool {
    router()
        .map(|r| r.on_process_message_received(browser, frame, source_process, message))
        .unwrap_or(false)
}

/// Must be called from `CefRequestHandler::OnBeforeBrowse`.
pub fn router_on_before_browse(browser: Browser, frame: Frame) {
    if let Some(r) = router() {
        r.on_before_browse(Some(browser), Some(frame));
    }
}

/// Must be called from `CefLifeSpanHandler::OnBeforeClose`.
pub fn router_on_before_close(browser: Browser) {
    if let Some(r) = router() {
        r.on_before_close(Some(browser));
    }
}

/// Sends a shell event to the UI page. Safe to call before the UI finished
/// loading: the script checks that the receiver exists.
pub fn push_event(event: ShellEvent) {
    let Ok(json) = serde_json::to_string(&event) else {
        return;
    };
    let js = format!("window.__kazeEmit && window.__kazeEmit({json});");
    super::host::ui_eval(&js);
}

struct ShellHandler;

impl BrowserSideHandler for ShellHandler {
    fn on_query_str(
        &self,
        browser: Option<Browser>,
        _frame: Option<Frame>,
        _query_id: i64,
        request: &str,
        _persistent: bool,
        callback: Arc<Mutex<dyn BrowserSideCallback>>,
    ) -> bool {
        // Only the browser's own UI may issue commands.
        let Some(browser) = browser else {
            return false;
        };
        if Some(browser.identifier()) != super::host::ui_browser_id() {
            return false;
        }

        super::host::host_log(&format!("query: {request}"));
        // Execute outside the router callback (see `RunQuery`).
        let mut task = RunQuery::new(callback, request.to_string());
        post_task(ThreadId::UI, Some(&mut task));
        true
    }
}
