//! Dioxus owns only the trusted browser chrome. External documents have separate
//! WebViews, independent navigation policies and no route to this virtual DOM.
use crate::{
    engine::{Event, RoundedFrame, SystemRenderer, Viewport},
    profile::Profile,
    service::LocalService,
    tabs::Tabs,
};
use anyhow::Result;
use bun_automation::{Action, Inbox, TabId};
use bun_core::settings::{Settings, SidebarSide, UiState};
use bun_core::{
    library::{Bookmarks, HistoryEntry},
    session::{SessionWindow, WindowState},
};
use bun_shell::{Layout, Rect, SidebarPlacement, CONTENT_GAP, CONTENT_RADIUS};
use dioxus::prelude::*;
use dioxus_desktop::{
    tao::dpi::{PhysicalPosition, PhysicalSize},
    tao::event::{Event as WindowEvent, WindowEvent as WindowAction},
    Config, DesktopContext, LogicalSize, WindowBuilder,
};
use std::{cell::RefCell, path::Path, rc::Rc, time::Duration};
use tokio::sync::mpsc;

mod actions;
mod chrome;
mod context;
#[cfg(all(test, target_arch = "x86_64", any(windows, target_os = "linux")))]
mod controls_test;
mod extensions;
mod find;
mod icons;
mod instance;
mod language;
mod library;
mod menu;
mod passwords;
mod restart;
mod settings;
mod styles;
mod theme;
mod updates;
mod windows;
use crate::shortcuts::Shortcut;
use actions::{Grip, Panel};
pub use language::{Language, Section};
use windows::{Change, Desktop};

#[derive(Clone, Copy)]
struct CopyNotice {
    key: &'static str,
    timer: dioxus::dioxus_core::Task,
}

fn copy_text(
    text: &str,
    mut notice: Signal<Option<CopyNotice>>,
    key: &'static str,
    millis: u64,
) -> Result<()> {
    // On X11 the selection owner must keep serving the text after the button
    // and its panel disappear. GTK owns the selection for the application.
    #[cfg(target_os = "linux")]
    gtk::Clipboard::get(&gtk::gdk::SELECTION_CLIPBOARD).set_text(text);
    #[cfg(not(target_os = "linux"))]
    arboard::Clipboard::new()?.set_text(text)?;

    if let Some(previous) = notice.take() {
        previous.timer.cancel();
    }
    let timer = spawn(async move {
        tokio::time::sleep(Duration::from_millis(millis)).await;
        notice.set(None);
    });
    notice.set(Some(CopyNotice { key, timer }));
    Ok(())
}

struct Launch {
    desktop: Rc<Desktop>,
    first: bool,
    resumed: bool,
    saved: SessionWindow,
    additional: Vec<SessionWindow>,
    url: Option<String>,
    inbox: RefCell<Option<Inbox>>,
}

fn config(root: &Path, placement: Option<WindowState>) -> Config {
    let icon =
        dioxus_desktop::icon_from_memory(include_bytes!("../../../../assets/bun-icon-256.png"))
            .ok();
    let mut window = WindowBuilder::new()
        .with_title("Bun")
        .with_decorations(false)
        .with_window_icon(icon)
        .with_inner_size(LogicalSize::new(1200., 800.))
        .with_min_inner_size(LogicalSize::new(720., 480.));
    if let Some(pos) =
        placement.filter(|p| (400..=16000).contains(&p.w) && (300..=10000).contains(&p.h))
    {
        window = window
            .with_inner_size(PhysicalSize::new(pos.w as u32, pos.h as u32))
            .with_maximized(pos.maximized);
        if (-16000..=16000).contains(&pos.x) && (-10000..=10000).contains(&pos.y) {
            window = window.with_position(PhysicalPosition::new(pos.x, pos.y));
        }
    }
    let config = Config::new()
        .with_window(window)
        .with_menu(None)
        // Keep native editing commands in inputs. Tabs and bookmark tiles
        // already provide their own menus; never expose shell navigation.
        .with_disable_context_menu(false)
        .with_custom_head(
            r#"<script>document.addEventListener('contextmenu', e => {
            if (!e.target.closest('input,textarea,[contenteditable=true]')) e.preventDefault();
        });
        // Capture during pointerdown, before a fast drag reaches a native child.
        document.addEventListener('pointerdown', e => {
            if (e.button !== 0 || !e.isTrusted) return;
            const handle = e.target.closest('.split-handle,.sidebar-resizer');
            if (handle && !handle.closest('[inert]')) handle.setPointerCapture(e.pointerId);
        }, true);</script>"#
                .into(),
        )
        .with_disable_drag_drop_handler(true)
        .with_background_color((18, 19, 26, 255))
        .with_data_directory(root.join("chrome"))
        .with_navigation_handler(|_| false);
    #[cfg(windows)]
    let config = config.with_windows_browser_args(crate::engine::local_webview_args());
    config
}

