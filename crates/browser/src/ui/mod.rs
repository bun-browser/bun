//! Dioxus owns only the trusted browser chrome. External documents have separate
//! WebViews, independent navigation policies and no route to this virtual DOM.
use crate::{
    engine::{Event, SystemRenderer, WEBVIEW_ARGS},
    profile::Profile,
    service::LocalService,
    tabs::Tabs,
};
use anyhow::Result;
use bun_automation::{Action, Inbox, Navigation};
use bun_core::settings::{Settings, SidebarSide, UiState};
use bun_core::{
    library::{Bookmarks, Downloads, HistoryEntry},
    session::{SessionWindow, WindowState},
};
use bun_shell::{Layout, Rect, SidebarPlacement, CONTENT_GAP};
use dioxus::prelude::*;
use dioxus_desktop::{
    tao::dpi::{PhysicalPosition, PhysicalSize},
    tao::event::{Event as WindowEvent, WindowEvent as WindowAction},
    Config, DesktopContext, LogicalSize, WindowBuilder,
};
use std::{cell::RefCell, path::Path, rc::Rc, time::Duration};
use tokio::sync::mpsc;

mod windows;
use windows::{Change, Desktop};

struct Launch {
    desktop: Rc<Desktop>,
    first: bool,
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
    Config::new()
        .with_window(window)
        .with_menu(None)
        .with_disable_context_menu(true)
        .with_disable_drag_drop_handler(true)
        .with_background_color((18, 19, 26, 255))
        .with_data_directory(root.join("chrome"))
        .with_windows_browser_args(WEBVIEW_ARGS)
        .with_navigation_handler(|_| false)
}

pub fn launch(
    profile: Profile,
    service: LocalService,
    mut temp: Option<tempfile::TempDir>,
    url: Option<String>,
    inbox: Option<Inbox>,
) -> Result<()> {
    let mut saved = profile
        .session()?
        .map(|s| s.windows)
        .unwrap_or_default()
        .into_iter();
    let primary = saved.next().unwrap_or_default();
    let cfg = config(&profile.root, primary.window);
    let ctx = Rc::new(Launch {
        desktop: Desktop::new(profile, service, temp.is_some(), inbox.is_some()),
        first: true,
        saved: primary,
        additional: saved.take(15).collect(),
        url,
        inbox: RefCell::new(inbox),
    });
    let dom = VirtualDom::new(app).with_root_context(ctx);
    let cfg = cfg.with_custom_event_handler(move |event, _| {
        if matches!(event, WindowEvent::LoopDestroyed) {
            if let Some(dir) = temp.take() {
                remove_private_profile(dir);
            }
        }
    });
    dioxus_desktop::launch::launch_virtual_dom_blocking(dom, cfg)
}

fn remove_private_profile(dir: tempfile::TempDir) {
    // WebView2's browser process can outlive Controller::Close briefly. Only
    // retry removal of the directory allocated by this process, after the last
    // window has closed. Nothing here accepts a user-supplied path.
    let path = dir.keep();
    for delay in [0, 25, 50, 100, 200, 400, 800, 1600] {
        std::thread::sleep(Duration::from_millis(delay));
        match std::fs::remove_dir_all(&path) {
            Ok(()) => return,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
            Err(e) if delay == 1600 => {
                eprintln!("temporary profile cleanup at {}: {e}", path.display())
            }
            Err(_) => {}
        }
    }
}

fn area(window: &DesktopContext, ui: &UiState) -> Rect {
    let size = window.inner_size();
    let scale = window.scale_factor() as f32;
    let side = match ui.sidebar_side {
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
        layout.content
    } else {
        layout
            .inset_content((CONTENT_GAP as f32 * scale).round() as i32)
            .content
    }
}

struct State {
    desktop: Rc<Desktop>,
    window: DesktopContext,
    tabs: Tabs,
    settings: Settings,
    bookmarks: Bookmarks,
    history: Vec<HistoryEntry>,
    downloads: Downloads,
    error: String,
}

impl State {
    fn new(
        ctx: &Launch,
        window: DesktopContext,
        events: mpsc::UnboundedSender<Event>,
    ) -> Result<Self> {
        let desktop = &ctx.desktop;
        let settings = desktop.db.settings()?;
        let renderer = SystemRenderer::new(
            &window,
            desktop.db.root.join("web"),
            desktop.ephemeral,
            events,
        )?;
        let mut tabs = Tabs::new(Box::new(renderer), area(&window, &settings.ui));
        tabs.restore(&ctx.saved, true, false)?;
        if let Some(url) = &ctx.url {
            if ctx.saved.tabs.is_empty() {
                tabs.apply(Action::Open(url.clone()))?;
            } else {
                tabs.apply(Action::NewTab(Some(url.clone())))?;
            }
        }
        let state = Self {
            desktop: desktop.clone(),
            window,
            tabs,
            settings,
            bookmarks: desktop.db.bookmarks()?,
            downloads: desktop.db.downloads()?,
            history: Vec::new(),
            error: String::new(),
        };
        state.save_window()?;
        Ok(state)
    }

