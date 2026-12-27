use super::{icons::Icon, menu, Change, Panel, State};
use crate::{download::Control, tabs::internal};
use bun_automation::Action;
use dioxus::prelude::*;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    rc::Rc,
};

fn suggested_name(hint: &Path) -> String {
    let name = hint
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    let name = name.trim().trim_matches('.').trim();
    if name.is_empty() {
        return "download.bin".into();
    }
    name.replace(
        |c: char| {
            c.is_control() || matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
        },
        "_",
    )
}

impl State {
    fn move_bookmark(&mut self, id: u64, target: u64) {
        if self.bookmarks.move_to(id, target) {
            self.bookmarks_changed();
        }
    }

    fn rename_bookmark(&mut self, id: u64, name: &str) {
        if self.bookmarks.rename(id, name.trim()) {
            self.bookmarks_changed();
        }
    }

    fn delete_history(&mut self, index: Option<usize>) {
        let db = &self.desktop.db;
        let result = if let Some(item) = index.and_then(|i| self.history.get(i)) {
            db.delete_visit(item)
        } else if index.is_none() && confirm(self.lang.t("Clear all"), self.lang.t("History")) {
            db.clear_history()
        } else {
            return;
        };
        self.record(result);
        let result = self.refresh(Change::History);
        self.record(result);
        self.notify(Change::History);
    }

    pub fn request_download(
        &mut self,
        url: String,
        hint: PathBuf,
        transfer: Option<Box<dyn crate::download::PageDownload>>,
        source: Option<crate::engine::ViewId>,
    ) {
        if self.desktop.automated {
            self.error = self
                .lang
                .t("Automatic file downloads are disabled in MCP sessions")
                .into();
            return;
        }
        if self.desktop.transferring.try_lock().is_err() {
            self.error = self
                .lang
                .t("Finish the profile transfer before starting a download")
                .into();
            return;
        }
        let suggested = suggested_name(&hint);
        #[cfg(test)]
        let dir = Some(self.desktop.db.root.clone());
        #[cfg(not(test))]
        let dir = dirs::download_dir();
        let candidate = dir.as_ref().and_then(|dir| {
            let (stem, ext) = suggested
                .rfind('.')
                .map_or((suggested.as_str(), ""), |at| suggested.split_at(at));
            let jobs = self.desktop.downloads.subscribe();
            let jobs = jobs.borrow();
            (0..2000)
                .map(|i| {
                    if i == 0 {
                        dir.join(&suggested)
                    } else {
                        dir.join(format!("{stem} ({i}){ext}"))
                    }
                })
                .find(|p| {
                    !p.exists()
                        && !jobs.items.iter().any(|d| {
                            matches!(d.state.as_str(), "progress" | "paused")
                                && Path::new(&d.path) == p
                        })
                })
        });
        #[cfg(test)]
        let target = candidate;
        #[cfg(not(test))]
        let target = if self.desktop.db.is_isolated() || self.settings.downloads_ask {
            let name = candidate
                .as_deref()
                .and_then(Path::file_name)
                .and_then(|s| s.to_str())
                .unwrap_or(&suggested);
            rfd::FileDialog::new().set_file_name(name).save_file()
        } else {
            candidate.or_else(|| {
                self.error = self
                    .lang
                    .t("No available filename in the downloads folder")
                    .into();
                None
            })
        };
        if let Some(path) = target {
            let result = self.desktop.downloads.start(
                &self.desktop.db,
                url,
                path,
                self.desktop.route.port(),
                transfer,
                source.and_then(|view| self.tabs.download_guard(view)),
            );
            self.record(result);
            self.show(Panel::Downloads);
        }
    }

    fn forget_download(&mut self, id: Option<u64>) {
        let result = self.desktop.downloads.remove(&self.desktop.db, id);
        self.record(result);
    }

    fn open_download(&mut self, id: u64, folder: bool) {
        let jobs = self.desktop.downloads.subscribe();
        let Some(file) = jobs
            .borrow()
            .items
            .iter()
            .find(|item| item.id == id)
            .map(|item| item.path.clone())
        else {
            return;
        };
        let path = Path::new(&file);
        if !path.is_absolute() || !path.is_file() {
            self.error = self.lang.t("File unavailable").into();
            return;
        }
        let result = if folder {
            open::that(path.parent().unwrap_or(path))
        } else if confirm(self.lang.t("Open"), &file) {
            open::that(path)
        } else {
            return;
        };
        self.record(result.map_err(Into::into));
    }
}