pub fn launch(
    profile: Profile,
    service: LocalService,
    mut temp: Option<crate::isolation::PrivateDir>,
    url: Option<String>,
    inbox: Option<Inbox>,
    resume_transfer: bool,
) -> Result<()> {
    let restored = resume_transfer
        .then(|| restart::Restart::receive(&profile))
        .transpose()?;
    let (sender, incoming) = mpsc::channel(32);
    let mut instance = if temp.is_none() && inbox.is_none() {
        let Some(owner) = instance::Instance::start(&profile.root, url.as_deref(), sender)? else {
            return Ok(());
        };
        Some(owner)
    } else {
        None
    };
    let mut saved = profile
        .session()?
        .map(|s| s.windows)
        .unwrap_or_default()
        .into_iter();
    let primary = saved.next().unwrap_or_default();
    let cfg = config(&profile.root, primary.window);
    #[cfg(all(test, target_arch = "x86_64", any(windows, target_os = "linux")))]
    let cfg = controls_test::test_loop(cfg);
    let desktop = Desktop::new(profile, service, temp.is_some(), inbox.is_some(), incoming)?;
    #[cfg(windows)]
    if instance.is_some() {
        desktop
            .pages
            .track_cookie_store(!desktop.db.keep_on_exit()?.cookies)?;
    }
    #[cfg(windows)]
    let cfg = {
        // Only a persistent window with a launch URL needs a page at startup.
        let pages = (url.is_some() && !desktop.ephemeral).then(|| desktop.pages.clone());
        cfg.with_on_window(move |window, _| {
            // Dioxus hides the first window until the UI loads. Without a
            // foreground window, WebView2 can reject focus on that hidden host.
            // SAFETY: this queries the desktop without using the returned handle.
            if unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow() }
                .is_null()
            {
                window.set_visible(true);
            }
            if let Some(pages) = &pages {
                pages.schedule_first_page(window);
            }
        })
    };
    if let Some((sites, notice)) = restored {
        desktop.pages.restore_sites(sites);
        desktop.db.put("transfer_notice", &notice)?;
    }
    let restart = desktop.restart.clone();
    // Automation may attach to a persistent profile while Bun is open. Only
    // the owner of the instance lock can finalize the profile.
    let persistent = instance.as_ref().map(|_| desktop.clone());
    let disposable = desktop.pages.cleanups.clone();
    #[cfg(any(windows, target_os = "linux"))]
    let cleanup = desktop.pages.private_cleanup();
    let ctx = Rc::new(Launch {
        desktop,
        first: true,
        resumed: resume_transfer,
        saved: primary,
        additional: saved.take(15).collect(),
        url,
        inbox: RefCell::new(inbox),
    });
    let dom = VirtualDom::new(app).with_root_context(ctx);
    let cfg = cfg.with_custom_event_handler(move |event, _| {
        if matches!(event, WindowEvent::LoopDestroyed) {
            // A transfer restart continues the same session through a private
            // pipe. Apply deletion once, on actual exit, under the instance lock.
            if let Some(desktop) = persistent.as_ref().filter(|_| restart.borrow().is_none()) {
                desktop.finish_profile();
            }
            drop(instance.take());
            if let Some(dir) = temp.take() {
                #[cfg(any(windows, target_os = "linux"))]
                cleanup(dir.path());
                dir.cleanup();
            }
            disposable.finish();
            if let Some(next) = restart.take() {
                if let Err(e) = next.finish() {
                    eprintln!("Bun snapshot restart: {e}");
                    std::process::exit(1);
                }
            }
        }
    });
    dioxus_desktop::launch::launch_virtual_dom_blocking(dom, cfg)
}