    fn resize(&mut self) {
        if let Err(e) = self
            .tabs
            .set_viewport(area(&self.window, &self.settings.ui), false)
        {
            self.error = e.to_string();
        }
    }

    fn act(&mut self, action: Action) {
        self.error.clear();
        if let Err(e) = self.tabs.apply(action).and_then(|_| self.save_window()) {
            self.error = e.to_string();
        }
    }

    fn event(&mut self, event: Event) -> Result<()> {
        match event {
            Event::Started(id, url) => self.tabs.started(id, url),
            Event::Loaded(id, url) => {
                if let Some(tab) = self.tabs.loaded(id, url) {
                    self.desktop.db.visit(&HistoryEntry {
                        url: tab.url.clone(),
                        title: tab.title.clone(),
                        visited_at: bun_transfer::unix_now(),
                    })?;
                    self.notify(Change::History);
                    self.save_window()?;
                }
            }
            Event::Failed(id, error) => {
                self.error.clone_from(&error);
                self.tabs.failed(id, error);
            }
            Event::Title(id, title) => {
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
            Event::Open(url) => self.act(Action::NewTab(Some(url))),
            Event::Download(url, _) => self.error = format!("Download requested: {url}"),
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
        let mut state =
            Signal::new(State::new(&ctx, window.clone(), sender).map_err(|e| e.to_string())?);
        for saved in &ctx.additional {
            ctx.desktop.new_window(&window, saved.clone());
        }
        let mut changes = ctx.desktop.changes.subscribe();
        spawn(async move {
            use tokio::sync::broadcast::error::RecvError;
            loop {
                let updates = match changes.recv().await {
                    Ok((id, _)) if id == window_id => continue,
                    Ok((_, change)) => vec![change],
                    Err(RecvError::Lagged(_)) => vec![
                        Change::Preferences,
                        Change::Bookmarks,
                        Change::History,
                        Change::Downloads,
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
            while let Some(event) = events.recv().await {
                let mut ui = state.write();
                if let Err(e) = ui.event(event) {
                    ui.error = e.to_string();
                }
            }
        });
        spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(60)).await;
                state
                    .write()
                    .tabs
                    .suspend_inactive(Duration::from_secs(900));
            }
        });
        Ok(state)
    });
    let mut state = match init {
        Ok(state) => state,
        Err(e) => return rsx! {p { color:"white",role:"alert","Bun: {e}"}},
    };
    use_context_provider(|| state);
    dioxus_desktop::use_wry_event_handler(move |event, _| {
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
    rsx! { Shell {} }
}

#[component]
fn Shell() -> Element {
    let mut state = use_context::<Signal<State>>();
    let mut draft = use_signal(|| None::<String>);
    let ui = state.read();
    let url = &ui.tabs.active().url;
    let value = draft.read().clone().unwrap_or_else(|| {
        if crate::tabs::internal(url) {
            String::new()
        } else {
            url.clone()
        }
    });
    rsx! {
        main { position:"fixed",top:"0",left:"0",bottom:"0",right:"0",background:"#12131a",color:"#e8eaf2",
            div { display:"flex",height:"36px",
                for tab in ui.tabs.all() {
                    {let id=tab.id;rsx! {
                        button { key:"{id}",onclick:move |_|state.write().act(Action::Activate(id)), "{tab.title}" }
                        button { onclick:move |_|state.write().act(Action::Close(id)), "×" }
                    }}
                }
                button {onclick:move |_|state.write().act(Action::NewTab(None)), "+"}
                div { flex:"1", onmousedown:move |_|state.read().window.drag() }
                button {onclick:move |_|state.read().window.close(), "×"}
            }
            div { display:"flex",height:"44px",
                button {onclick:move |_|state.write().act(Action::Navigate(Navigation::Back)), "‹"}
                button {onclick:move |_|state.write().act(Action::Navigate(Navigation::Forward)), "›"}
                button {onclick:move |_|state.write().act(Action::Navigate(Navigation::Reload)), "↻"}
                input { value, flex:"1", placeholder:"Search or enter address",
                    oninput:move |e|draft.set(Some(e.value())),
                    onkeydown:move |e| if e.key()==Key::Enter {
                        if let Some(input)=draft.take() {
                            let engine=state.read().settings.search_engine;
                            if let Some(url)=bun_core::url::normalize_input_with(&input,engine) {state.write().act(Action::Open(url));}
                        }
                    }
                }
            }
            if !ui.error.is_empty() { p {role:"alert","{ui.error}"} }
        }
    }
}
