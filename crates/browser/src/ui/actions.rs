use super::{Change, Language, Section, State};
use crate::{shortcuts::Shortcut, tabs::internal};
use anyhow::Result;
use bun_automation::{Action, Navigation, Output, TabId};
use bun_core::{
    settings::{Settings, SidebarSide, SIDEBAR_WIDTH_RANGE},
    url::{site_key_of, DONATE_URL, NEWTAB_URL},
};
use dioxus::prelude::*;
use std::time::Duration;
use tokio::sync::oneshot;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Panel {
    None,
    Welcome,
    Menu,
    Bookmarks,
    BookmarksHover,
    Find,
    Settings(Section),
    History,
    Downloads,
    Extensions,
    Popup(usize),
    TabMenu(TabId, i32, i32),
    NewTabMenu(i32, i32),
}

impl Panel {
    pub fn hides_page(self) -> bool {
        !matches!(self, Self::None | Self::Find)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Grip {
    Sidebar,
    Split,
}

#[derive(Clone, Copy)]
pub(super) struct Resize {
    pub kind: Grip,
    pub pointer: i32,
    start_x: f64,
    start_width: u16,
    start_ratio: u8,
}

impl State {
    pub(super) fn disposable_tab(&mut self) {
        self.show(Panel::None);
        if self.desktop.automated {
            self.error = self
                .lang
                .t("Disposable tabs are unavailable during automation")
                .into();
            return;
        }
        let result = self.tabs.disposable().and_then(|_| self.save_window());
        self.record(result);
        self.address();
    }

    pub(super) fn private_window(&mut self) {
        self.show(Panel::None);
        if self.desktop.automated {
            self.error = self
                .lang
                .t("Private windows are unavailable during automation")
                .into();
            return;
        }
        let result = std::env::current_exe()
            .and_then(|exe| std::process::Command::new(exe).arg("--ephemeral").spawn());
        if result.is_err() {
            self.error = self.lang.t("Unable to start an isolated process").into();
        }
    }

    pub fn record<T>(&mut self, result: Result<T>) {
        if let Err(e) = result {
            self.error = e.to_string();
        }
    }

    pub fn save_preferences(&mut self, change: impl FnOnce(&mut Settings)) {
        let mut settings = self.settings.clone();
        change(&mut settings);
        settings = settings.sanitized();
        if settings == self.settings {
            return;
        }
        if let Err(e) = self.desktop.db.save_settings(&settings) {
            self.error = e.to_string();
            return;
        }
        self.settings = settings;
        self.apply_preferences();
        self.notify(Change::Preferences);
    }

    pub fn apply_preferences(&mut self) {
        self.lang = Language::new(&self.settings.language);
        #[cfg(target_os = "linux")]
        self.tabs
            .restrict_cookies(self.settings.block_third_party_cookies);
        self.desktop.pages.update_policy(
            &self.settings,
            self.desktop
                .db
                .extra_lists(&self.settings)
                .unwrap_or_default(),
            false,
        );
        self.resize();
    }

    pub fn bookmarks_changed(&mut self) {
        match self.desktop.db.save_bookmarks(&self.bookmarks) {
            Ok(()) => self.notify(Change::Bookmarks),
            Err(e) => self.error = e.to_string(),
        }
    }

    pub fn bookmark(&mut self) {
        self.bookmark_tab(self.tabs.active().id);
    }

    pub(super) fn bookmark_tab(&mut self, id: TabId) {
        if self.tabs.is_disposable(id) {
            return;
        }
        let Some(tab) = self.tabs.all().find(|t| t.id == id) else {
            return;
        };
        if internal(&tab.url) {
            return;
        }
        self.bookmarks
            .toggle(&tab.url, &tab.title, bun_transfer::unix_now());
        if let (Some(icon), Some(mark)) = (
            self.tabs.icon(id),
            self.bookmarks.items.iter_mut().find(|m| m.url == tab.url),
        ) {
            mark.icon = Some(icon.to_owned());
            if let Err(e) = self.desktop.db.save_icon(&tab.url, icon) {
                self.error = e.to_string();
            }
        }
        self.bookmarks_changed();
    }

    pub fn shield_on(&self) -> bool {
        let site = site_key_of(&self.tabs.active().url).unwrap_or_default();
        self.settings.shield_enabled_for_site(&site)
    }

    pub fn toggle_shield(&mut self) {
        if self.desktop.db.is_isolated() || self.tabs.is_disposable(self.tabs.active().id) {
            return;
        }
        if let Some(site) = site_key_of(&self.tabs.active().url) {
            self.save_preferences(|settings| {
                if !settings.adblock_enabled {
                    settings.adblock_enabled = true;
                    settings.disabled_sites.retain(|d| *d != site);
                } else {
                    settings.toggle_site(&site);
                }
            });
        } else {
            self.show(Panel::Settings(Section::Widgets));
        }
    }

    pub fn show(&mut self, panel: Panel) {
        let hovering = panel == Panel::BookmarksHover
            || (self.panel == Panel::BookmarksHover && panel == Panel::None);
        if panel != Panel::None {
            self.exit_page_fullscreen();
        }
        if matches!(self.panel, Panel::Popup(_)) {
            self.popup.close();
        }
        if self.panel == Panel::Welcome && panel != Panel::Welcome && self.protection.is_some() {
            let result = self.desktop.db.put("welcome", &true);
            self.record(result);
        }
        if panel == Panel::Find
            && (self.tabs.active().suspended || internal(&self.tabs.active().url))
        {
            return;
        }
        if self.panel == Panel::Find && panel != Panel::Find {
            self.find.clear(&self.tabs);
        }
        if panel == Panel::History {
            match self.desktop.db.history(4000) {
                Ok(items) => self.history = items,
                Err(e) => self.error = e.to_string(),
            }
        } else if self.panel == Panel::History {
            // Reopening history replaces the vector with a fresh query result.
            self.history = Vec::new();
        }
        if panel.hides_page() && !self.panel.hides_page() {
            self.snapshot();
        }
        if !panel.hides_page() {
            self.clear_previews();
        }
        self.panel = panel;
        self.resize();
        if !hovering {
            if panel != Panel::None {
                let _ = self.window.webview.focus();
            } else if let Ok(page) = self.tabs.active_page() {
                let _ = page.focus();
            }
        }
    }

    fn clear_previews(&mut self) {
        self.frame_id += 1;
        self.previews.clear();
    }

    // Native children sit above the shell. Keep both panes visible until
    // their replacements have loaded underneath the popup.
    fn snapshot(&mut self) {
        self.clear_previews();
        let frame_id = self.frame_id;
        for (tab, page) in self.tabs.visible_pages() {
            if self.tabs.is_disposable(tab) {
                continue;
            }
            self.previews.insert(tab, Default::default());
            let (reply, rx) = oneshot::channel();
            page.screenshot(reply);
            let events = self.events.clone();
            spawn(async move {
                // A failed or stalled capture must not keep the menu behind the page.
                let bytes = match tokio::time::timeout(Duration::from_secs(2), rx).await {
                    Ok(Ok(Ok(Output::Png(bytes)))) => Some(bytes),
                    _ => None,
                };
                let _ = events.send(crate::engine::Event::Preview(frame_id, tab, bytes));
            });
        }
    }

    pub(super) fn finish_preview(&mut self, frame: u64, tab: TabId, loaded: bool) {
        if self.frame_id != frame {
            return;
        }
        if let Some(preview) = self.previews.get_mut(&tab) {
            if loaded {
                preview.loaded = true;
            } else {
                self.previews.remove(&tab);
            }
            self.resize();
        }
    }

    pub fn toggle(&mut self, panel: Panel) {
        self.show(if self.panel == panel {
            Panel::None
        } else {
            panel
        });
    }

    pub fn support(&mut self) {
        let open = self.tabs.all().find(|t| t.url == DONATE_URL).map(|t| t.id);
        self.act(open.map_or_else(|| Action::NewTab(Some(DONATE_URL.into())), Action::Activate));
    }

    pub fn split(&mut self, left: TabId, right: TabId) {
        let _ = self.events.send(crate::engine::Event::Split(left, right));
    }

    pub fn unsplit(&mut self, remove: Option<TabId>) {
        self.tabs.unsplit(remove);
        self.show(Panel::None);
        let result = self.save_window();
        self.record(result);
    }

    pub fn begin_resize(&mut self, kind: Grip, event: PointerEvent) {
        use dioxus::html::input_data::MouseButton;
        if self.grip.is_some() || event.trigger_button() != Some(MouseButton::Primary) {
            return;
        }
        event.prevent_default();
        event.stop_propagation();
        let pointer = event.pointer_id();
        self.grip = Some(Resize {
            kind,
            pointer,
            start_x: event.client_coordinates().x,
            start_width: self.settings.ui.sidebar_width,
            start_ratio: self.tabs.ratio,
        });
        // Both panes follow the divider live. Hiding them here exposed the
        // shell background, since a hidden WebView2 defers its snapshot.
        if kind == Grip::Sidebar {
            self.snapshot();
        }
        self.resize();
    }

    pub fn drag(&mut self, x: f64) {
        let Some(resize) = self.grip else { return };
        match resize.kind {
            Grip::Sidebar => {
                let delta = if self.sidebar() == SidebarSide::Right {
                    resize.start_x - x
                } else {
                    x - resize.start_x
                };
                let width = f64::from(resize.start_width) + delta;
                let (min, max) = SIDEBAR_WIDTH_RANGE;
                self.settings.ui.sidebar_width = (width.round() as u16).clamp(min, max);
            }
            Grip::Split => {
                let scale = self.window.scale_factor();
                let area = self.page_viewport().bounds;
                let percent =
                    ((x * scale - area.x as f64) * 100. / area.w.max(1) as f64).clamp(0., 100.);
                let ratio = if percent < 6. {
                    0
                } else if percent > 94. {
                    100
                } else {
                    percent.round() as u8
                };
                if ratio != self.tabs.ratio {
                    self.tabs.ratio = ratio;
                    self.resize();
                }
            }
        }
    }

    pub fn cancel_resize(&mut self) {
        if let Some(resize) = self.grip.take() {
            match resize.kind {
                Grip::Split => self.tabs.ratio = resize.start_ratio,
                Grip::Sidebar => self.settings.ui.sidebar_width = resize.start_width,
            }
            self.clear_previews();
            self.resize();
        }
    }

    pub fn end_resize(&mut self) {
        match self.grip.take().map(|resize| resize.kind) {
            Some(Grip::Sidebar) => {
                let result = self.desktop.db.save_settings(&self.settings);
                self.record(result);
                self.notify(Change::Preferences);
            }
            Some(Grip::Split) => {
                if !(6..=94).contains(&self.tabs.ratio) {
                    self.tabs.unsplit(None);
                }
                self.tabs.ratio = self.tabs.ratio.clamp(15, 85);
            }
            None => return,
        }
        self.clear_previews();
        self.resize();
    }

    pub fn sidebar(&self) -> SidebarSide {
        super::physical_side(self.settings.ui.sidebar_side, self.lang)
    }

    pub fn address(&self) {
        let _ = self.window.webview.focus();
        if let Some(node) = self.omnibox.clone() {
            spawn(async move {
                let _ = node.set_focus(true).await;
            });
        }
    }

    pub fn shortcut(&mut self, key: Shortcut) {
        use Shortcut::*;
        if self.panel == Panel::Welcome && (key != Escape || self.protection.is_none()) {
            return;
        }
        let id = self
            .tabs
            .fullscreen_page
            .map_or(self.tabs.active().id, |view| view.tab);
        match key {
            NewTab => self.act(Action::NewTab(None)),
            Reopen => {
                if let Some(url) = self.closed.pop() {
                    self.act(Action::NewTab(Some(url)));
                }
            }
            CloseTab => self.act(Action::Close(id)),
            NewWindow => {
                self.show(Panel::None);
                self.desktop.new_window(&self.window, Default::default());
            }
            Address => {
                self.show(Panel::None);
                self.address();
            }
            Reload if self.tabs.active().suspended => self.act(Action::Activate(id)),
            Reload if self.tabs.active().url == NEWTAB_URL => self.address(),
            Reload => self.act(Action::Navigate(Navigation::Reload)),
            Cycle(step) => {
                let tabs: Vec<_> = self.tabs.all().map(|t| t.id).collect();
                let index = tabs.iter().position(|tab| *tab == id).unwrap_or_default() as isize;
                let target = (index + step as isize).rem_euclid(tabs.len() as isize);
                self.act(Action::Activate(tabs[target as usize]));
            }
            Index(index) => {
                let target = self.tabs.all().nth(index).map(|t| t.id);
                if let Some(id) = target {
                    self.act(Action::Activate(id));
                }
            }
            Back => self.act(Action::Navigate(Navigation::Back)),
            Forward => self.act(Action::Navigate(Navigation::Forward)),
            History => self.toggle(Panel::History),
            Downloads => self.toggle(Panel::Downloads),
            Bookmarks => self.toggle(Panel::Bookmarks),
            Bookmark => self.bookmark(),
            Settings => self.toggle(Panel::Settings(Section::General)),
            Menu => self.toggle(Panel::Menu),
            Find if self.panel == Panel::Find => {
                let _ = self.window.webview.focus();
                let _ = self.window.webview.evaluate_script(
                    "{const input=document.querySelector('.find-input');input?.focus();input?.select()}",
                );
            }
            Find => self.show(Panel::Find),
            FindNext(forward) => self.search(forward, true),
            Picker => self.pick_element(),
            Fullscreen if self.tabs.fullscreen_page.is_some() => {
                self.browser_fullscreen = false;
                self.exit_page_fullscreen();
            }
            Fullscreen => {
                self.browser_fullscreen = !self.browser_fullscreen;
                self.sync_fullscreen();
            }
            Escape => {
                if self.grip.is_some() {
                    self.cancel_resize();
                } else if self.panel != Panel::None {
                    self.show(Panel::None);
                } else if self.tabs.fullscreen_page.is_some() {
                    self.exit_page_fullscreen();
                } else if self.browser_fullscreen {
                    self.shortcut(Fullscreen);
                } else if self.tabs.split.is_some() {
                    self.unsplit(None);
                } else if self.tabs.active().loading {
                    self.act(Action::Navigate(Navigation::Stop));
                } else if let Ok(page) = self.tabs.active_page() {
                    let _ = page.focus();
                }
            }
            Print => {
                let result = self.tabs.active_page().and_then(|p| p.print());
                self.record(result);
            }
            Zoom(step) => {
                let zoom = self.zoom.entry(id).or_insert(10);
                *zoom = if step == 0 {
                    10
                } else {
                    (*zoom + step).clamp(3, 30)
                };
                let result = self
                    .tabs
                    .active_page()
                    .and_then(|p| p.zoom(*zoom as f64 / 10.));
                self.record(result);
            }
        }
    }
}