#[cfg(all(test, windows))]
#[test]
fn private_profile_waits_for_delayed_webview_file_release() {
    use std::os::windows::fs::OpenOptionsExt;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().to_owned();
    let lock = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .share_mode(0)
        .open(path.join("LOCK"))
        .unwrap();
    let release = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(3500));
        drop(lock);
    });
    remove_private_profile(dir.path());
    release.join().unwrap();
    assert!(!path.try_exists().unwrap());
}

pub(crate) fn remove_private_profile(path: &Path) {
    // WebView2's browser process can outlive Controller::Close briefly. Only
    // retry removal of the directory allocated by this process, after the last
    // window has closed. Nothing here accepts a user-supplied path.
    let limit = Duration::from_secs(if cfg!(windows) { 10 } else { 3 });
    let start = std::time::Instant::now();
    let mut delay = Duration::from_millis(25);
    loop {
        match std::fs::remove_dir_all(path) {
            Ok(()) => return,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
            Err(error) if start.elapsed() >= limit => {
                eprintln!(
                    "Bun: temporary cleanup deferred until next launch (OS code {:?})",
                    error.raw_os_error()
                );
                return;
            }
            Err(_) => {}
        }
        std::thread::sleep(delay.min(limit.saturating_sub(start.elapsed())));
        delay = (delay * 2).min(Duration::from_millis(400));
    }
}

fn physical_side(side: SidebarSide, lang: Language) -> SidebarSide {
    match (lang.rtl(), side) {
        (true, SidebarSide::Left) => SidebarSide::Right,
        (true, SidebarSide::Right) => SidebarSide::Left,
        _ => side,
    }
}

fn page_frame(window: &DesktopContext, ui: &UiState, lang: Language) -> Viewport {
    let size = window.inner_size();
    let scale = window.scale_factor() as f32;
    let side = match physical_side(ui.sidebar_side, lang) {
        SidebarSide::Top => SidebarPlacement::Top,
        SidebarSide::Left => SidebarPlacement::Left,
        SidebarSide::Right => SidebarPlacement::Right,
    };
    let layout = Layout::for_window(
        size.width as i32,
        size.height as i32,
        scale,
        ui.sidebar_width.into(),
        ui.toolbar_height.into(),
        ui.tab_height.into(),
        side,
    );
    if side == SidebarPlacement::Top {
        Viewport {
            bounds: layout.content,
            clip: None,
        }
    } else {
        let px = |logical: i32| (logical as f32 * scale).round() as i32;
        let bounds = layout.inset_content(px(CONTENT_GAP)).content;
        Viewport {
            bounds,
            clip: Some(RoundedFrame {
                bounds,
                radius: px(CONTENT_RADIUS),
                colors: theme::corner_colors(ui),
            }),
        }
    }
}

#[derive(Default)]
struct PagePreview {
    src: Option<String>,
    loaded: bool,
}

struct State {
    desktop: Rc<Desktop>,
    window: DesktopContext,
    #[cfg(windows)]
    minimized: bool,
    tabs: Tabs,
    settings: Settings,
    keep_on_exit: crate::profile::KeepOnExit,
    bookmarks: Bookmarks,
    extensions: Vec<extensions::Extension>,
    extension_revision: u64,
    popup: crate::engine::PopupHost,
    history: Vec<HistoryEntry>,
    transfer_notice: Option<settings::TransferNotice>,
    lang: Language,
    panel: Panel,
    grip: Option<actions::Resize>,
    browser_fullscreen: bool,
    frame_id: u64,
    previews: std::collections::HashMap<TabId, PagePreview>,
    omnibox: Option<Rc<MountedData>>,
    closed: Vec<String>,
    zoom: std::collections::HashMap<u64, i8>,
    find: find::Find,
    events: mpsc::UnboundedSender<Event>,
    error: String,
    vault: std::cell::OnceCell<std::sync::Arc<crate::vault::Vault>>,
    protection: Option<crate::vault::Mode>,
}

