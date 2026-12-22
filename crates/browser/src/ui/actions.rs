use super::{Change, Language, Section, State};
use crate::{shortcuts::Shortcut, tabs::internal};
use anyhow::Result;
use bun_automation::{Action, Navigation, Output, TabId};
use bun_core::{
    settings::{Settings, SidebarSide},
    url::{site_key_of, DONATE_URL, NEWTAB_URL},
};
use dioxus::prelude::*;
use tokio::sync::oneshot;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Panel {
    None,
    Welcome,
    Menu,
    Bookmarks,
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

impl State {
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
        self.desktop.pages.policy.update(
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
        let tab = self.tabs.active();
        if internal(&tab.url) {
            return;
        }
        self.bookmarks
            .toggle(&tab.url, &tab.title, bun_transfer::unix_now());
        if let (Some(icon), Some(mark)) = (
            self.tabs.active_icon(),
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
        if let Panel::Popup(index) = self.panel {
            self.close_popup(index);
        }
        if self.panel == Panel::Welcome && panel != Panel::Welcome {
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
        } else {
            self.history.clear();
        }
        if panel.hides_page() && !self.panel.hides_page() {
            self.snapshot();
        }
        if !panel.hides_page() {
            self.preview = None;
            self.frame_id += 1;
        }
        self.panel = panel;
        self.resize();
        if panel != Panel::None {
            let _ = self.window.webview.focus();
        } else if let Ok(page) = self.tabs.active_page() {
            let _ = page.focus();
        }
    }

    // Native child windows sit above the Dioxus document. Show a temporary,
    // in-memory frame underneath a popup; discard it as soon as the popup closes.
    fn snapshot(&mut self) {
        let Ok(page) = self.tabs.active_page() else {
            return;
        };
        let (reply, rx) = oneshot::channel();
        page.screenshot(reply);
        self.frame_id += 1;
        let frame_id = self.frame_id;
        let events = self.events.clone();
        spawn(async move {
            if let Ok(Ok(Output::Png(bytes))) = rx.await {
                let _ = events.send(crate::engine::Event::Preview(frame_id, bytes));
            }
        });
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

    pub fn begin_resize(&mut self, grip: Grip) {
        self.grip = Some(grip);
        self.snapshot();
        self.resize();
    }

    pub fn drag(&mut self, x: f64) {
        let scale = self.window.scale_factor();
        match self.grip {
            Some(Grip::Sidebar) => {
                let width = if self.sidebar() == SidebarSide::Right {
                    self.window.inner_size().width as f64 / scale - x
                } else {
                    x
                };
                self.settings.ui.sidebar_width = (width.round() as u16).clamp(180, 480);
            }
            Some(Grip::Split) => {
                let area = if self.fullscreen {
                    bun_shell::Rect::new(0, 0, self.window.inner_size().width as i32, 0)
                } else {
                    super::area(&self.window, &self.settings.ui, self.lang)
                };
                let percent =
                    ((x * scale - area.x as f64) * 100. / area.w.max(1) as f64).clamp(0., 100.);
                self.tabs.ratio = if percent < 6. {
                    0
                } else if percent > 94. {
                    100
                } else {
                    percent.round() as u8
                };
            }
            None => {}
        }
    }

    pub fn end_resize(&mut self) {
        match self.grip.take() {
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
        self.preview = None;
        self.frame_id += 1;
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
        if self.panel == Panel::Welcome && key != Escape {
            return;
        }
        let id = self.tabs.active().id;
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
            Find => {
                self.show(Panel::Find);
                self.find.focus();
            }
            FindNext(forward) => {
                self.show(Panel::Find);
                self.search(forward, true);
            }
            Picker => self.pick_element(),
            Fullscreen => {
                self.fullscreen = !self.fullscreen;
                self.window.set_fullscreen(self.fullscreen);
                self.resize();
            }
            Escape => {
                if self.grip.is_some() {
                    self.end_resize();
                } else if self.panel != Panel::None {
                    self.show(Panel::None);
                } else if self.fullscreen {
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
