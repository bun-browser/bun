//! A single window owns the tab order, native pages, split and navigation waiters.
//! All changes, including commands from MCP, run on the GUI thread.
use crate::engine::{Page, Renderer, ViewId, Viewport};
use anyhow::{anyhow, bail, ensure, Context, Result};
use bun_automation::{web_url, Action, Navigation, Output, Reply, Request, Tab, TabId};
use bun_core::{
    session::{SessionTab, SessionWindow},
    url::{DONATE_URL, NEWTAB_URL},
};
use bun_shell::Rect;
use serde_json::{json, Value};
use std::time::{Duration, Instant};

struct Live {
    view: ViewId,
    page: std::rc::Rc<dyn Page>,
    last_viewport: Option<Viewport>,
}

struct Entry {
    info: Tab,
    icon: Option<String>,
    previous: Option<(String, String, Option<String>)>,
    traversing_history: bool,
    live: Option<Live>,
    pending: Option<Reply>,
    last_used: Instant,
}

impl Entry {
    fn new(id: TabId, url: String, title: String) -> Self {
        Self {
            info: Tab {
                id,
                active: false,
                suspended: !internal(&url),
                url,
                title,
                loading: false,
            },
            live: None,
            icon: None,
            previous: None,
            traversing_history: false,
            pending: None,
            last_used: Instant::now(),
        }
    }

    fn page(&self) -> Result<&dyn Page> {
        self.live
            .as_ref()
            .map(|live| live.page.as_ref())
            .context("no loaded web page in this tab; select the tab or open an HTTP(S) URL")
    }

    fn complete(&mut self, result: Result<()>) {
        self.previous = None;
        self.traversing_history = false;
        self.info.loading = false;
        if let Some(reply) = self.pending.take() {
            let _ = reply.send(result.map(|()| Output::Json(json!(self.info))));
        }
    }

    fn interrupted(&mut self) {
        if let Some((url, title, icon)) = self.previous.take() {
            self.info.url = url;
            self.info.title = title;
            self.icon = icon;
        }
        self.complete(Err(anyhow!(
            "navigation was interrupted before a document loaded"
        )));
    }
}

pub fn internal(url: &str) -> bool {
    matches!(url, NEWTAB_URL | DONATE_URL)
}

enum Response {
    Now(Value),
    AfterLoad(TabId),
}

pub struct Tabs {
    // Drop pages before the renderer and its shared browser context.
    entries: Vec<Entry>,
    renderer: Box<dyn Renderer>,
    active: TabId,
    next: TabId,
    generation: u64,
    viewport: Viewport,
    divider_width: i32,
    hidden: bool,
    pub fullscreen_page: Option<ViewId>,
    pub split: Option<TabId>,
    pub ratio: u8,
}

impl Tabs {
    pub fn new(renderer: Box<dyn Renderer>, viewport: Viewport) -> Self {
        let mut first = Entry::new(1, NEWTAB_URL.into(), "New tab".into());
        first.info.active = true;
        Self {
            entries: vec![first],
            renderer,
            active: 1,
            next: 2,
            generation: 1,
            viewport,
            hidden: false,
            fullscreen_page: None,
            divider_width: 6,
            split: None,
            ratio: 50,
        }
    }

    pub fn all(&self) -> impl Iterator<Item = &Tab> {
        self.entries.iter().map(|entry| &entry.info)
    }

    pub fn active(&self) -> &Tab {
        &self
            .entries
            .iter()
            .find(|e| e.info.id == self.active)
            .expect("one active tab")
            .info
    }

    pub fn active_page(&self) -> Result<&dyn Page> {
        self.entries[self.index(self.active)?].page()
    }

    pub(crate) fn visible_pages(&self) -> impl Iterator<Item = (TabId, &dyn Page)> {
        self.entries.iter().filter_map(|entry| {
            let live = entry.live.as_ref()?;
            live.last_viewport?;
            Some((entry.info.id, live.page.as_ref()))
        })
    }

    pub fn icon(&self, id: TabId) -> Option<&str> {
        self.entries.get(self.index(id).ok()?)?.icon.as_deref()
    }

    pub fn favicon(&mut self, view: ViewId, url: &str, png: &[u8]) -> Option<String> {
        use base64::{engine::general_purpose::STANDARD, Engine};
        let entry = self.source(view)?;
        if url != entry.info.url || png.len() > 96_000 || !png.starts_with(b"\x89PNG\r\n\x1a\n") {
            return None;
        }
        let data = format!("data:image/png;base64,{}", STANDARD.encode(png));
        entry.icon = Some(data.clone());
        Some(data)
    }