impl State {
    fn new(
        ctx: &Launch,
        window: DesktopContext,
        events: mpsc::UnboundedSender<Event>,
        opened: mpsc::Sender<String>,
        setup: crate::engine::PageSetup,
    ) -> Result<Self> {
        let desktop = &ctx.desktop;
        let settings = desktop.db.settings()?;
        let lang = Language::new(&settings.language);
        let renderer = SystemRenderer::new(
            &window,
            desktop.pages.clone(),
            events.clone(),
            opened,
            setup,
        )?;
        let popup = renderer.popup_host();
        let mut tabs = Tabs::new(Box::new(renderer), page_frame(&window, &settings.ui, lang));
        tabs.restore(&ctx.saved, true, false)?;
        // Even a prebuilt page must not navigate before its extensions are read.
        let extensions = desktop.db.get("extensions")?.unwrap_or_default();
        if let Some(url) = &ctx.url {
            if ctx.saved.tabs.is_empty() {
                tabs.apply(Action::Open(url.clone()))?;
            } else {
                tabs.apply(Action::NewTab(Some(url.clone())))?;
            }
        }
        let welcome = ctx.first
            && !desktop.automated
            && !desktop.ephemeral
            && !desktop.db.get::<bool>("welcome")?.unwrap_or_default();
        let mut state = Self {
            desktop: desktop.clone(),
            window,
            #[cfg(windows)]
            minimized: false,
            tabs,
            settings,
            keep_on_exit: desktop.db.keep_on_exit()?,
            bookmarks: desktop.db.bookmarks()?,
            extensions,
            extension_revision: desktop.extension_revision.get(),
            popup,
            transfer_notice: desktop.db.get("transfer_notice")?.flatten(),
            history: Vec::new(),
            lang,
            panel: if ctx.resumed {
                Panel::Settings(Section::Transfer)
            } else if welcome {
                Panel::Welcome
            } else {
                Panel::None
            },
            grip: None,
            browser_fullscreen: false,
            frame_id: 0,
            previews: Default::default(),
            omnibox: None,
            closed: Vec::new(),
            zoom: Default::default(),
            find: Default::default(),
            events,
            error: String::new(),
            vault: Default::default(),
            protection: (!cfg!(any(windows, target_os = "linux")))
                .then_some(crate::vault::Mode::Disabled),
        };
        state.resize();
        state.save_window()?;
        Ok(state)
    }

    fn is_fullscreen(&self) -> bool {
        self.browser_fullscreen || self.tabs.fullscreen_page.is_some()
    }

    fn sync_fullscreen(&mut self) {
        let enabled = self.is_fullscreen();
        if self.window.fullscreen().is_some() != enabled {
            #[cfg(windows)]
            windows::fullscreen_frame(&self.window, enabled);
            self.window.set_fullscreen(enabled);
        }
        self.resize();
    }

    fn exit_page_fullscreen(&mut self) {
        if let Some(owner) = self.tabs.fullscreen_page.take() {
            // Esc and F11 can be consumed by our native shortcut handler.
            self.tabs.inject(
                owner,
                "document.fullscreenElement && void document.exitFullscreen()",
            );
            self.sync_fullscreen();
        }
    }

    fn page_viewport(&self) -> Viewport {
        let mut viewport = if self.is_fullscreen() {
            let size = self.window.inner_size();
            Viewport {
                bounds: Rect::new(0, 0, size.width as i32, size.height as i32),
                clip: None,
            }
        } else {
            page_frame(&self.window, &self.settings.ui, self.lang)
        };
        if self.panel == Panel::Find {
            let reserved = (self.window.scale_factor() * 50.).round() as i32;
            viewport.bounds.y += reserved;
            viewport.bounds.h = (viewport.bounds.h - reserved).max(0);
        }
        viewport
    }

