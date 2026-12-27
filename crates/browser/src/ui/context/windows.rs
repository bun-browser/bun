use super::*;
use ::windows::{
    core::{Interface, Result, BOOL, HSTRING, PWSTR},
    Win32::{
        Foundation::{HWND, POINT},
        UI::WindowsAndMessaging::*,
    },
};
use webview2_com::{
    take_pwstr, ContextMenuRequestedEventHandler, Microsoft::Web::WebView2::Win32::*,
};
use wry::WebViewExtWindows;

struct Menu(HMENU);

impl Drop for Menu {
    fn drop(&mut self) {
        // SAFETY: this menu owns its handle and all appended submenus.
        unsafe {
            let _ = DestroyMenu(self.0);
        }
    }
}

struct Request {
    args: ICoreWebView2ContextMenuRequestedEventArgs,
    wait: ICoreWebView2Deferral,
}

impl Drop for Request {
    fn drop(&mut self) {
        // SAFETY: the request never leaves the WebView's STA.
        unsafe {
            let _ = self.wait.Complete();
        }
    }
}

impl Menus {
    pub(super) fn install(&self, web: &wry::WebView, view: Option<ViewId>) {
        let Ok(core) = web.webview().cast::<ICoreWebView2_11>() else {
            return;
        };
        let menus = self.clone();
        // TrackPopupMenu pumps Windows messages. Leave the WebView2 callback
        // before entering that nested loop, including for the address bar.
        let (send, mut queue) = tokio::sync::mpsc::unbounded_channel::<Request>();
        spawn(async move {
            while let Some(request) = queue.recv().await {
                let _ = menus.show(view, &request.args);
            }
        });
        // SAFETY: WebView2 calls this handler on the GUI thread.
        unsafe {
            let _ = core.add_ContextMenuRequested(
                &ContextMenuRequestedEventHandler::create(Box::new(move |_, args| {
                    if let Some(args) = args {
                        let wait = args.GetDeferral()?;
                        let _ = send.send(Request { args, wait });
                    }
                    Ok(())
                })),
                &mut 0,
            );
        }
    }

    fn show(
        &self,
        view: Option<ViewId>,
        args: &ICoreWebView2ContextMenuRequestedEventArgs,
    ) -> Result<()> {
        use dioxus_desktop::tao::platform::windows::WindowExtWindows;
        // SAFETY: the request and all menu operations stay on the creating
        // thread. Retain no borrow of State while Windows dispatches messages.
        unsafe {
            let target = args.ContextMenuTarget()?;
            let mut has_link = BOOL::default();
            target.HasLinkUri(&mut has_link)?;
            let link = if has_link.as_bool() {
                let mut raw = PWSTR::null();
                target.LinkUri(&mut raw)?;
                Some(take_pwstr(raw))
            } else {
                None
            };
            let Some((lang, extra)) = self.items(view, link.as_deref()) else {
                return args.SetHandled(true);
            };
            let Some(state) = self.0.get() else {
                return Ok(());
            };
            let hwnd = HWND(state.peek().window.hwnd() as _);
            let menu = Menu(CreatePopupMenu()?);
            let more = Menu(CreatePopupMenu()?);
            let mut native = Vec::new();
            menu.populate(
                &args.MenuItems()?,
                lang,
                view.is_none(),
                Some(&more),
                &mut native,
            )?;
            if !extra.is_empty() && GetMenuItemCount(Some(menu.0)) > 0 {
                AppendMenuW(menu.0, MF_SEPARATOR, 0, None)?;
            }
            for (i, item) in extra.iter().enumerate() {
                AppendMenuW(
                    menu.0,
                    MF_STRING,
                    native.len() + i + 1,
                    &HSTRING::from(lang.t(item.key)),
                )?;
            }
            if GetMenuItemCount(Some(more.0)) > 0 {
                menu.submenu(more, MF_STRING, lang.t("More actions"))?;
            }
            let mut point = POINT::default();
            GetCursorPos(&mut point)?;
            args.SetHandled(true)?;
            let choice = TrackPopupMenu(
                menu.0,
                TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
                point.x,
                point.y,
                None,
                hwnd,
                None,
            )
            .0;
            if choice > 0 {
                let index = choice as usize - 1;
                if let Some(&command) = native.get(index) {
                    args.SetSelectedCommandId(command)?;
                } else if let (Some(view), Some(item)) = (view, extra.get(index - native.len())) {
                    self.select(view, &item.action);
                }
            }
        }
        Ok(())
    }
}

