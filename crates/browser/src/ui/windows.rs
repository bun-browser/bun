use super::{app, config, DesktopContext, Launch, Rc, State, VirtualDom};
use crate::{profile::Profile, service::LocalService};
use anyhow::Result;
use bun_core::session::{Session, SessionWindow, WindowState};
use dioxus_desktop::tao::window::WindowId;
use std::cell::{Cell, RefCell};
use tokio::sync::broadcast;

#[derive(Clone, Copy)]
pub(super) enum Change {
    Preferences,
    Bookmarks,
    History,
    Downloads,
}

pub(super) struct Desktop {
    pub db: Profile,
    pub service: LocalService,
    pub ephemeral: bool,
    pub automated: bool,
    pub changes: broadcast::Sender<(WindowId, Change)>,
    windows: RefCell<Vec<(WindowId, SessionWindow)>>,
    quitting: Cell<bool>,
}

impl Desktop {
    pub fn new(db: Profile, service: LocalService, ephemeral: bool, automated: bool) -> Rc<Self> {
        let (changes, _) = broadcast::channel(24);
        Rc::new(Self {
            db,
            service,
            ephemeral,
            automated,
            changes,
            windows: RefCell::default(),
            quitting: Cell::new(false),
        })
    }

    pub fn new_window(self: &Rc<Self>, window: &DesktopContext, saved: SessionWindow) {
        let cfg = config(&self.db.root, saved.window);
        let dom = VirtualDom::new(app).with_root_context(Rc::new(Launch {
            desktop: self.clone(),
            saved,
            additional: Vec::new(),
            url: None,
            inbox: RefCell::new(None),
            first: false,
        }));
        // new_window enqueues creation immediately on the native event loop.
        drop(window.new_window(dom, cfg));
    }

    pub fn session(&self) -> Session {
        Session {
            version: Session::VERSION,
            windows: self
                .windows
                .borrow()
                .iter()
                .map(|(_, saved)| saved.clone())
                .collect(),
        }
    }

    pub fn quit(&self, window: &DesktopContext) {
        self.quitting.set(true);
        for &(id, _) in self.windows.borrow().iter() {
            window.close_window(id);
        }
    }

    fn persist(&self) -> Result<()> {
        if !self.ephemeral {
            self.db.save_session(&self.session())?;
        }
        Ok(())
    }
}

impl State {
    pub(super) fn save_window(&self) -> Result<()> {
        let window = &self.window;
        let mut current = self.tabs.session();
        let id = window.id();
        {
            let mut windows = self.desktop.windows.borrow_mut();
            let previous = windows.iter_mut().find(|(key, _)| *key == id);
            let size = window.inner_size();
            let maximized = window.is_maximized();
            current.window = if maximized || size.width == 0 || window.fullscreen().is_some() {
                previous
                    .as_ref()
                    .and_then(|(_, w)| w.window)
                    .map(|pos| WindowState { maximized, ..pos })
            } else {
                window.outer_position().ok().map(|position| WindowState {
                    x: position.x,
                    y: position.y,
                    w: size.width as i32,
                    h: size.height as i32,
                    maximized,
                })
            };
            if let Some((_, saved)) = previous {
                if *saved == current {
                    return Ok(());
                }
                *saved = current;
            } else {
                windows.push((id, current));
            }
        }
        self.desktop.persist()
    }

    pub(super) fn notify(&self, change: Change) {
        let _ = self.desktop.changes.send((self.window.id(), change));
    }

    pub(super) fn refresh(&mut self, change: Change) -> Result<()> {
        let db = &self.desktop.db;
        match change {
            Change::Preferences => {
                self.settings = db.settings()?;
                self.resize();
            }
            Change::Bookmarks => self.bookmarks = db.bookmarks()?,
            Change::History => {
                if !self.history.is_empty() {
                    self.history = db.history(4000)?;
                }
            }
            Change::Downloads => self.downloads = db.downloads()?,
        }
        Ok(())
    }
}

impl Drop for State {
    fn drop(&mut self) {
        let desktop = &self.desktop;
        if !desktop.quitting.get() {
            let _ = self.save_window();
            desktop
                .windows
                .borrow_mut()
                .retain(|(id, _)| *id != self.window.id());
            // Preserve the last window for next time, even on a normal close.
            if !desktop.windows.borrow().is_empty() {
                let _ = desktop.persist();
            }
        }
    }
}