    fn resize(&mut self) {
        let minimized = cfg!(windows) && self.window.is_minimized();
        #[cfg(windows)]
        if self.minimized != minimized {
            // WebView2 does not automatically hide the controls' WebView
            // when its top-level window is minimized.
            match crate::engine::set_visibility(&self.window.webview, !minimized) {
                Ok(()) => self.minimized = minimized,
                Err(e) => self.error = e.to_string(),
            }
        }
        if let Panel::Popup(index) = self.panel {
            let result = self.popup.place(self.popup_area(index));
            self.record(result);
        }
        // A hidden WebView2 can defer CapturePreview until it becomes visible again.
        let covered = self.panel.hides_page() && self.previews.values().all(|p| p.loaded);
        if let Err(e) = self.tabs.set_viewport(
            self.page_viewport(),
            self.window.scale_factor(),
            covered || self.grip.is_some_and(|r| r.kind == Grip::Sidebar) || minimized,
        ) {
            self.error = e.to_string();
        }
    }

    fn blocked(&self) -> usize {
        self.tabs.active_page().map_or(0, |p| p.blocked())
    }

    // A Dioxus DOM event can run inside WebView2's synchronous resource
    // callback. Creating a second controller there deadlocks its message pump.
    // Let the GUI loop finish replying to the document before changing pages.
    fn act(&self, action: Action) {
        let _ = self.events.send(Event::Command(action));
    }

    fn perform(&mut self, action: Action) {
        self.error.clear();
        self.exit_page_fullscreen();
        if self.panel != Panel::None {
            self.show(Panel::None);
        }
        if let Action::Close(id) = action {
            self.zoom.remove(&id);
            if let Some(tab) = self.tabs.all().find(|t| {
                t.id == id && !self.tabs.is_disposable(id) && !crate::tabs::internal(&t.url)
            }) {
                if self.closed.len() >= 25 {
                    self.closed.remove(0);
                }
                self.closed.push(tab.url.clone());
            }
        }
        let focus = matches!(
            action,
            Action::Open(_) | Action::NewTab(Some(_)) | Action::Activate(_)
        );
        if let Err(e) = self.tabs.apply(action).and_then(|_| self.save_window()) {
            self.error = e.to_string();
        } else if focus {
            if let Ok(page) = self.tabs.active_page() {
                let _ = page.focus();
            }
        } else if self.tabs.active().url == bun_core::url::NEWTAB_URL {
            self.address();
        }
    }

