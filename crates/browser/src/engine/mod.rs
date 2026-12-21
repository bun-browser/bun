//! Port for embedded pages. Only the implementation knows the OS WebView API.
use anyhow::Result;
use bun_automation::{Navigation, Reply, TabId};
use bun_shell::Rect;

pub trait Renderer {
    fn create(&mut self, tab: TabId, url: &str, bounds: Rect) -> Result<Box<dyn Page>>;
}

pub trait Page {
    fn load(&self, url: &str) -> Result<()>;
    fn navigate(&self, direction: Navigation) -> Result<()>;
    fn place(&self, viewport: Option<Rect>) -> Result<()>;
    fn focus(&self) -> Result<()>;
    fn evaluate(&self, expression: &str, reply: Reply);
    fn screenshot(&self, reply: Reply);
}