    #[cfg(target_os = "linux")]
    pub fn restrict_cookies(&self, enabled: bool) {
        for live in self.entries.iter().filter_map(|entry| entry.live.as_ref()) {
            live.page.restrict_cookies(enabled);
        }
    }

    pub(crate) fn page_for(&self, view: ViewId) -> Option<&dyn Page> {
        self.entries
            .iter()
            .filter_map(|e| e.live.as_ref())
            .find(|l| l.view == view)
            .map(|live| live.page.as_ref())
    }

    pub fn inject(&self, view: ViewId, script: &str) {
        if let Some(page) = self.page_for(view) {
            page.evaluate(script, tokio::sync::oneshot::channel().0);
        }
    }

    pub fn active_view(&self) -> Option<ViewId> {
        self.entries
            .iter()
            .find(|e| e.info.active)?
            .live
            .as_ref()
            .map(|l| l.view)
    }

    pub fn visible(&self, view: ViewId) -> bool {
        self.fullscreen_page.is_none_or(|owner| owner == view)
            && (self.active == view.tab || self.split == Some(view.tab))
            && self
                .entries
                .iter()
                .any(|e| e.live.as_ref().is_some_and(|p| p.view == view))
    }

    fn index(&self, id: TabId) -> Result<usize> {
        self.entries
            .iter()
            .position(|e| e.info.id == id)
            .context("unknown tab ID")
    }

    pub fn session(&self) -> SessionWindow {
        SessionWindow {
            window: None,
            active: self.index(self.active).unwrap_or_default(),
            tabs: self
                .all()
                .map(|t| SessionTab {
                    title: t.title.clone(),
                    url: t.url.clone(),
                })
                .collect(),
        }
    }

    pub fn restore(
        &mut self,
        session: &SessionWindow,
        replace: bool,
        load_active: bool,
    ) -> Result<()> {
        let mut restored = Vec::new();
        let available = if replace {
            500
        } else {
            500 - self.entries.len()
        };
        for saved in session.tabs.iter().take(available) {
            if internal(&saved.url) || web_url(&saved.url).is_ok() {
                restored.push(Entry::new(
                    self.next,
                    saved.url.clone(),
                    saved.title.clone(),
                ));
                self.next += 1;
            }
        }
        if restored.is_empty() {
            return Ok(());
        }
        let id = restored[session.active.min(restored.len() - 1)].info.id;
        if replace {
            self.entries.clear();
            self.split = None;
        }
        self.entries.extend(restored);
        self.mark_active(id);
        if load_active {
            self.wake(id)?;
        }
        self.layout()
    }

    fn mark_active(&mut self, id: TabId) {
        self.active = id;
        for entry in &mut self.entries {
            if entry.info.active && entry.info.id != id {
                entry.last_used = Instant::now();
            }
            entry.info.active = entry.info.id == id;
            if entry.info.active {
                entry.last_used = Instant::now();
            }
        }
    }

    fn wake(&mut self, id: TabId) -> Result<()> {
        let index = self.index(id)?;
        if self.entries[index].info.suspended {
            self.load(id, self.entries[index].info.url.clone())?;
        }
        Ok(())
    }

    fn load(&mut self, id: TabId, url: String) -> Result<()> {
        let index = self.index(id)?;
        let entry = &mut self.entries[index];
        ensure!(
            entry.pending.as_ref().is_none_or(Reply::is_closed),
            "a navigation is pending on this tab; stop it first"
        );
        entry.traversing_history = false;
        if internal(&url) {
            entry.live = None;
            entry.previous = None;
            entry.info.title = if url == NEWTAB_URL {
                "New tab"
            } else {
                "Support Bun"
            }
            .into();
            entry.info.loading = false;
        } else {
            let url = web_url(&url)?;
            if let Some(live) = &entry.live {
                live.page.load(&url)?;
                // The address bar shows the requested URL immediately. A
                // download can end the request before the document changes.
                if !entry.info.loading {
                    entry.previous = Some((
                        std::mem::take(&mut entry.info.url),
                        std::mem::take(&mut entry.info.title),
                        entry.icon.take(),
                    ));
                }
            } else {
                let view = ViewId {
                    tab: id,
                    generation: self.generation,
                };
                self.generation += 1;
                let page = self.renderer.create(view, &url, self.viewport)?;
                entry.live = Some(Live {
                    view,
                    page,
                    last_viewport: Some(self.viewport),
                });
            }
            entry.info.title.clone_from(&url);
            entry.info.loading = true;
        }
        entry.icon = None;
        entry.info.url = url;
        entry.info.suspended = false;
        entry.last_used = Instant::now();
        if internal(&entry.info.url) && (id == self.active || self.split == Some(id)) {
            self.split = None;
        }
        self.layout()
    }