    fn event(&mut self, event: Event) -> Result<()> {
        match event {
            Event::Location(id, url) => {
                self.tabs.location(id, url);
                self.save_window()?;
            }
            Event::Shortcut(id, key) => {
                if self.tabs.visible(id) {
                    self.shortcut(key);
                }
            }
            #[cfg(windows)]
            Event::PageFullscreen(id, entered) => {
                if entered {
                    if !self.tabs.visible(id) || self.panel.hides_page() || self.grip.is_some() {
                        return Ok(());
                    }
                    if self.panel == Panel::Find {
                        self.show(Panel::None);
                    }
                    self.tabs.fullscreen_page = Some(id);
                } else if self.tabs.fullscreen_page == Some(id) {
                    self.tabs.fullscreen_page = None;
                } else {
                    return Ok(());
                }
                self.sync_fullscreen();
            }
            Event::Preview(frame, tab, bytes) => {
                if frame == self.frame_id {
                    if let (Some(preview), Some(bytes)) = (self.previews.get_mut(&tab), bytes) {
                        use base64::{engine::general_purpose::STANDARD, Engine};
                        const PREFIX: &str = "data:image/png;base64,";
                        let mut src =
                            String::with_capacity(PREFIX.len() + bytes.len().div_ceil(3) * 4);
                        src.push_str(PREFIX);
                        STANDARD.encode_string(bytes, &mut src);
                        preview.src = Some(src);
                    } else {
                        self.finish_preview(frame, tab, false);
                    }
                }
            }
            Event::Found(id, count, index) => {
                if self.find.request == id {
                    self.find.pending = false;
                    self.find.count = count;
                    self.find.index = index;
                }
            }
            Event::CheckPicker(id, deadline) => {
                if self.tabs.visible(id) {
                    self.check_picker(id, deadline);
                }
            }
            Event::Started(id, url) => {
                if self.tabs.fullscreen_page == Some(id) {
                    self.exit_page_fullscreen();
                }
                if self.tabs.page_for(id).is_none() {
                    return Ok(());
                }
                let script = self.desktop.pages.policy.read().cosmetic_script(&url);
                self.tabs.inject(id, &script);
                self.tabs.started(id, url);
            }
            Event::Favicon(id, url, png) => {
                if self.tabs.is_disposable(id.tab) {
                    return Ok(());
                }
                if let Some(icon) = self.tabs.favicon(id, &url, &png) {
                    if let Some(mark) = self.bookmarks.items.iter_mut().find(|m| m.url == url) {
                        if mark.icon.as_ref() != Some(&icon) {
                            self.desktop.db.save_icon(&url, &icon)?;
                            mark.icon = Some(icon);
                            self.notify(Change::Bookmarks);
                        }
                    }
                }
            }
            Event::Loaded(id, url) => {
                if self.tabs.is_disposable(id.tab) {
                    // Shield already ran at Started. Skip all profile side effects.
                    self.tabs.loaded(id, url);
                    return Ok(());
                }
                if let Some(tab) = self.tabs.loaded(id, url.clone()) {
                    self.desktop.db.visit(&HistoryEntry {
                        url: tab.url.clone(),
                        title: tab.title.clone(),
                        visited_at: bun_transfer::unix_now(),
                    })?;
                    if let Some(write) = self
                        .tabs
                        .page_for(id)
                        .and_then(|page| self.desktop.pages.apply_storage(&url, page))
                    {
                        let events = self.events.clone();
                        spawn(async move {
                            if write.await.is_err() {
                                let _ = events.send(Event::RestoreFailed(
                                    "Could not restore local storage. Reload the site to retry.",
                                ));
                            }
                        });
                    }
                    self.apply_extensions(id, &url);
                    self.notify(Change::History);
                    self.save_window()?;
                }
            }
            Event::RestoreFailed(message) => self.error = message.into(),
            Event::Interrupted(view) => {
                self.tabs.interrupted(view, None);
                self.save_window()?;
            }
            Event::Failed(id, error) => {
                let blocked = error == crate::phishing::BLOCKED;
                self.error = if blocked {
                    self.lang.t(crate::phishing::BLOCKED).to_string()
                } else if self.desktop.db.is_isolated() {
                    self.lang
                        .t("Private page unavailable. Check Tor. Direct connections are disabled.")
                        .to_string()
                } else {
                    error.clone()
                };
                self.tabs.failed(id, error);
                if blocked {
                    // The provisional address was saved when navigation began.
                    self.save_window()?;
                }
            }
            Event::Title(id, title) => {
                if self.tabs.is_disposable(id.tab) {
                    self.tabs.title(id, title);
                    return Ok(());
                }
                if let Some(tab) = self.tabs.title(id, title) {
                    if !tab.loading {
                        self.desktop.db.update_title(&tab.url, &tab.title)?;
                    }
                    if self.bookmarks.update_auto_title(&tab.url, &tab.title) {
                        self.desktop.db.save_bookmarks(&self.bookmarks)?;
                        self.notify(Change::Bookmarks);
                    }
                    self.save_window()?;
                }
            }
            Event::Command(action) => self.perform(action),
            Event::OpenInTab(id, url) => {
                // The address bar belongs to the tab that rendered it. It may
                // have been closed or replaced while its event was queued.
                if self.tabs.active().id == id {
                    self.perform(Action::Open(url));
                }
            }
            Event::Split(left, right) => {
                self.exit_page_fullscreen();
                self.show(Panel::None);
                self.tabs.split_with(left, right)?;
                self.save_window()?;
            }
            Event::Open(url) => self.perform(Action::NewTab(Some(url))),
            Event::External(url) => {
                if self.window.is_minimized() {
                    self.window.set_minimized(false);
                    // A synchronous resize event can race this mutable borrow.
                    self.resize();
                }
                self.window.set_focus();
                if let Some(url) = url {
                    self.perform(Action::NewTab(Some(url)));
                }
            }
            Event::OpenPopup(index) => self.open_popup(index)?,
            Event::ClosePopup(id) if self.popup.id == id && self.popup.web.is_some() => {
                self.show(Panel::None)
            }
            Event::ResizePopup(id, w, h) if self.popup.id == id && self.popup.web.is_some() => {
                self.popup.size = (w.clamp(160, 720), h.clamp(80, 640));
                self.resize();
            }
            Event::ClosePopup(_) | Event::ResizePopup(..) => {}
            Event::PopupRequest(id, request) => {
                if let Some(index) = self.popup_index(id) {
                    self.popup_request(id, index, request)?;
                }
            }
            Event::PopupReply(id, seq, value) => self.popup.reply(id, seq, value)?,
            Event::PopupBadge(id, text) => {
                if let Some(index) = self.popup_index(id) {
                    self.extensions[index].badge = text;
                }
            }
            Event::Download {
                view,
                url,
                hint,
                transfer,
            } => {
                if self.tabs.page_for(view).is_some() {
                    self.tabs.interrupted(view, Some(&url));
                    if self.tabs.is_disposable(view.tab) {
                        self.error = self
                            .lang
                            .t("Downloads are disabled in disposable tabs")
                            .into();
                        return Ok(());
                    }
                    self.request_download(url, hint, transfer, Some(view));
                }
            }
            Event::Picked(id, rule) => {
                if self.tabs.active_view() == Some(id) && !self.tabs.is_disposable(id.tab) {
                    self.apply_picked(rule);
                }
            }
        }
        Ok(())
    }
}

