//! Thread-safe commands accepted by Bun's UI thread. No WebView handles cross it.
use serde::Serialize;
use serde_json::Value;
use tokio::sync::{mpsc, oneshot};

#[cfg(feature = "mcp")]
pub mod mcp;

/// Network locations accepted from other applications and browser automation.
/// Internal pages, local files and script URLs are never valid external targets.
pub fn web_url(input: &str) -> anyhow::Result<String> {
    anyhow::ensure!(
        input.len() <= 16_384 && !input.chars().any(char::is_control),
        "invalid URL length or control character"
    );
    let url = url::Url::parse(input)?;
    anyhow::ensure!(
        matches!(url.scheme(), "http" | "https")
            && url.has_host()
            && url.username().is_empty()
            && url.password().is_none(),
        "expected an absolute HTTP(S) URL without credentials"
    );
    Ok(url.into())
}

pub type TabId = u64;

/// Only read-only predicates may be retried after one of these errors. The
/// renderer may have executed an expression even when it returned no result.
#[derive(Debug)]
pub enum PageNotReady {
    Loading,
    NoScriptResult,
}

impl std::fmt::Display for PageNotReady {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Loading => "page is still loading",
            Self::NoScriptResult => "the WebView returned no script result",
        })
    }
}

impl std::error::Error for PageNotReady {}

#[derive(Clone, Debug, Serialize)]
pub struct Tab {
    pub id: TabId,
    pub title: String,
    pub url: String,
    pub active: bool,
    pub loading: bool,
    pub suspended: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Navigation {
    Back,
    Forward,
    Reload,
    Stop,
}

#[derive(Debug)]
pub enum Action {
    Open(String),
    NewTab(Option<String>),
    List,
    Activate(TabId),
    Close(TabId),
    Navigate(Navigation),
    Evaluate(String),
    Screenshot,
}

#[derive(Debug)]
pub enum Output {
    Json(Value),
    Png(Vec<u8>),
}

pub type Reply = oneshot::Sender<anyhow::Result<Output>>;

#[derive(Debug)]
pub struct Request {
    pub tab: Option<TabId>,
    pub action: Action,
    pub reply: Reply,
}

pub type Inbox = mpsc::Receiver<Request>;
pub type Commands = mpsc::Sender<Request>;

pub fn channel() -> (Commands, Inbox) {
    mpsc::channel(32)
}
