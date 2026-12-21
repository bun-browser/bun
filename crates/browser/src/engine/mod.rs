//! Port for embedded pages. Only the implementation knows the OS WebView API.
use anyhow::Result;
use bun_automation::{Navigation, Reply, TabId};
use bun_shell::Rect;
use std::path::PathBuf;
use tokio::sync::mpsc::UnboundedSender;

mod system;
pub use system::{SystemRenderer, WEBVIEW_ARGS};

/// Ephemeral views can be discarded and recreated for the same tab. Use a
/// separate identity so a late callback can never mutate its replacement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ViewId {
    pub tab: TabId,
    pub generation: u64,
}

#[derive(Debug)]
pub enum Event {
    Started(ViewId, String),
    Loaded(ViewId, String),
    Failed(ViewId, String),
    Title(ViewId, String),
    Open(String),
    Download(String, PathBuf),
}

pub type Events = UnboundedSender<Event>;

pub trait Renderer {
    fn create(&mut self, view: ViewId, url: &str, bounds: Rect) -> Result<Box<dyn Page>>;
}

pub trait Page {
    fn load(&self, url: &str) -> Result<()>;
    fn navigate(&self, direction: Navigation) -> Result<()>;
    fn place(&self, viewport: Option<Rect>) -> Result<()>;
    fn focus(&self) -> Result<()>;
    fn evaluate(&self, expression: &str, reply: Reply);
    fn screenshot(&self, reply: Reply);
}