pub(super) fn confirm(title: &str, body: &str) -> bool {
    rfd::MessageDialog::new()
        .set_title(title)
        .set_description(body)
        .set_buttons(rfd::MessageButtons::OkCancel)
        .show()
        == rfd::MessageDialogResult::Ok
}

#[component]
pub(super) fn Bookmarks() -> Element {
    let mut state = use_context::<Signal<State>>();
    let mut panel = use_signal(|| None::<Rc<MountedData>>);
    let mut tiles = use_signal(HashMap::<u64, Rc<MountedData>>::new);
    let focus_tile = use_callback(move |id| {
        if let Some(node) = tiles.peek().get(&id) {
            menu::focus(node.clone());
        }
    });
    let menu = menu::use_menu_focus();
    let mut context = use_signal(|| None::<(u64, i32, i32)>);
    let mut rename = use_signal(|| None::<u64>);
    let mut name = use_signal(String::new);
    let mut source = use_signal(|| None::<u64>);
    let mut target = use_signal(|| None::<u64>);
    let mut over = move |e: DragEvent, id| {
        if let Some(from) = source() {
            e.prevent_default();
            e.stop_propagation();
            let next = (from != id).then_some(id);
            if target() != next {
                target.set(next);
            }
        }
    };
    let mut drop_on = move |e: DragEvent, id| {
        e.prevent_default();
        e.stop_propagation();
        target.set(None);
        if let Some(from) = source.take() {
            state.write().move_bookmark(from, id);
        }
    };
    let ui = state.read();
    let l = ui.lang;
    let mut move_by_key = move |e: KeyboardEvent, id, index: usize| {
        if !e.modifiers().ctrl() {
            return;
        }
        let forward = if l.rtl() { -1 } else { 1 };
        let step = match e.key() {
            Key::ArrowLeft => -forward,
            Key::ArrowRight => forward,
            Key::ArrowUp => -3,
            Key::ArrowDown => 3,
            _ => return,
        };
        e.prevent_default();
        e.stop_propagation();
        let Some(next) = index.checked_add_signed(step) else {
            return;
        };
        let to = state
            .peek()
            .bookmarks
            .display_order()
            .nth(next)
            .map(|m| m.id);
        if let Some(to) = to {
            state.write().move_bookmark(id, to);
            // Moving a focused DOM node detaches it. Restore focus after the move.
            dioxus::dioxus_core::queue_effect(move || focus_tile.call(id));
        }
    };
    let list = ui.bookmarks.display_order();
    let last = ui.bookmarks.display_order().next_back().map(|m| m.id);
    let active = &ui.tabs.active().url;
    let disposable = ui.tabs.is_disposable(ui.tabs.active().id);
    let saved = !disposable && ui.bookmarks.contains(active);
    let action = if saved { "close" } else { "plus" };
    rsx! {
        div {class:"bm-panel",role:"dialog",tabindex:"-1",aria_label:l.t("Bookmarks"),onclick:move |_|context.set(None),
            onmounted:move |e|{
                panel.set(Some(e.data()));
                if state.peek().panel!=Panel::BookmarksHover {menu::focus(e.data());}
            },
            div {class:"bm-head",
                span {class:"bm-title","{l.t(\"Bookmarks\")}"}span {class:"bm-count","{list.len()}"}
                button {class:"bm-add",disabled:disposable||internal(active),title:l.t("Add or remove the current page"),aria_label:l.t("Add or remove the current page"),
                    onclick:move |_|state.write().bookmark(),Icon {name:action}}
            }
            if let Some(last)=last {
                div {class:"bm-grid",class:if source().is_some() {"moving"},role:"list",
                    // Dropping in the unused part of the last row moves to the end.
                    ondragover:move |e|over(e,last),
                    ondrop:move |e|drop_on(e,last),
                    ondragleave:move |_|if target().is_some(){target.set(None);},
                    for (index,mark) in list.enumerate() {
                        {
                            let id=mark.id;
                            let hue=mark.url.encode_utf16().fold(0u32,|h,b|h.wrapping_mul(31).wrapping_add(b.into()))%360;
                            let letter=mark.title.trim().chars().next()
                                .or_else(||url::Url::parse(&mark.url).ok()?.host_str()?.chars().next())
                                .unwrap_or('·').to_uppercase().to_string();
                            let url=mark.url.clone();
                            let icon=mark.icon.as_deref().filter(|s|s.starts_with("data:image/png;base64,")&&s.len()<131072);
                            let symbol=rsx! {span {class:"bm-icon",class:if icon.is_some() {"has-icon"},style:"--tile-hue:{hue}",
                                if let Some(src)=icon {img {src:"{src}",alt:"",draggable:"false"}}else{span {class:"bm-letter","{letter}"}}
                            }};
                            rsx!{
                                div {class:"bm-cell",key:"{id}",role:"listitem",
                                    if rename()==Some(id){
                                        div {class:"bm-tile renaming",
                                            {symbol}
                                            input {class:"bm-rename",aria_label:l.t("Bookmark name"),value:"{name}",
                                                onmounted:move |e|menu::focus(e.data()),
                                                onfocus:move |_|{let _=state.read().window.webview.evaluate_script("document.querySelector('.bm-rename')?.select()");},
                                                oninput:move |e|name.set(e.value()),
                                                onblur:move |_|if rename.take()==Some(id){state.write().rename_bookmark(id,&name());},
                                                onkeydown:move |e|{
                                                    e.stop_propagation();
                                                    match e.key(){
                                                        Key::Enter=>{e.prevent_default();state.write().rename_bookmark(id,&name());rename.set(None);},
                                                        Key::Escape=>{e.prevent_default();rename.set(None);},_=>{}
                                                    }
                                                }
                                            }
                                        }
                                    }else {
                                        button {class:"bm-tile",title:"{mark.title} · {mark.url}",draggable:"true",
                                            class:if source()==Some(id) {"dragging"},
                                            class:if target()==Some(id) {"drop-target"},
                                            ondragstart:move |_|{context.set(None);source.set(Some(id));},
                                            ondragover:move |e|over(e,id),
                                            ondrop:move |e|drop_on(e,id),
                                            ondragend:move |_|{source.set(None);target.set(None);},
                                            "aria-keyshortcuts":"Control+ArrowLeft Control+ArrowRight Control+ArrowUp Control+ArrowDown",
                                            onkeydown:move |e|move_by_key(e,id,index),
                                            onmounted:move |e|{tiles.write().insert(id,e.data());},
                                            onclick:move |_|state.read().act(Action::NewTab(Some(url.clone()))),
                                            oncontextmenu:move |e|{
                                                e.prevent_default();
                                                e.stop_propagation();
                                                let p=e.client_coordinates();
                                                let tile=tiles.read().get(&id).cloned();
                                                let host=panel();
                                                async move {
                                                    let Some(host)=host else{return};
                                                    let Ok(bounds)=host.get_client_rect().await else{return};
                                                    let (x,y)=if p.x==0. && p.y==0. {
                                                        let Some(tile)=tile else{return};
                                                        let Ok(r)=tile.get_client_rect().await else{return};
                                                        (r.center().x,r.max_y()-6.)
                                                    }else{(p.x,p.y)};
                                                    let x=(x-bounds.min_x()).min(bounds.width()-132.).max(4.);
                                                    let y=(y-bounds.min_y()).min(bounds.height()-78.).max(4.);
                                                    context.set(Some((id,x as i32,y as i32)));
                                                }
                                            },
                                            {symbol}span {class:"bm-name","{mark.title}"}
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }else{
                div {class:"bm-empty",p {"{l.t(\"No bookmarks yet\")}"}span {"{l.t(\"Press ★ in the toolbar or + above to save the current page.\")}"}}
            }
            if let Some((id,x,y))=context(){
                div {class:"bm-context",key:"{id}",role:"menu",left:"{x}px",top:"{y}px",
                    onkeydown:move |e|if matches!(e.key(),Key::Escape|Key::Tab){
                        e.prevent_default();
                        e.stop_propagation();
                        context.set(None);
                        focus_tile.call(id);
                    },
                    button {class:"bm-context-item",role:"menuitem",onmounted:move |e|menu.mount(0,e),onkeydown:move |e|menu.key(0,e),onclick:move |_|{
                        if let Some(mark)=state.read().bookmarks.items.iter().find(|m|m.id==id){name.set(mark.title.clone());rename.set(Some(id));}
                    },"{l.t(\"Rename\")}"}
                    button {class:"bm-context-item danger",role:"menuitem",onmounted:move |e|menu.mount(1,e),onkeydown:move |e|menu.key(1,e),onclick:move |_|{
                        let mut ui=state.write();if ui.bookmarks.remove(id){ui.bookmarks_changed();}
                        tiles.write().remove(&id);
                        if let Some(node)=panel(){menu::focus(node);}
                    },"{l.t(\"Delete\")}"}
                }
            }
        }
    }
}

#[component]
pub(super) fn Library() -> Element {
    let mut state = use_context::<Signal<State>>();
    let ui = state.read();
    let title = ui.lang.t(match ui.panel {
        Panel::History => "History",
        Panel::Downloads => "Downloads",
        _ => "Extensions",
    });
    rsx! {
        div {class:"settings-overlay",onclick:move |_|state.write().show(Panel::None),
            div {class:"settings-window library-window",class:if ui.panel==Panel::Extensions {"extensions-window"},
                role:"dialog",aria_modal:"true",aria_label:title,onclick:move |e|e.stop_propagation(),
                div {class:"library-head",h2 {class:"library-title","{title}"}
                    button {class:"panel-close",aria_label:ui.lang.t("Close"),onclick:move |_|state.write().show(Panel::None),Icon {name:"close",size:14}}
                }
                div {class:"library-scroll",
                    match ui.panel{
                        Panel::History=>rsx!{History {}},
                        Panel::Downloads=>rsx!{Downloads {}},
                        _=>rsx!{super::extensions::Extensions {}},
                    }
                }
            }
        }
    }
}

#[component]
fn History() -> Element {
    const BATCH: usize = 100;
    let mut state = use_context::<Signal<State>>();
    let mut search = use_signal(String::new);
    let mut limit = use_signal(|| BATCH);
    let ui = state.read();
    let l = ui.lang;
    let query = search().to_lowercase();
    let offset = time::UtcOffset::current_local_offset().unwrap_or(time::UtcOffset::UTC);
    let today = time::OffsetDateTime::now_utc().to_offset(offset).date();
    let mut last = None;
    let mut matches = ui.history.iter().enumerate().filter(|(_, h)| {
        query.is_empty()
            || h.url.to_lowercase().contains(&query)
            || h.title.to_lowercase().contains(&query)
    });
    let shown = limit();
    let rows=matches.by_ref().take(shown)
        .map(|(index,h)|{
            let date=time::OffsetDateTime::from_unix_timestamp(h.visited_at).ok()
                .and_then(|d| d.checked_to_offset(offset)).unwrap_or(time::OffsetDateTime::UNIX_EPOCH);
            let group=last.replace(date.date())!=Some(date.date());
            let url=h.url.clone();
            let stamp=format!("{:02}:{:02}",date.hour(),date.minute());
            rsx!{
                if group {div {class:"lib-group",
                    if date.date()==today {{l.t("Today")}}
                    else if Some(date.date())==today.previous_day() {{l.t("Yesterday")}}
                    else {"{date.date()}"}
                }}
                div {class:"lib-row compact",
                    span {class:"lib-time",dir:"ltr","{stamp}"}
                    button {class:"lib-main",title:"{h.url}",onclick:move |_|state.write().act(Action::Open(url.clone())),
                        span {class:"lib-title","{h.title}"}span {class:"lib-url",dir:"ltr","{h.url}"}
                    }
                    button {class:"lib-btn danger",title:l.t("Remove from history"),aria_label:l.t("Remove from history"),onclick:move |_|state.write().delete_history(Some(index)),Icon {name:"close",size:13}}
                }
            }
        }).collect::<Vec<_>>();
    let more = matches.next().is_some();
    rsx! {
        div {class:"library-bar",
            input {class:"library-search",autofocus:true,spellcheck:"false",autocomplete:"off",placeholder:l.t("Search history"),aria_label:l.t("Search history"),value:"{search}",oninput:move |e|{
                limit.set(BATCH);
                search.set(e.value());
            }}
            span {class:"library-count",{l.n("Visits: {n}",ui.history.len())}}
            button {class:"btn",disabled:ui.history.is_empty(),onclick:move |_|state.write().delete_history(None),"{l.t(\"Clear all\")}"}
        }
        if rows.is_empty() {div {class:"library-empty",if ui.history.is_empty() {"{l.t(\"History is empty.\")}"}else {"{l.t(\"Nothing matches your search.\")}"}}}
        {rows.into_iter()}
        if more {
            button {class:"btn history-more",key:"{shown}",
                onvisible:move |e|if e.is_intersecting().unwrap_or(false) && *limit.peek()==shown {limit.set(shown+BATCH);},
                onclick:move |_|limit.set(shown+BATCH),
                "{l.t(\"History\")} ↓"
            }
        }
    }
}

fn format_bytes(bytes: i64) -> String {
    match bytes {
        ..=0 => "0 B".into(),
        1..1024 => format!("{bytes} B"),
        1024..1_048_576 => format!("{:.1} KB", bytes as f64 / 1024.),
        1_048_576..1_073_741_824 => format!("{:.1} MB", bytes as f64 / 1_048_576.),
        _ => format!("{:.2} GB", bytes as f64 / 1_073_741_824.),
    }
}

#[component]
fn Downloads() -> Element {
    let mut state = use_context::<Signal<State>>();
    // Only the open panel observes progress. The manager owns the list and
    // watch coalesces updates while the UI is rendering.
    let jobs = use_hook(move || state.peek().desktop.downloads.subscribe());
    let changes = jobs.clone();
    let refresh = dioxus::dioxus_core::schedule_update();
    use_future(move || {
        let mut changes = changes.clone();
        let refresh = refresh.clone();
        async move {
            while changes.changed().await.is_ok() {
                refresh();
            }
        }
    });
    let ui = state.read();
    let l = ui.lang;
    let downloads = jobs.borrow();
    rsx! {
        div {class:"library-bar",
            label {class:"library-grow",input {r#type:"checkbox",checked:ui.settings.downloads_ask,
                onchange:move |e|state.write().save_preferences(|p|p.downloads_ask=e.checked())}
                " {l.t(\"Always ask where to save files\")}"
            }
            button {class:"btn",onclick:move |_|state.write().forget_download(None),"{l.t(\"Clear finished\")}"}
        }
        if downloads.items.is_empty(){div {class:"library-empty","{l.t(\"No downloads yet.\")}"}}
        for item in &downloads.items {
            {
                let id=item.id;
                let done=item.state=="completed";
                let running=item.state=="progress";
                let paused=item.state=="paused";
                let (label,style)=match item.state.as_str(){
                    "completed"=>("Completed","ok"),"paused"=>("Paused",""),"progress"=>("Downloading",""),"cancelled"=>("Cancelled","bad"),_=>("Interrupted","bad")
                };
                let pct=if done{100}else{item.received_bytes.saturating_mul(100).checked_div(item.total_bytes).unwrap_or(0).clamp(0,100)};
                let url=item.url.clone();
                let name=item.filename.clone();
                rsx!{
                    div {class:"download-row",key:"{id}",
                        div {class:"download-info",div {class:"download-top",
                            span {class:"lib-title",title:"{item.url}","{item.filename}"}span {class:"download-state {style}","{l.t(label)}"}}
                            div {class:"download-bar",div {class:"download-fill",class:if done {"done"}else if style=="bad" {"bad"},width:"{pct}%"}}
                            div {class:"download-meta",dir:"ltr",
                                "{format_bytes(item.received_bytes)}"
                                if item.total_bytes>0 {" / {format_bytes(item.total_bytes)}"}
                                if running {" · {pct}%"}
                                " · "
                                span {class:"lib-url",if item.path.is_empty() {"{item.url}"}else{"{item.path}"}}
                            }
                        }
                        div {class:"download-actions",
                            if running||paused{
                                if ui.desktop.downloads.can_pause(id) {
                                    button {class:"lib-btn",onclick:move |_|state.read().desktop.downloads.control(id,if paused{Control::Running}else{Control::Paused}),
                                        if paused {"{l.t(\"Resume\")}"}else{"{l.t(\"Pause\")}"}}
                                }
                                button {class:"lib-btn danger",onclick:move |_|state.read().desktop.downloads.control(id,Control::Cancelled),"{l.t(\"Cancel\")}"}
                            }else{
                                if done&&!item.path.is_empty(){
                                    button {class:"lib-btn primary",onclick:move |_|state.write().open_download(id,false),"{l.t(\"Open\")}"}
                                    button {class:"lib-btn",onclick:move |_|state.write().open_download(id,true),"{l.t(\"Show in folder\")}"}
                                }else if bun_automation::web_url(&url).is_ok(){
                                    button {class:"lib-btn",onclick:move |_|state.write().request_download(url.clone(),PathBuf::from(&name),None,None),"{l.t(\"Retry\")}"}
                                }
                                button {class:"lib-btn danger",aria_label:l.t("Delete"),onclick:move |_|state.write().forget_download(Some(id)),Icon {name:"close",size:13}}
                            }
                        }
                    }
                }
            }
        }
    }
}