fn app() -> Element {
    let ctx = use_context::<Rc<Launch>>();
    let window = dioxus_desktop::use_window();
    let window_id = window.id();
    let init = use_hook(move || -> Result<Signal<State>, String> {
        let (sender, mut events) = mpsc::unbounded_channel();
        // Wry dispatches window.open on another thread on Windows. The main
        // event queue can carry GUI-only download objects, so pass URLs alone.
        let (opened, mut urls) = mpsc::channel(16);
        let (menus, setup) = context::setup(&window);
        let mut state = Signal::new(
            State::new(&ctx, window.clone(), sender, opened, setup).map_err(|e| e.to_string())?,
        );
        menus.bind(state);
        if !ctx.desktop.ephemeral && !ctx.desktop.automated {
            let desktop = ctx.desktop.clone();
            let own = state.read().events.clone();
            desktop.focused.replace(Some(own.downgrade()));
            // Each live window can keep receiving after the first one closes.
            spawn(async move {
                while let Some(url) = desktop.incoming.lock().await.recv().await {
                    let target = desktop.focused.borrow().as_ref().and_then(|s| s.upgrade());
                    let _ = target.as_ref().unwrap_or(&own).send(Event::External(url));
                }
            });
        }
        #[cfg(all(test, target_arch = "x86_64", any(windows, target_os = "linux")))]
        if ctx.first {
            spawn(controls_test::exercise(state));
        }
        for saved in &ctx.additional {
            ctx.desktop.new_window(&window, saved.clone());
        }
        if ctx.first
            && !cfg!(test)
            && updates::PORTABLE
            && !ctx.desktop.ephemeral
            && !ctx.desktop.automated
        {
            updates::start(state);
        }
        let mut changes = ctx.desktop.changes.subscribe();
        let desktop = ctx.desktop.clone();
        spawn(async move {
            loop {
                desktop.downloads.reap_finished().await;
            }
        });
        spawn(async move {
            use tokio::sync::broadcast::error::RecvError;
            loop {
                let updates = match changes.recv().await {
                    Ok((id, _)) if id == window_id => continue,
                    Ok((_, change)) => vec![change],
                    Err(RecvError::Lagged(_)) => vec![
                        Change::Preferences,
                        Change::Retention,
                        Change::Bookmarks,
                        Change::Extensions,
                        Change::History,
                        Change::Transfer,
                    ],
                    Err(RecvError::Closed) => break,
                };
                for change in updates {
                    let mut ui = state.write();
                    if let Err(e) = ui.refresh(change) {
                        ui.error = e.to_string();
                    }
                }
            }
        });
        if let Some(mut inbox) = ctx.inbox.borrow_mut().take() {
            spawn(async move {
                while let Some(request) = inbox.recv().await {
                    let changed = !matches!(
                        request.action,
                        Action::List | Action::Evaluate(_) | Action::Screenshot
                    );
                    let mut ui = state.write();
                    if changed {
                        ui.exit_page_fullscreen();
                    }
                    ui.tabs.handle(request);
                    if changed {
                        if let Err(e) = ui.save_window() {
                            ui.error = e.to_string();
                        }
                    }
                }
                state.read().desktop.quit(&window);
            });
        }
        spawn(async move {
            loop {
                let event = tokio::select! {
                    Some(event) = events.recv() => event,
                    Some(url) = urls.recv() => Event::Open(url),
                    else => break,
                };
                let mut ui = state.write();
                if let Err(e) = ui.event(event) {
                    ui.error = e.to_string();
                }
            }
        });
        spawn(async move {
            const IDLE: Duration = Duration::from_secs(120);
            loop {
                // A fresh in-memory WebKit context cannot resume a discarded login.
                if cfg!(target_os = "linux") && state.peek().desktop.db.is_isolated() {
                    break;
                }
                let delay = state.peek().tabs.idle_delay(IDLE);
                tokio::time::sleep(delay).await;
                for (id, stamp, response) in state.peek().tabs.check_inactive(IDLE) {
                    spawn(async move {
                        if crate::tabs::form_allows_discard(response, Duration::from_secs(3)).await
                        {
                            state.write().tabs.suspend_checked(id, stamp);
                        }
                    });
                }
            }
        });
        Ok(state)
    });
    let mut state = match init {
        Ok(state) => state,
        Err(e) => return rsx! {p { color:"white",role:"alert","Bun: {e}"}},
    };
    use_context_provider(|| state);
    let hover = use_context_provider(chrome::BookmarkHover::new);
    dioxus_desktop::use_wry_event_handler(move |event, _| {
        if let WindowEvent::WindowEvent {
            window_id: id,
            event: WindowAction::Focused(focused),
            ..
        } = event
        {
            if *id == window_id && *focused {
                if let Ok(ui) = state.try_read() {
                    ui.desktop.focused.replace(Some(ui.events.downgrade()));
                }
            } else if *id == window_id {
                hover.cancel();
                if let Ok(mut ui) = state.try_write() {
                    if ui.panel == Panel::BookmarksHover {
                        ui.show(Panel::None);
                    }
                    ui.cancel_resize();
                }
            }
        }
        #[cfg(target_os = "macos")]
        if let WindowEvent::Opened { urls } = event {
            if let Ok(mut ui) = state.try_write() {
                if ui.window.is_focused() {
                    for url in urls
                        .iter()
                        .filter_map(|u| bun_automation::web_url(u.as_str()).ok())
                    {
                        ui.act(Action::NewTab(Some(url)));
                    }
                }
            }
        }
        if let WindowEvent::WindowEvent {
            window_id: id,
            event: WindowAction::Resized(_) | WindowAction::ScaleFactorChanged { .. },
            ..
        } = event
        {
            if *id == window_id {
                if let Ok(mut state) = state.try_write() {
                    state.resize();
                }
            }
        }
    });
    rsx! { chrome::Shell {} }
}