impl Menu {
    fn submenu(&self, child: Menu, flags: MENU_ITEM_FLAGS, text: &str) -> Result<()> {
        let HMENU(handle) = child.0;
        // SAFETY: the parent takes ownership on success.
        unsafe {
            AppendMenuW(
                self.0,
                flags | MF_POPUP,
                handle as usize,
                &HSTRING::from(text),
            )?;
        }
        std::mem::forget(child);
        Ok(())
    }

    fn populate(
        &self,
        items: &ICoreWebView2ContextMenuItemCollection,
        lang: Language,
        shell: bool,
        more: Option<&Menu>,
        commands: &mut Vec<i32>,
    ) -> Result<()> {
        // SAFETY: use only the engine's own command IDs and enabled states;
        // WebView2 executes the edit on its original selection and frame.
        unsafe {
            let mut count = 0;
            items.Count(&mut count)?;
            for index in 0..count {
                let item = items.GetValueAtIndex(index)?;
                let mut kind = COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_COMMAND;
                item.Kind(&mut kind)?;
                if kind == COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_SEPARATOR {
                    if more.is_none() && GetMenuItemCount(Some(self.0)) > 0 {
                        AppendMenuW(self.0, MF_SEPARATOR, 0, None)?;
                    }
                    continue;
                }
                let mut raw = PWSTR::null();
                item.Name(&mut raw)?;
                let name = take_pwstr(raw);
                let mut destination = self;
                let text = match name.as_str() {
                    "openLinkInNewWindow" | "openLinkInNewTab" => continue,
                    "back" if !shell => lang.t("Back").to_owned(),
                    "forward" if !shell => lang.t("Forward").to_owned(),
                    "reload" if !shell => lang.t("Reload").to_owned(),
                    "print" if !shell => lang.t("Print").to_owned(),
                    "delete" => lang.t("Delete").to_owned(),
                    "cut" => lang.t("Cut").to_owned(),
                    "copy" => lang.t("Copy").to_owned(),
                    "paste" => lang.t("Paste").to_owned(),
                    "selectAll" => lang.t("Select all").to_owned(),
                    "copyLinkLocation" | "copyLinkAddress" => {
                        lang.t("Copy link address").to_owned()
                    }
                    _ if shell
                        && !matches!(
                            name.as_str(),
                            "undo" | "redo" | "delete" | "pasteAndMatchStyle"
                        ) =>
                    {
                        continue
                    }
                    _ => {
                        // WebView2 supplies additional platform commands in
                        // the OS language, which can differ from Bun's.
                        destination = more.unwrap_or(self);
                        item.Label(&mut raw)?;
                        take_pwstr(raw)
                    }
                };
                let mut enabled = BOOL::default();
                item.IsEnabled(&mut enabled)?;
                let mut flags = if enabled.as_bool() {
                    MF_STRING
                } else {
                    MF_GRAYED
                };
                if kind == COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_SUBMENU {
                    let child = Menu(CreatePopupMenu()?);
                    child.populate(&item.Children()?, lang, shell, None, commands)?;
                    destination.submenu(child, flags, &text)?;
                } else {
                    let mut checked = BOOL::default();
                    item.IsChecked(&mut checked)?;
                    if checked.as_bool() {
                        flags |= MF_CHECKED;
                    }
                    let mut id = 0;
                    item.CommandId(&mut id)?;
                    commands.push(id);
                    item.ShortcutKeyDescription(&mut raw)?;
                    let shortcut = take_pwstr(raw);
                    let label = if shortcut.is_empty() {
                        text
                    } else {
                        format!("{text}\t{shortcut}")
                    };
                    AppendMenuW(destination.0, flags, commands.len(), &HSTRING::from(label))?;
                }
            }
        }
        Ok(())
    }
}
