use super::{app, config, DesktopContext, Launch, Rc, State, VirtualDom};
use crate::{engine::PageStorage, profile::Profile, service::LocalService};
use anyhow::Result;
use bun_core::session::{Session, SessionWindow, WindowState};
use dioxus_desktop::tao::window::WindowId;
use std::cell::{Cell, RefCell};
use tokio::sync::broadcast;

#[derive(Clone, Copy)]
pub(super) enum Change {
    Preferences,
    Retention,
    Bookmarks,
    Extensions,
    History,
    Transfer,
}

pub(super) struct Desktop {
    pub db: Profile,
    pub service: LocalService,
    pub downloads: crate::download::Manager,
    pub pages: Rc<crate::engine::PageProfile>,
    pub route: crate::network::Route,
    pub ephemeral: bool,
    pub automated: bool,
    pub active_vault: RefCell<std::sync::Weak<crate::vault::Vault>>,
    pub changes: broadcast::Sender<(WindowId, Change)>,
    pub update: tokio::sync::watch::Sender<(bool, String)>,
    pub extension_revision: Cell<u64>,
    pub transferring: tokio::sync::Mutex<()>,
    pub restart: Rc<RefCell<Option<super::restart::Restart>>>,
    pub incoming: tokio::sync::Mutex<tokio::sync::mpsc::Receiver<Option<String>>>,
    pub focused: RefCell<Option<tokio::sync::mpsc::WeakUnboundedSender<crate::engine::Event>>>,
    windows: RefCell<Vec<(WindowId, SessionWindow)>>,
    quitting: Cell<bool>,
}

impl Desktop {
    pub fn new(
        db: Profile,
        service: LocalService,
        ephemeral: bool,
        automated: bool,
        incoming: tokio::sync::mpsc::Receiver<Option<String>>,
    ) -> Result<Rc<Self>> {
        // Wry would silently fall back to the application's default store
        // on older macOS, mixing independent profiles and the trusted chrome.
        #[cfg(target_os = "macos")]
        anyhow::ensure!(
            objc2::available!(macos = 14.0, ..),
            "Bun requires macOS 14 or newer for isolated WebKit profiles"
        );
        let (changes, _) = broadcast::channel(24);
        anyhow::ensure!(
            !db.is_isolated() || (ephemeral && !automated),
            "private session requires isolation"
        );
        let settings = db.settings()?;
        let route = crate::network::Route::for_profile(&settings.network, &db.root)?;
        anyhow::ensure!(
            !db.is_isolated() || (settings.network.tor_enabled && route.port().is_some()),
            "Tor is required"
        );
        let policy = crate::shield::Policy::new(&settings, db.extra_lists(&settings)?);
        if !cfg!(test) && !automated {
            policy
                .phishing()
                .start((!ephemeral).then(|| db.root.clone()), route.port());
        }
        Ok(Rc::new(Self {
            pages: crate::engine::PageProfile::new(
                db.root.join("web"),
                match (ephemeral, automated) {
                    (false, _) => PageStorage::Persistent,
                    (true, true) => PageStorage::TemporaryAutomation,
                    (true, false) => PageStorage::Private,
                },
                policy,
                route.port(),
                #[cfg(target_os = "macos")]
                if ephemeral {
                    None
                } else {
                    Some(db.web_store_id()?)
                },
            ),
            route,
            downloads: crate::download::Manager::new(db.downloads()?),
            db,
            service,
            ephemeral,
            automated,
            active_vault: Default::default(),
            changes,
            update: tokio::sync::watch::channel((false, String::new())).0,
            extension_revision: Cell::new(0),
            transferring: tokio::sync::Mutex::new(()),
            restart: Rc::default(),
            incoming: tokio::sync::Mutex::new(incoming),
            focused: RefCell::default(),
            windows: RefCell::default(),
            quitting: Cell::new(false),
        }))
    }

    pub fn new_window(self: &Rc<Self>, window: &DesktopContext, saved: SessionWindow) {
        self.open_window(window, saved, None);
    }

