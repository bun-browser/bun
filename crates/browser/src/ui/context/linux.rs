use super::*;
use gtk::{gio::SimpleAction, prelude::*};
use webkit2gtk::{
    ContextMenuAction as Action, ContextMenuExt, ContextMenuItem, ContextMenuItemExt,
    HitTestResultExt, WebViewExt,
};
use wry::WebViewExtUnix;

impl Menus {
    pub(super) fn install(&self, web: &wry::WebView, view: Option<ViewId>) {
        let menus = self.clone();
        web.webview().connect_context_menu(move |_, menu, _, hit| {
            let Some((lang, items)) = menus.items(view, hit.link_uri().as_deref()) else {
                return false;
            };
            let original = menu.items();
            let more = webkit2gtk::ContextMenu::new();
            menu.remove_all();
            for item in original {
                if item.is_separator() {
                    continue;
                }
                let action = item.stock_action();
                let key = match action {
                    Action::OpenLinkInNewWindow => continue,
                    Action::GoBack if view.is_some() => "Back",
                    Action::GoForward if view.is_some() => "Forward",
                    Action::Reload if view.is_some() => "Reload",
                    Action::Delete => "Delete",
                    Action::Cut => "Cut",
                    Action::Copy => "Copy",
                    Action::Paste => "Paste",
                    Action::SelectAll => "Select all",
                    Action::CopyLinkToClipboard => "Copy link address",
                    _ if view.is_some() => {
                        more.append(&item);
                        continue;
                    }
                    _ => continue,
                };
                let translated = ContextMenuItem::from_stock_action_with_label(action, lang.t(key));
                if let (Some(source), Some(target)) = (item.gaction(), translated.gaction()) {
                    if let Ok(target) = target.downcast::<SimpleAction>() {
                        target.set_enabled(source.is_enabled());
                    }
                }
                menu.append(&translated);
            }
            if let Some(view) = view {
                if menu.first().is_some() {
                    menu.append(&ContextMenuItem::new_separator());
                }
                if more.first().is_some() {
                    menu.append(&ContextMenuItem::with_submenu(
                        lang.t("More actions"),
                        &more,
                    ));
                }
                for (i, item) in items.into_iter().enumerate() {
                    let menus = menus.clone();
                    let action = SimpleAction::new(&format!("bun-{i}"), None);
                    action.connect_activate(move |_, _| menus.select(view, &item.action));
                    menu.append(&ContextMenuItem::from_gaction(
                        &action,
                        lang.t(item.key),
                        None,
                    ));
                }
            }
            false
        });
    }
}