    pub fn set_viewport(&mut self, viewport: Viewport, scale: f64, hidden: bool) -> Result<()> {
        self.viewport = viewport;
        self.divider_width = (6. * scale).round() as i32;
        self.hidden = hidden;
        self.layout()
    }

    fn layout(&mut self) -> Result<()> {
        let area = self.viewport.bounds;
        let split = self.split;
        // The Dioxus separator is six CSS pixels wide. Leave the entire
        // hit area uncovered by either native child even on HiDPI screens.
        let available = (area.w - self.divider_width).max(0);
        let divider = (available * i32::from(self.ratio.clamp(15, 85)) + 50) / 100;
        for entry in &mut self.entries {
            let Some(live) = &mut entry.live else {
                continue;
            };
            let bounds = if self.hidden || area.is_empty() {
                None
            } else if let Some(owner) = self.fullscreen_page {
                // Preserve both panes and their ratio while the player is open.
                (owner == live.view).then_some(area)
            } else if split == Some(entry.info.id) {
                Some(Rect::new(
                    area.x + divider + self.divider_width,
                    area.y,
                    available - divider,
                    area.h,
                ))
            } else if entry.info.active {
                Some(Rect {
                    w: if split.is_some() { divider } else { area.w },
                    ..area
                })
            } else {
                None
            };
            let viewport = bounds.map(|bounds| Viewport {
                bounds,
                ..self.viewport
            });
            if live.last_viewport != viewport {
                live.page.place(viewport)?;
                live.last_viewport = viewport;
            }
        }
        Ok(())
    }

    pub fn split_with(&mut self, left: TabId, right: TabId) -> Result<()> {
        ensure!(left != right, "cannot split a tab with itself");
        self.wake(left)?;
        self.wake(right)?;
        self.mark_active(left);
        self.split = Some(right);
        self.ratio = 50;
        self.layout()
    }

    pub fn unsplit(&mut self, remove: Option<TabId>) {
        if let Some(right) = self.split.take() {
            if remove == Some(self.active) {
                self.mark_active(right);
            }
        }
        self.ratio = 50;
    }

    pub fn move_tab(&mut self, id: TabId, destination: usize) -> Result<()> {
        let index = self.index(id)?;
        let entry = self.entries.remove(index);
        self.entries
            .insert(destination.min(self.entries.len()), entry);
        Ok(())
    }

    pub fn suspend_inactive(&mut self, idle: Duration) {
        for entry in &mut self.entries {
            if !entry.info.active
                && self.split != Some(entry.info.id)
                && !entry.info.loading
                && entry.last_used.elapsed() >= idle
                && entry.live.as_ref().is_some_and(|l| !l.page.playing_audio())
            {
                entry.live = None;
                entry.info.suspended = true;
            }
        }
    }

    pub fn apply(&mut self, action: Action) -> Result<()> {
        self.change(self.active, action).map(|_| ())
    }

    fn change(&mut self, id: TabId, action: Action) -> Result<Response> {
        let selected = match action {
            Action::List => return Ok(Response::Now(json!(self.all().collect::<Vec<_>>()))),
            Action::NewTab(location) => {
                ensure!(self.entries.len() < 500, "tab limit reached");
                let id = self.next;
                self.next += 1;
                let url = location.unwrap_or_else(|| NEWTAB_URL.into());
                self.entries
                    .push(Entry::new(id, NEWTAB_URL.into(), String::new()));
                if let Err(e) = self.load(id, url) {
                    self.entries.pop();
                    return Err(e);
                }
                self.split = None;
                self.mark_active(id);
                self.layout()?;
                id
            }
            Action::Open(url) => {
                self.load(id, url)?;
                id
            }
            Action::Activate(id) => {
                self.wake(id)?;
                if self.split == Some(id) {
                    self.split = Some(self.active);
                } else if id != self.active {
                    self.split = None;
                }
                self.mark_active(id);
                self.layout()?;
                id
            }
            Action::Close(id) => {
                let index = self.index(id)?;
                let mut removed = self.entries.remove(index);
                removed.complete(Err(anyhow!("tab closed")));
                if self.entries.is_empty() {
                    let mut blank = Entry::new(self.next, NEWTAB_URL.into(), "New tab".into());
                    blank.info.active = true;
                    self.entries.push(blank);
                    self.next += 1;
                }
                if id == self.active {
                    self.mark_active(
                        self.split
                            .unwrap_or(self.entries[index.min(self.entries.len() - 1)].info.id),
                    );
                    self.split = None;
                    self.wake(self.active)?;
                } else if self.split == Some(id) {
                    self.split = None;
                }
                self.layout()?;
                return Ok(Response::Now(json!({"closed":id,"active":self.active})));
            }
            Action::Navigate(nav) => {
                let index = self.index(id)?;
                let entry = &mut self.entries[index];
                if nav != Navigation::Stop {
                    ensure!(
                        entry.pending.as_ref().is_none_or(Reply::is_closed),
                        "navigation already pending"
                    );
                }
                entry.page()?.navigate(nav)?;
                if nav == Navigation::Stop {
                    entry.complete(Err(anyhow!("navigation stopped")));
                } else {
                    entry.info.loading = true;
                    entry.traversing_history =
                        matches!(nav, Navigation::Back | Navigation::Forward);
                }
                id
            }
            Action::Evaluate(_) | Action::Screenshot => bail!("a reply channel is required"),
        };
        let entry = &self.entries[self.index(selected)?];
        if entry.info.loading && entry.pending.as_ref().is_none_or(Reply::is_closed) {
            Ok(Response::AfterLoad(selected))
        } else {
            Ok(Response::Now(json!(entry.info)))
        }
    }

