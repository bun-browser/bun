//! Port for embedded pages. Only the implementation knows the OS WebView API.
use anyhow::Result;
use bun_automation::{Navigation, Reply, TabId};
use bun_shell::Rect;
use std::path::PathBuf;
use tokio::sync::mpsc::UnboundedSender;

mod system;
#[cfg(windows)]
pub(crate) use system::{local_webview_args, set_visibility};
pub(crate) use system::{PageProfile, PageSetup, PageStorage, PopupHost};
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
    Interrupted(ViewId),
    RestoreFailed(&'static str),
    Title(ViewId, String),
    Favicon(ViewId, String, Vec<u8>),
    Location(ViewId, String),
    Shortcut(ViewId, crate::shortcuts::Shortcut),
    #[cfg(windows)]
    PageFullscreen(ViewId, bool),
    Picked(ViewId, String),
    CheckPicker(ViewId, std::time::Instant),
    Found(u64, usize, usize),
    Preview(u64, TabId, Option<Vec<u8>>),
    Command(bun_automation::Action),
    OpenInTab(TabId, String),
    Split(TabId, TabId),
    OpenPopup(usize),
    ClosePopup(u64),
    ResizePopup(u64, i32, i32),
    PopupBadge(u64, String),
    PopupRequest(u64, PopupRequest),
    PopupReply(u64, u32, serde_json::Value),
    Open(String),
    External(Option<String>),
    Download {
        view: ViewId,
        url: String,
        hint: PathBuf,
        transfer: Option<Box<dyn crate::download::PageDownload>>,
    },
}

#[derive(Debug, serde::Deserialize)]
#[serde(tag = "method", rename_all = "camelCase")]
pub enum PopupRequest {
    Storage {
        seq: u32,
        op: StorageOp,
    },
    Query {
        seq: u32,
        active: Option<bool>,
    },
    Create {
        seq: u32,
        url: Option<String>,
    },
    SendMessage {
        seq: u32,
        tab: TabId,
        data: serde_json::Value,
    },
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StorageOp {
    Get,
    Set(serde_json::Map<String, serde_json::Value>),
    Remove(Vec<String>),
    Clear,
}

#[derive(serde::Serialize, serde::Deserialize, Clone)]
pub(crate) struct PopupBundle {
    pub entry: String,
    pub files: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    pub background: Vec<String>,
}

impl PopupBundle {
    pub fn mime(path: &str) -> Option<&'static str> {
        Some(match path.rsplit_once('.')?.1 {
            "html" | "htm" => "text/html",
            "js" | "mjs" => "text/javascript",
            "css" => "text/css",
            "png" => "image/png",
            "webp" => "image/webp",
            "jpeg" | "jpg" => "image/jpeg",
            "svg" => "image/svg+xml",
            "woff2" => "font/woff2",
            _ => return None,
        })
    }
}

pub type Events = UnboundedSender<Event>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Viewport {
    pub bounds: Rect,
    pub clip: Option<RoundedFrame>,
}

/// Outer frame in physical pixels, shared by both split panes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RoundedFrame {
    pub bounds: Rect,
    pub radius: i32,
    /// Shell colors behind the top and bottom arcs, in RGB.
    pub colors: [[u8; 3]; 2],
}

pub trait Renderer {
    fn create(
        &mut self,
        view: ViewId,
        url: &str,
        viewport: Viewport,
    ) -> Result<std::rc::Rc<dyn Page>>;
    fn create_disposable(
        &mut self,
        _: ViewId,
        _: &str,
        _: Viewport,
    ) -> Result<std::rc::Rc<dyn Page>> {
        anyhow::bail!("renderer does not provide isolated tabs")
    }
}

pub trait Page {
    fn load(&self, url: &str) -> Result<()>;
    fn navigate(&self, direction: Navigation) -> Result<()>;
    fn place(&self, viewport: Option<Viewport>) -> Result<()>;
    fn focus(&self) -> Result<()>;
    fn zoom(&self, scale: f64) -> Result<()>;
    fn print(&self) -> Result<()>;
    fn playing_audio(&self) -> bool;
    fn blocked(&self) -> usize;
    fn cookies(&self) -> Result<Vec<bun_transfer::StoredCookie>>;
    #[cfg(target_os = "linux")]
    fn restrict_cookies(&self, enabled: bool);
    fn evaluate(&self, expression: &str, reply: Reply);
    fn inject(&self, script: &str) {
        self.evaluate(script, tokio::sync::oneshot::channel().0);
    }
    fn screenshot(&self, reply: Reply);
}
