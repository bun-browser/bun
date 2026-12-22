use super::{icons::Icon, Change, Panel, State};
use crate::{download::Control, tabs::internal};
use bun_automation::Action;
use dioxus::prelude::*;
use std::path::{Path, PathBuf};

impl State {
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

    pub fn request_download(&mut self, url: String, hint: PathBuf) {
        if self.desktop.automated {
            self.error = "Automatic file downloads are disabled in MCP sessions".into();
            return;
        }
        let suggested = hint
            .file_name()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty() && !s.contains(['/', '\\', ':']) && !s.starts_with('.'))
            .unwrap_or("download.bin");
        let target = if self.settings.downloads_ask {
            rfd::FileDialog::new().set_file_name(suggested).save_file()
        } else {
            dirs::download_dir().map(|dir| dir.join(suggested))
        };
        if let Some(path) = target {
            let result = self.desktop.downloads.start(
                &self.desktop.db,
                url,
                path,
                self.desktop.route.port(),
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
        let Some(item) = self.downloads.get_mut(id) else {
            return;
        };
        let path = Path::new(&item.path);
        if !path.is_absolute() || !path.is_file() {
            self.error = "File unavailable".into();
            return;
        }
        let result = if folder {
            open::that(path.parent().unwrap_or(path))
        } else if confirm(self.lang.t("Open"), &item.path) {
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
    let mut context = use_signal(|| None::<(u64, i32, i32)>);
    let mut rename = use_signal(|| None::<u64>);
    let mut name = use_signal(String::new);
    let ui = state.read();
    let l = ui.lang;
    let list = &ui.bookmarks.items;
    let active = &ui.tabs.active().url;
    let saved = ui.bookmarks.contains(active);
    let action = if saved { "close" } else { "plus" };
    rsx! {
        div {class:"bm-panel",role:"dialog",aria_label:l.t("Bookmarks"),onclick:move |_|context.set(None),
            div {class:"bm-head",
                span {class:"bm-title","{l.t(\"Bookmarks\")}"}span {class:"bm-count","{list.len()}"}
                button {class:"bm-add",disabled:internal(active),title:l.t("Add or remove the current page"),aria_label:l.t("Add or remove the current page"),
                    onclick:move |_|state.write().bookmark(),Icon {name:action}}
            }
            if list.is_empty(){
                div {class:"bm-empty",p {"{l.t(\"No bookmarks yet\")}"}span {"{l.t(\"Press ★ in the toolbar or + above to save the current page.\")}"}}
            }else{
                div {class:"bm-grid",role:"list",
                    for mark in list {
                        {
                            let id=mark.id;
                            let hue=mark.url.bytes().fold(0u32,|h,b|h.wrapping_mul(31).wrapping_add(b.into()))%360;
                            let letter=mark.title.chars().next().unwrap_or('·').to_uppercase().to_string();
                            let url=mark.url.clone();
                            let icon=mark.icon.as_deref().filter(|s|s.starts_with("data:image/png;base64,")&&s.len()<131072);
                            let symbol=rsx! {span {class:"bm-icon",class:if icon.is_some() {"has-icon"},style:"--tile-hue:{hue}",
                                if let Some(src)=icon {img {src:"{src}",alt:""}}else{span {class:"bm-letter","{letter}"}}
                            }};
                            rsx!{
                                div {class:"bm-cell",key:"{id}",role:"listitem",
                                    if rename()==Some(id){
                                        div {class:"bm-tile renaming",
                                            {symbol}
                                            input {class:"bm-rename",aria_label:l.t("Bookmark name"),value:"{name}",autofocus:true,
                                                oninput:move |e|name.set(e.value()),
                                                onblur:move |_|if rename.take()==Some(id){state.write().rename_bookmark(id,&name());},
                                                onkeydown:move |e|match e.key(){
                                                    Key::Enter=>{state.write().rename_bookmark(id,&name());rename.set(None);},
                                                    Key::Escape=>{e.stop_propagation();rename.set(None);},_=>{}
                                                }
                                            }
                                        }
                                    }else {
                                        button {class:"bm-tile",title:"{mark.title} · {mark.url}",
                                            onclick:move |_|state.write().act(Action::Open(url.clone())),
                                            oncontextmenu:move |e|{e.prevent_default();let p=e.client_coordinates();context.set(Some((id,p.x as i32,p.y as i32)));},
                                            {symbol}span {class:"bm-name","{mark.title}"}
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            if let Some((id,x,y))=context(){
                div {class:"bm-context",role:"menu",position:"fixed",left:"min({x}px,100vw - 130px)",top:"min({y}px,100vh - 86px)",
                    button {class:"bm-context-item",role:"menuitem",onclick:move |_|{
                        if let Some(mark)=state.read().bookmarks.items.iter().find(|m|m.id==id){name.set(mark.title.clone());rename.set(Some(id));}
                    },"{l.t(\"Rename\")}"}
                    button {class:"bm-context-item danger",role:"menuitem",onclick:move |_|{
                        let mut ui=state.write();if ui.bookmarks.remove(id){ui.bookmarks_changed();}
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
    let mut state = use_context::<Signal<State>>();
    let mut search = use_signal(String::new);
    let ui = state.read();
    let l = ui.lang;
    let query = search().to_lowercase();
    let offset = time::UtcOffset::current_local_offset().unwrap_or(time::UtcOffset::UTC);
    let mut last = None;
    let mut any = false;
    let rows=ui.history.iter().enumerate().filter(|(_,h)|query.is_empty()||h.url.to_lowercase().contains(&query)||h.title.to_lowercase().contains(&query))
        .map(|(index,h)|{
            any=true;
            let date=time::OffsetDateTime::from_unix_timestamp(h.visited_at).unwrap_or(time::OffsetDateTime::UNIX_EPOCH).to_offset(offset);
            let group=last.replace(date.date())!=Some(date.date());
            let url=h.url.clone();
            let stamp=format!("{:02}:{:02}",date.hour(),date.minute());
            rsx!{
                if group {div {class:"lib-group","{date.date()}"}}
                div {class:"lib-row",
                    span {class:"lib-time",dir:"ltr","{stamp}"}
                    button {class:"lib-main",onclick:move |_|state.write().act(Action::Open(url.clone())),
                        span {class:"lib-title","{h.title}"}span {class:"lib-url",dir:"ltr","{h.url}"}
                    }
                    button {class:"lib-btn danger",aria_label:l.t("Delete"),onclick:move |_|state.write().delete_history(Some(index)),Icon {name:"close",size:13}}
                }
            }
        }).collect::<Vec<_>>();
    rsx! {
        div {class:"library-bar",
            input {class:"library-search",autofocus:true,placeholder:l.t("Search history"),aria_label:l.t("Search history"),value:"{search}",oninput:move |e|search.set(e.value())}
            span {class:"library-count",{l.n("Visits: {n}",ui.history.len())}}
            button {class:"btn",disabled:ui.history.is_empty(),onclick:move |_|state.write().delete_history(None),"{l.t(\"Clear all\")}"}
        }
        if !any {div {class:"library-empty",if query.is_empty() {"{l.t(\"History is empty.\")}"}else {"{l.t(\"Nothing matches your search.\")}"}}}
        {rows.into_iter()}
    }
}

#[component]
fn Downloads() -> Element {
    let mut state = use_context::<Signal<State>>();
    let ui = state.read();
    let l = ui.lang;
    rsx! {
        div {class:"library-bar",
            label {class:"library-grow",input {r#type:"checkbox",checked:ui.settings.downloads_ask,
                onchange:move |e|state.write().save_preferences(|p|p.downloads_ask=e.checked())}
                " {l.t(\"Ask where to save each file\")}"
            }
            button {class:"btn",onclick:move |_|state.write().forget_download(None),"{l.t(\"Clear finished\")}"}
        }
        if ui.downloads.items.is_empty(){div {class:"library-empty","{l.t(\"No downloads yet.\")}"}}
        for item in &ui.downloads.items {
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
                            div {class:"download-bar",div {class:"download-fill",class:if done {"done"},width:"{pct}%"}}
                            div {class:"download-meta",dir:"ltr","{item.received_bytes} B · {item.path}"}
                        }
                        div {class:"download-actions",
                            if running||paused{
                                button {class:"lib-btn",onclick:move |_|state.read().desktop.downloads.control(id,if paused{Control::Running}else{Control::Paused}),
                                    if paused {"{l.t(\"Resume\")}"}else{"{l.t(\"Pause\")}"}}
                                button {class:"lib-btn danger",onclick:move |_|state.read().desktop.downloads.control(id,Control::Cancelled),"{l.t(\"Cancel\")}"}
                            }else{
                                if done&&!item.path.is_empty(){
                                    button {class:"lib-btn primary",onclick:move |_|state.write().open_download(id,false),"{l.t(\"Open\")}"}
                                    button {class:"lib-btn",onclick:move |_|state.write().open_download(id,true),"{l.t(\"Show in folder\")}"}
                                }else{
                                    button {class:"lib-btn",onclick:move |_|state.write().request_download(url.clone(),PathBuf::from(&name)),"{l.t(\"Retry\")}"}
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