    pub fn handle(&mut self, request: Request) {
        let Request { tab, action, reply } = request;
        if reply.is_closed() {
            return;
        }
        let id = tab.unwrap_or(self.active);
        let result = match action {
            Action::Evaluate(_) | Action::Screenshot => {
                match self.index(id).and_then(|i| {
                    let entry = &self.entries[i];
                    // WebView2 can defer evaluation until navigation finishes;
                    // Wry on GTK can additionally discard the pending callback.
                    ensure!(!entry.info.loading, bun_automation::PageNotReady::Loading);
                    entry.page()
                }) {
                    Ok(page) => {
                        if let Action::Evaluate(expression) = action {
                            page.evaluate(&expression, reply);
                        } else if self.visible_pages().any(|(tab, _)| tab == id) {
                            page.screenshot(reply);
                        } else {
                            let _ = reply.send(Err(anyhow!(
                                "select the tab and close overlays before capture"
                            )));
                        }
                        return;
                    }
                    Err(e) => Err(e),
                }
            }
            other => self.change(id, other),
        };
        match result {
            Ok(Response::Now(value)) => {
                let _ = reply.send(Ok(Output::Json(value)));
            }
            Ok(Response::AfterLoad(id)) => {
                if let Ok(index) = self.index(id) {
                    self.entries[index].pending = Some(reply);
                }
            }
            Err(error) => {
                let _ = reply.send(Err(error));
            }
        }
    }

    fn source(&mut self, view: ViewId) -> Option<&mut Entry> {
        self.entries
            .iter_mut()
            .find(|entry| entry.live.as_ref().is_some_and(|p| p.view == view))
    }

    pub fn started(&mut self, view: ViewId, url: String) {
        if let Some(entry) = self.source(view) {
            // Both native adapters send Started at document commit.
            entry.previous = None;
            entry.traversing_history = false;
            entry.icon = None;
            entry.info.url = url;
            entry.info.loading = true;
        }
    }

    pub fn loaded(&mut self, view: ViewId, url: String) -> Option<&Tab> {
        let entry = self.source(view)?;
        if !entry.info.loading {
            return None;
        }
        entry.info.url = url;
        entry.complete(Ok(()));
        Some(&entry.info)
    }

    pub fn location(&mut self, view: ViewId, url: String) {
        if let Some(entry) = self.source(view) {
            // Fragments and History API entries may commit without any
            // document load. Accept a same-document notification only for
            // history traversal or the exact fragment requested on this page.
            // A provisional URI for an ordinary request cannot confirm it.
            let fragment = entry.info.url == url
                && entry.previous.as_ref().is_some_and(|(previous, _, _)| {
                    previous != &url && previous.split('#').next() == url.split('#').next()
                });
            let finished = entry.traversing_history || fragment;
            entry.info.url = url;
            if finished {
                if let Some((_, title, icon)) = entry.previous.take() {
                    entry.info.title = title;
                    entry.icon = icon;
                }
                entry.complete(Ok(()));
            }
        }
    }

    pub fn failed(&mut self, view: ViewId, message: String) {
        if let Some(entry) = self.source(view) {
            entry.complete(Err(anyhow!(message)));
        }
    }

    /// An attachment ends a navigation without committing a new document.
    /// Links with `download` can also fire while a different URL is loading.
    pub fn interrupted(&mut self, view: ViewId, download_url: Option<&str>) {
        if let Some(entry) = self.source(view) {
            if entry.info.loading && download_url.is_none_or(|url| entry.info.url == url) {
                entry.interrupted();
            }
        }
    }

    pub fn title(&mut self, view: ViewId, title: String) -> Option<&Tab> {
        let entry = self.source(view)?;
        if title.trim().is_empty() || title == entry.info.title {
            return None;
        }
        entry.info.title = title;
        Some(&entry.info)
    }
}
