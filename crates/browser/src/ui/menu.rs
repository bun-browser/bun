//! Focus for the main menu and the bookmark context menu.
use dioxus::prelude::*;
use std::rc::Rc;

pub(super) fn focus(node: Rc<MountedData>) {
    spawn(async move {
        let _ = node.set_focus(true).await;
    });
}

#[derive(Clone, Copy)]
pub(super) struct MenuFocus(Signal<Vec<Option<Rc<MountedData>>>>);

pub(super) fn use_menu_focus() -> MenuFocus {
    MenuFocus(use_signal(Vec::new))
}

impl MenuFocus {
    pub fn mount(mut self, index: usize, event: MountedEvent) {
        let mut items = self.0.write();
        if items.len() <= index {
            items.resize(index + 1, None);
        }
        items[index] = Some(event.data());
        if index == 0 {
            focus(event.data());
        }
    }

    pub fn key(self, index: usize, event: KeyboardEvent) {
        let items = self.0.read();
        if items.is_empty() {
            return;
        }
        let next = match event.key() {
            Key::ArrowUp => (index + items.len() - 1) % items.len(),
            Key::ArrowDown => (index + 1) % items.len(),
            Key::Home => 0,
            Key::End => items.len() - 1,
            _ => return,
        };
        event.prevent_default();
        event.stop_propagation();
        if let Some(node) = &items[next] {
            focus(node.clone());
        }
    }
}