    pub fn open_window(
        self: &Rc<Self>,
        window: &DesktopContext,
        saved: SessionWindow,
        url: Option<String>,
    ) {
        let cfg = config(&self.db.root, saved.window);
        let dom = VirtualDom::new(app).with_root_context(Rc::new(Launch {
            desktop: self.clone(),
            saved,
            resumed: false,
            additional: Vec::new(),
            url,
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

    pub fn is_quitting(&self) -> bool {
        self.quitting.get()
    }

    pub fn quit(&self, window: &DesktopContext) {
        self.quitting.set(true);
        for &(id, _) in self.windows.borrow().iter() {
            window.close_window(id);
        }
    }

    pub(super) fn finish_profile(&self) {
        self.quitting.set(true);
        let keep = match self.db.keep_on_exit() {
            Ok(keep) => keep,
            Err(error) => {
                eprintln!("Bun: cannot read exit settings: {error}");
                return;
            }
        };
        if !keep.passwords {
            if let Some(vault) = self.active_vault.borrow().upgrade() {
                vault.lock();
            }
            if let Err(error) = crate::vault::Vault::new(&self.db.root).clear_logins() {
                eprintln!("Bun: password cleanup failed: {error}");
            }
        }
        if !keep.downloads {
            self.downloads.forget_on_exit();
        }
        if let Err(error) = self.db.clear_unchecked(keep) {
            eprintln!("Bun: profile cleanup failed: {error}");
        }
        if !keep.cookies {
            if let Err(error) = self.pages.clear_cookies_on_exit() {
                eprintln!("Bun: cookie cleanup failed: {error}");
            }
        }
    }

    pub fn close_others(&self, window: &DesktopContext) {
        let ids = self
            .windows
            .borrow()
            .iter()
            .map(|(id, _)| *id)
            .filter(|id| *id != window.id())
            .collect::<Vec<_>>();
        for id in ids {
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

// Tao fits maximized, undecorated windows to the Windows work area even
// in borderless fullscreen. Only then should the entire monitor be client area.
#[cfg(windows)]
pub(super) fn fullscreen_frame(window: &DesktopContext, enabled: bool) {
    use ::windows::Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        UI::{
            Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
            WindowsAndMessaging::{WM_NCCALCSIZE, WM_NCDESTROY},
        },
    };
    use dioxus_desktop::tao::platform::windows::WindowExtWindows;

    unsafe extern "system" fn frame(
        hwnd: HWND,
        msg: u32,
        w: WPARAM,
        l: LPARAM,
        id: usize,
        _: usize,
    ) -> LRESULT {
        if msg == WM_NCCALCSIZE && w.0 != 0 {
            return LRESULT(0);
        }
        // SAFETY: forward the original message along the window's subclass chain.
        unsafe {
            if msg == WM_NCDESTROY {
                let _ = RemoveWindowSubclass(hwnd, Some(frame), id);
            }
            DefSubclassProc(hwnd, msg, w, l)
        }
    }

    let hwnd = HWND(window.hwnd() as _);
    // SAFETY: the window and stateless callback belong to the same UI thread.
    unsafe {
        if enabled {
            let _ = SetWindowSubclass(hwnd, Some(frame), 0, 0);
        } else {
            let _ = RemoveWindowSubclass(hwnd, Some(frame), 0);
        }
    }
}

impl State {
    pub(super) fn save_window(&self) -> Result<()> {
        if self.desktop.quitting.get() {
            return Ok(());
        }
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
                self.apply_preferences();
            }
            Change::Retention => self.keep_on_exit = db.keep_on_exit()?,
            Change::Bookmarks => self.bookmarks = db.bookmarks()?,
            Change::Transfer => self.transfer_notice = db.get("transfer_notice")?.flatten(),
            Change::Extensions => {
                if matches!(self.panel, super::Panel::Popup(_)) {
                    // The other window may have removed or reordered the rows.
                    self.show(super::Panel::None);
                }
                self.extensions = self.desktop.db.get("extensions")?.unwrap_or_default();
                self.extension_revision = self.desktop.extension_revision.get();
            }
            Change::History => {
                if self.panel == super::Panel::History {
                    self.history = db.history(4000)?;
                }
            }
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
