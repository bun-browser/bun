//! Thread-safe commands accepted by Bun's UI thread. No WebView handles cross it.
use serde::Serialize;
use serde_json::Value;
use tokio::sync::{mpsc, oneshot};

pub type TabId = u64;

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
