use super::{icons::Icon, Panel, State};
use crate::{
    engine::{Event as HostEvent, ViewId},
    tabs::Tabs,
};
use bun_automation::Output;
use dioxus::prelude::*;
use std::time::{Duration, Instant};
use tokio::sync::oneshot;

#[derive(Default)]
pub(super) struct Find {
    query: String,
    case: bool,
    pub pending: bool,
    pub request: u64,
    pub count: usize,
    pub index: usize,
}

impl Find {
    pub fn clear(&mut self, tabs: &Tabs) {
        *self = Self {
            request: self.request + 1,
            ..Default::default()
        };
        if let Ok(page) = tabs.active_page() {
            page.evaluate(
                "window.getSelection()?.removeAllRanges()",
                oneshot::channel().0,
            );
        }
    }
}

// Coalesce typing before scanning the document. An explicit step, a case
// change or closing the bar invalidates both the timer and earlier replies.
fn input(mut state: Signal<State>, query: String) {
    let mut ui = state.write();
    let find = &mut ui.find;
    find.query = query;
    find.index = 0;
    if find.query.is_empty() {
        ui.search(true, false);
        return;
    }
    find.pending = true;
    find.request += 1;
    let request = find.request;
    drop(ui);
    spawn(async move {
        tokio::time::sleep(Duration::from_millis(90)).await;
        if state.peek().find.request == request {
            state.write().search(true, false);
        }
    });
}

impl State {
    pub fn search(&mut self, forward: bool, next: bool) {
        if self.panel != Panel::Find || (next && self.find.query.is_empty()) {
            return;
        }
        let Ok(page) = self.tabs.active_page() else {
            return;
        };
        let find = &mut self.find;
        find.pending = true;
        find.request += 1;
        let number = find.request;
        let query = serde_json::to_string(&find.query).unwrap_or_default();
        let case = find.case;
        let position = if !next {
            0
        } else if forward {
            find.index as i32
        } else {
            find.index.max(1) as i32 - 2
        };
        // Only the content view runs this expression. User text is JSON data;
        // no mark elements or scripts are left in the visited document.
        let script = format!(
            r#"(()=>{{
            const s=window.getSelection();s.removeAllRanges();
            const query={query};
            if(!query || !document.body)return [0,0];
            const pattern=new RegExp(query.replace(/[.*+?^${{}}()|[\]\\]/g,'\\$&'),{case}?'gu':'giu');
            const w=document.createTreeWalker(document.body,NodeFilter.SHOW_TEXT), found=[];
            while(w.nextNode() && found.length<10000){{
                const n=w.currentNode,p=n.parentElement;
                if(!p||p.closest('style,script,noscript,template,[hidden]')||!p.getClientRects().length)continue;
                for(const match of n.data.matchAll(pattern)){{
                    found.push([n,match.index,match[0].length]);
                    if(found.length===10000)break;
                }}
            }}
            const count=found.length;if(!count)return [0,0];
            const index=(({position}%count)+count)%count,[n,i,length]=found[index];
            const r=document.createRange();r.setStart(n,i);r.setEnd(n,i+length);
            s.addRange(r);n.parentElement.scrollIntoView({{block:'center',inline:'nearest'}});
            return [count,index+1];
        }})()"#
        );
        let (reply, rx) = oneshot::channel();
        page.evaluate(&script, reply);
        let events = self.events.clone();
        spawn(async move {
            let (count, index) = match rx.await {
                Ok(Ok(Output::Json(v))) => (
                    v[0].as_u64().unwrap_or_default() as usize,
                    v[1].as_u64().unwrap_or_default() as usize,
                ),
                _ => (0, 0),
            };
            let _ = events.send(HostEvent::Found(number, count, index));
        });
    }

    pub fn pick_element(&mut self) {
        if self.desktop.db.is_isolated() || self.tabs.is_disposable(self.tabs.active().id) {
            self.error = self
                .lang
                .t("Site rules are disabled in private tabs")
                .into();
            return;
        }
        self.show(Panel::None);
        let Some(id) = self.tabs.active_view() else {
            self.error = self.lang.t("Open a web page first").into();
            return;
        };
        let Ok(page) = self.tabs.active_page() else {
            return;
        };
        // Only numeric child indexes cross the trust boundary. Build the CSS
        // selector and site prefix locally, and confirm before saving a rule.
        page.evaluate(r#"(()=>{
            window.__bunPickCancel?.();
            const c=new AbortController(), options={capture:true,signal:c.signal};
            const box=document.createElement('div');
            box.style.cssText='pointer-events:none;position:fixed;z-index:2147483647;outline:2px solid #9db8ff;background:#9db8ff44';
            document.documentElement.append(box);window.__bunPicked=true;
            const end=value=>{box.remove();c.abort();window.__bunPicked=value;delete window.__bunPickCancel};
            window.__bunPickCancel=()=>end(false);
            addEventListener('pointermove',e=>{
                const {x,y,width,height}=e.target.getBoundingClientRect();
                Object.assign(box.style,{left:x+'px',top:y+'px',width:width+'px',height:height+'px'});
            },options);
            addEventListener('keydown',e=>{if(e.key==='Escape')end(false)},options);
            addEventListener('click',e=>{
                e.preventDefault();e.stopImmediatePropagation();
                let indexes=[],node=e.target;
                while(node && node!==document.body && node.parentElement){
                    indexes.unshift(Array.prototype.indexOf.call(node.parentElement.children,node)+1);node=node.parentElement;
                }
                end(node===document.body?indexes:false);
            },options);
            setTimeout(()=>{if(!c.signal.aborted)end(false)},60000);return true;
        })()"#,oneshot::channel().0);
        self.check_picker(id, Instant::now() + Duration::from_secs(60));
    }

    pub fn check_picker(&mut self, id: ViewId, deadline: Instant) {
        if self.tabs.active_view() != Some(id) || Instant::now() > deadline {
            return;
        }
        let Ok(page) = self.tabs.active_page() else {
            return;
        };
        let (reply, rx) = oneshot::channel();
        page.evaluate("window.__bunPicked??false", reply);
        let events = self.events.clone();
        spawn(async move {
            let Ok(Ok(Output::Json(value))) = rx.await else {
                return;
            };
            if value.is_null() || value == false {
                return;
            }
            if value == true {
                tokio::time::sleep(Duration::from_millis(150)).await;
                let _ = events.send(HostEvent::CheckPicker(id, deadline));
            } else if let Some(indexes) =
                value.as_array().filter(|v| !v.is_empty() && v.len() <= 64)
            {
                let mut selector = String::from("body");
                for index in indexes {
                    let Some(n) = index.as_u64().filter(|n| (1..=100000).contains(n)) else {
                        return;
                    };
                    selector.push_str(&format!(">:nth-child({n})"));
                }
                let _ = events.send(HostEvent::Picked(id, selector));
            }
        });
    }

    pub fn apply_picked(&mut self, selector: String) {
        let Some(host) = bun_core::url::host_of(&self.tabs.active().url) else {
            return;
        };
        let filter = format!("{host}##{selector}");
        let accepted = rfd::MessageDialog::new()
            .set_title(self.lang.t("Block element"))
            .set_description(&filter)
            .set_buttons(rfd::MessageButtons::OkCancel)
            .show();
        if accepted != rfd::MessageDialogResult::Ok {
            return;
        }
        self.save_preferences(|s| {
            s.custom_filters.push('\n');
            s.custom_filters.push_str(&filter);
        });
        if let Ok(page) = self.tabs.active_page() {
            page.evaluate(&format!("document.querySelector('{selector}')?.style.setProperty('display','none','important')"),oneshot::channel().0);
        }
    }
}

