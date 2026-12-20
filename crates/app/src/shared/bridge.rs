//! UI <-> shell bridge built on CEF's message router.
//!
//! * UI -> shell: `window.cefQuery({ request: JSON(UiCommand) })`. Only the
//!   UI browser may drive the shell; queries from web content are ignored.
//! * shell -> UI: [`push_event`] executes `window.__bamEmit(JSON(ShellEvent))`
//!   in the UI browser.

use std::sync::{Arc, Mutex, OnceLock};

use cef::wrapper::message_router::{
    BrowserSideCallback, BrowserSideHandler, BrowserSideRouter, MessageRouterBrowserSide,
    MessageRouterBrowserSideHandlerCallbacks, MessageRouterConfig,
};
use cef::*;
use bam_ipc::{ShellEvent, UiCommand};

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
        window: tabs::WindowId,
    }

    impl Task {
        fn execute(&self) {
            let result = match serde_json::from_str::<UiCommand>(&self.request) {
                Ok(command) => tabs::handle_command(self.window, command),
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

/// Creates the browser-side router and registers the query handlers:
/// `ShellHandler` for the UI browser and `CosmeticHandler` for content frames.
/// Call on the browser-process UI thread during context initialisation.
pub fn init_router() {
    let router: Arc<BrowserSideRouter> =
        <BrowserSideRouter as MessageRouterBrowserSide>::new(MessageRouterConfig::default());
    router.add_handler(Arc::new(ShellHandler), false);
    router.add_handler(Arc::new(CosmeticHandler), false);
    router.add_handler(Arc::new(ExtRpcHandler), false);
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

/// Sends a shell event to the UI page of `window`. Safe to call before the UI
/// finished loading: the script checks that the receiver exists.
pub fn push_event(window: tabs::WindowId, event: ShellEvent) {
    let Ok(json) = serde_json::to_string(&event) else {
        return;
    };
    let js = format!("window.__bamEmit && window.__bamEmit({json});");
    super::host::ui_eval(window, &js);
}

/// Sends a shell event to the UI pages of every window (global state such as
/// settings, bookmarks, history, downloads and transfer status).
pub fn broadcast(event: ShellEvent) {
    let Ok(json) = serde_json::to_string(&event) else {
        return;
    };
    let js = format!("window.__bamEmit && window.__bamEmit({json});");
    super::host::broadcast_eval(&js);
}

/// Safe log summary of a UI command: only the command type and a few
/// non-sensitive enumerated fields. Never includes URLs, search/find text,
/// filter rules, bookmark titles or passwords.
fn safe_query_summary(request: &str) -> String {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(request) else {
        return "<malformed>".to_string();
    };
    let kind = value
        .get("type")
        .and_then(|v| v.as_str())
        .unwrap_or("<unknown>");
    let detail = |key: &str| {
        value
            .get(key)
            .and_then(|v| v.as_str())
            .map(|v| v.chars().take(40).collect::<String>())
    };
    match kind {
        "menuAction" => format!("menuAction({})", detail("action").unwrap_or_default()),
        "windowControl" => format!("windowControl({})", detail("action").unwrap_or_default()),
        "setSearchEngine" => format!("setSearchEngine({})", detail("engine").unwrap_or_default()),
        "setShieldEnabled" | "setExtensionEnabled" | "setDownloadsAsk" => {
            let flag = value
                .get("enabled")
                .or_else(|| value.get("ask"))
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            format!("{kind}({flag})")
        }
        "setPrivacy" => {
            let cookies = value
                .get("thirdPartyCookies")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let dnt = value
                .get("sendDnt")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            format!("setPrivacy(cookies={cookies},dnt={dnt})")
        }
        other => other.to_string(),
    }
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
        // Only a window's own UI surfaces (main UI, menu, find bar) may
        // issue commands; the command runs in the context of that window.
        let Some(browser) = browser else {
            return false;
        };
        let Some(window) = super::host::trusted_window(browser.identifier()) else {
            return false;
        };

        super::host::host_log(&format!("query: {}", safe_query_summary(request)));
        // Execute outside the router callback (see `RunQuery`).
        let mut task = RunQuery::new(callback, request.to_string(), window);
        post_task(ThreadId::UI, Some(&mut task));
        true
    }
}

// Sends a plain string response to a `cefQuery` from a content frame, outside
// of the router callback (same locking rule as `RunQuery`).
wrap_task! {
    struct SendQueryResponse {
        callback: Arc<Mutex<dyn BrowserSideCallback>>,
        response: String,
    }

    impl Task {
        fn execute(&self) {
            let callback = self
                .callback
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            callback.success_str(&self.response);
        }
    }
}

// Applies an element-picker rule on the UI thread (outside of the router
// callback) and answers the content frame.
wrap_task! {
    struct AddFilterTask {
        callback: Arc<Mutex<dyn BrowserSideCallback>>,
        token: String,
        rule: String,
        host: String,
    }

    impl Task {
        fn execute(&self) {
            let accepted = super::host::accept_picker_rule(&self.token, &self.rule, &self.host);
            let callback = self
                .callback
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            callback.success_str(if accepted { "ok" } else { "rejected" });
        }
    }
}

/// Handles `{"type":"cosmetic","classes":[...],"ids":[...]}` queries sent by
/// the cosmetic bootstrap script running in content frames. The response is
/// the CSS to inject (possibly empty).
///
/// Security: only content browsers are served here. Queries from the UI
/// browser are rejected so a page can never reach the shell's `ShellHandler`
/// path, and this handler only computes CSS (no side effects).
struct CosmeticHandler;

impl BrowserSideHandler for CosmeticHandler {
    fn on_query_str(
        &self,
        browser: Option<Browser>,
        frame: Option<Frame>,
        _query_id: i64,
        request: &str,
        _persistent: bool,
        callback: Arc<Mutex<dyn BrowserSideCallback>>,
    ) -> bool {
        let Some(browser) = browser else {
            return false;
        };
        // The UI browsers (and the menu / find bar popups) are driven by
        // `ShellHandler` only — never by cosmetic queries.
        if super::host::trusted_window(browser.identifier()).is_some() {
            return false;
        }
        let Ok(value) = serde_json::from_str::<serde_json::Value>(request) else {
            return false;
        };
        let kind = value.get("type").and_then(|kind| kind.as_str()).unwrap_or("");
        if kind == "addFilter" {
            // Element picker: validated in `host::accept_picker_rule` against
            // the one-shot picker token and the page's own hostname.
            let token = value
                .get("token")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let rule = value
                .get("rule")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let page_url = frame
                .as_ref()
                .map(|frame| CefString::from(&frame.url()).to_string())
                .unwrap_or_default();
            let host = bam_core::url::host_of(&page_url).unwrap_or_default();
            let mut task = AddFilterTask::new(callback, token, rule, host);
            post_task(ThreadId::UI, Some(&mut task));
            return true;
        }
        if kind == "pageIcon" {
            // Content-side helper reports the page's declared favicon URL.
            let page_url = frame
                .as_ref()
                .map(|frame| CefString::from(&frame.url()).to_string())
                .unwrap_or_default();
            if !(page_url.starts_with("http://") || page_url.starts_with("https://")) {
                return false;
            }
            let icon = value
                .get("icon")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            super::library::remember_page_icon(&page_url, &icon);
            let mut task = SendQueryResponse::new(callback, "{}".to_string());
            post_task(ThreadId::UI, Some(&mut task));
            return true;
        }
        if kind == "audible" {
            // Content-side probe reports whether the page is playing media.
            if !super::host::is_content_browser(browser.identifier()) {
                return false;
            }
            let audible = value.get("audible").and_then(|v| v.as_bool()).unwrap_or(false);
            super::tabs::set_audible(browser.identifier(), audible);
            let mut task = SendQueryResponse::new(callback, "{}".to_string());
            post_task(ThreadId::UI, Some(&mut task));
            return true;
        }
        if kind != "cosmetic" {
            return false;
        }
        let strings = |key: &str| -> Vec<String> {
            value
                .get(key)
                .and_then(|list| list.as_array())
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|item| item.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default()
        };
        let classes = strings("classes");
        let ids = strings("ids");
        let page_url = frame
            .as_ref()
            .map(|frame| CefString::from(&frame.url()).to_string())
            .unwrap_or_default();

        let bundle = super::adblock::cosmetic_bundle(&page_url, &classes, &ids);
        let Ok(json) = serde_json::to_string(&bundle) else {
            return false;
        };
        let mut task = SendQueryResponse::new(callback, json);
        post_task(ThreadId::UI, Some(&mut task));
        true
    }
}

// Runs an extension RPC (`extRpc`) outside of the router callback.
wrap_task! {
    struct ExtRpcTask {
        browser: Browser,
        frame: Option<Frame>,
        value: serde_json::Value,
        callback: Arc<Mutex<dyn BrowserSideCallback>>,
    }

    impl Task {
        fn execute(&self) {
            super::extensions::handle_rpc(
                self.browser.clone(),
                self.frame.clone(),
                self.value.clone(),
                Arc::clone(&self.callback),
            );
        }
    }
}

// Starts a Chrome Web Store CRX download outside of the router callback.
wrap_task! {
    struct StoreInstallTask {
        window: tabs::WindowId,
        ext_id: String,
        callback: Arc<Mutex<dyn BrowserSideCallback>>,
    }

    impl Task {
        fn execute(&self) {
            super::extensions::install_from_store(
                self.window,
                self.ext_id.clone(),
                Arc::clone(&self.callback),
            );
        }
    }
}

/// Handles queries from extension surfaces and web content:
/// * `{"type":"extRpc",...}` — chrome.* API calls from popup / background
///   pages and injected content scripts (extension and content browsers only);
/// * `{"type":"storeInstall","id":"<ext id>"}` — the "Install in Bam" button
///   on chromewebstore.google.com (content browsers only).
struct ExtRpcHandler;

impl BrowserSideHandler for ExtRpcHandler {
    fn on_query_str(
        &self,
        browser: Option<Browser>,
        frame: Option<Frame>,
        _query_id: i64,
        request: &str,
        _persistent: bool,
        callback: Arc<Mutex<dyn BrowserSideCallback>>,
    ) -> bool {
        let Some(browser) = browser else {
            return false;
        };
        // UI surfaces belong to ShellHandler only.
        if super::host::trusted_window(browser.identifier()).is_some() {
            return false;
        }
        let Ok(value) = serde_json::from_str::<serde_json::Value>(request) else {
            return false;
        };
        match value.get("type").and_then(|kind| kind.as_str()).unwrap_or("") {
            "extRpc" => {
                if !super::host::is_ext_or_content_browser(browser.identifier()) {
                    return false;
                }
                let mut task = ExtRpcTask::new(browser, frame, value, callback);
                post_task(ThreadId::UI, Some(&mut task));
                true
            }
            "storeInstall" => {
                // Only the main frame of the real Chrome Web Store may ask to
                // download/install an extension.
                if !super::host::is_content_browser(browser.identifier()) {
                    return false;
                }
                let Some(frame) = frame.as_ref() else {
                    return false;
                };
                if frame.is_main() == 0 {
                    return false;
                }
                let url = CefString::from(&frame.url()).to_string();
                if !url.starts_with("https://chromewebstore.google.com/") {
                    return false;
                }
                let Some(window) = super::host::window_of_browser(browser.identifier()) else {
                    return false;
                };
                let Some(ext_id) = value
                    .get("id")
                    .and_then(|v| v.as_str())
                    .map(str::to_string)
                else {
                    return false;
                };
                let mut task = StoreInstallTask::new(window, ext_id, callback);
                post_task(ThreadId::UI, Some(&mut task));
                true
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::safe_query_summary;

    #[test]
    fn query_log_summary_never_contains_secrets_or_urls() {
        let cases = [
            r#"{"type":"decryptSnapshot","password":"hunter2-secret"}"#,
            r#"{"type":"pickExportSnapshot","password":"snapshot-password"}"#,
            r#"{"type":"navigate","url":"https://example.com/private?q=token"}"#,
            r#"{"type":"find","text":"bank account","forward":true,"matchCase":false,"findNext":false}"#,
            r#"{"type":"setCustomFilters","filters":"example.com##+js(steal)"}"#,
        ];
        for case in cases {
            let summary = safe_query_summary(case);
            for needle in [
                "hunter2",
                "snapshot-password",
                "example.com/private",
                "bank account",
                "steal",
            ] {
                assert!(!summary.contains(needle), "{summary}");
            }
        }
        assert_eq!(
            safe_query_summary(r#"{"type":"menuAction","action":"settings"}"#),
            "menuAction(settings)"
        );
        assert_eq!(safe_query_summary("not json"), "<malformed>");
        assert_eq!(
            safe_query_summary(r#"{"type":"setPrivacy","thirdPartyCookies":true,"sendDnt":false}"#),
            "setPrivacy(cookies=true,dnt=false)"
        );
    }
}
