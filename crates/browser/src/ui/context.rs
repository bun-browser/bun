//! Use the engine's hit test and editing commands. A page never receives a
//! clipboard bridge or a way to invoke browser commands from JavaScript.
#[cfg(any(windows, target_os = "linux"))]
use super::Language;
use super::{DesktopContext, Signal, State};
use crate::engine::{PageSetup, ViewId};
use bun_automation::web_url;
#[cfg(any(windows, target_os = "linux"))]
use dioxus::prelude::*;
use std::{cell::Cell, rc::Rc};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod windows;

#[derive(Clone, Default)]
pub(super) struct Menus(Rc<Cell<Option<Signal<State>>>>);

pub(super) fn setup(window: &DesktopContext) -> (Menus, PageSetup) {
    let menus = Menus::default();
    menus.install(&window.webview, None);
    let pages = menus.clone();
    (
        menus,
        Box::new(move |web, view| pages.install(web, Some(view))),
    )
}

impl Menus {
    pub fn bind(&self, state: Signal<State>) {
        self.0.set(Some(state));
    }

    #[cfg(target_os = "macos")]
    fn install(&self, _: &wry::WebView, _: Option<ViewId>) {}

    #[cfg(any(windows, target_os = "linux"))]
    fn items(&self, view: Option<ViewId>, link: Option<&str>) -> Option<(Language, Vec<Item>)> {
        let state = self.0.get()?;
        let ui = state.try_peek().ok()?;
        let mut items = Vec::new();
        if let Some(view) = view {
            let page = ui.tabs.all().find(|t| t.id == view.tab)?;
            if !ui.tabs.visible(view) || ui.tabs.is_disposable(view.tab) {
                return None;
            }
            if let Ok(url) = web_url(link.unwrap_or(&page.url)) {
                let key = if link.is_some() {
                    items.push(Item {
                        key: "Open in new tab",
                        action: Command::OpenTab(url.clone()),
                    });
                    "Open link in new window"
                } else {
                    "Open in new window"
                };
                items.push(Item {
                    key,
                    action: Command::Open(url),
                });
            }
            let saved = ui.bookmarks.contains(&page.url);
            items.push(Item {
                key: if saved {
                    "Remove bookmark"
                } else {
                    "Add page to favorites"
                },
                action: Command::Bookmark(page.url.clone(), saved),
            });
        }
        Some((ui.lang, items))
    }

    #[cfg(any(windows, target_os = "linux"))]
    fn select(&self, view: ViewId, action: &Command) {
        let Some(mut state) = self.0.get() else {
            return;
        };
        let Ok(mut ui) = state.try_write() else {
            return;
        };
        if !ui.tabs.visible(view) || ui.tabs.is_disposable(view.tab) {
            return;
        }
        match action {
            Command::OpenTab(url) => {
                let result = ui
                    .tabs
                    .open_background(view, url)
                    .and_then(|_| ui.save_window());
                ui.record(result);
            }
            Command::Open(url) => ui.open_address_window(url),
            Command::Bookmark(url, saved) => {
                // Navigation or a change in a different window can race the menu.
                if ui.tabs.all().any(|t| t.id == view.tab && t.url == *url)
                    && ui.bookmarks.contains(url) == *saved
                {
                    ui.bookmark_tab(view.tab);
                }
            }
        }
    }
}

#[cfg(any(windows, target_os = "linux"))]
struct Item {
    key: &'static str,
    action: Command,
}

#[cfg(any(windows, target_os = "linux"))]
enum Command {
    OpenTab(String),
    Open(String),
    Bookmark(String, bool),
}

#[cfg(all(test, target_arch = "x86_64", any(windows, target_os = "linux")))]
pub(super) fn check_link_menu(mut state: Signal<State>, source: ViewId, link: &str) {
    let menu = Menus::default();
    menu.bind(state);
    let active = state.read().tabs.active_view();
    let (_, items) = menu.items(Some(source), Some(link)).unwrap();
    assert_eq!(items[0].key, "Open in new tab");
    assert_eq!(items[1].key, "Open link in new window");
    menu.select(source, &items[0].action);
    let added = {
        let ui = state.read();
        assert_eq!(ui.tabs.active_view(), active);
        assert_eq!(ui.tabs.split, Some(source.tab));
        assert_eq!(ui.tabs.visible_pages().count(), 2);
        let tab = ui
            .tabs
            .all()
            .skip_while(|t| t.id != source.tab)
            .nth(1)
            .unwrap();
        assert_eq!(tab.url, link);
        assert!(tab.suspended && !tab.active);
        assert!(ui
            .desktop
            .db
            .session()
            .unwrap()
            .unwrap()
            .windows
            .iter()
            .flat_map(|w| &w.tabs)
            .any(|t| t.url == link));
        tab.id
    };
    state.write().perform(bun_automation::Action::Close(added));
}

impl State {
    pub(super) fn open_address_window(&mut self, url: &str) {
        if let Ok(url) = web_url(url) {
            self.desktop
                .open_window(&self.window, Default::default(), Some(url));
        }
    }
}