#[component]
pub(super) fn FindBar() -> Element {
    let mut state = use_context::<Signal<State>>();
    let ui = state.read();
    let f = &ui.find;
    let lang = ui.lang;
    rsx! {
        div {class:"find-wrap",
            div {class:"findbar",role:"search",aria_label:lang.t("Find in page"),
                span {class:"find-icon", Icon {name:"search"}}
                input { class:"find-input",value:"{f.query}",placeholder:lang.t("Find in page"),aria_label:lang.t("Find in page"),
                    spellcheck:"false",autocomplete:"off",
                    onmounted:move |e|super::menu::focus(e.data()),
                    oninput:move |e|input(state,e.value()),
                    onkeydown:move |e|if e.key()==Key::Enter {e.prevent_default();state.write().search(!e.modifiers().shift(),true);}
                }
                if !f.query.is_empty() && !f.pending {
                    span {class:"find-count",class:if f.count==0 {"none"},role:"status",
                        if f.count==0 {{lang.t("No results")}} else {"{f.index}/{f.count}"}
                    }
                }
                button {class:"find-btn text",class:if f.case {"on"},title:lang.t("Match case"),aria_label:lang.t("Match case"),aria_pressed:f.case,
                    onclick:move |_|{let mut ui=state.write();ui.find.case = !ui.find.case;ui.search(true,false);},"Aa"}
                for (forward,name,title) in [(false,"up","Find previous match"),(true,"down","Find next match")] {
                    button {class:"find-btn",title:lang.t(title),aria_label:lang.t(title),onclick:move |_|state.write().search(forward,true),
                        Icon {name}}
                }
                button {class:"find-btn",title:lang.t("Close"),aria_label:lang.t("Close"),onclick:move |_|state.write().show(Panel::None),Icon{name:"close"}}
            }
        }
    }
}
