use super::{
    find::FindBar, icons::Icon, library, settings, styles, theme, Grip, Panel, Section, Shortcut,
    State,
};
use crate::tabs::internal;
use bun_automation::{Action, Navigation, TabId};
use bun_core::{
    settings::{PastelMode, SidebarSide, UiState, SIDEBAR_WIDTH_RANGE},
    url::{normalize_input_with, DONATE_URL, NEWTAB_URL},
};
use dioxus::html::input_data::MouseButton;
use dioxus::prelude::*;

// Creating a child WebView can pump pointer events while the window state is
// mutably borrowed. Title-bar gestures need only their own starting point.
#[derive(Clone, Copy)]
struct WindowDrag(Signal<Option<(f64, f64)>>);

fn toggle_maximized(_: MouseEvent) {
    // Windows can dispatch Resized synchronously. Its handler needs to write
    // State to resize the page, so don't borrow State to get the window here.
    dioxus_desktop::window().toggle_maximized();
}

// A single cancellable delay across the button and popup. The gap between
// them can be crossed in either direction without taking another screenshot.
#[derive(Clone, Copy)]
pub(super) struct BookmarkHover(Signal<Option<dioxus::dioxus_core::Task>>);

impl BookmarkHover {
    pub(super) fn new() -> Self {
        Self(Signal::new(None))
    }

    pub(super) fn cancel(mut self) {
        if let Some(task) = self.0.take() {
            task.cancel();
        }
    }

    fn change(mut self, mut state: Signal<State>, enter: bool) {
        self.cancel();
        let (from, to, delay) = if enter {
            (Panel::None, Panel::BookmarksHover, 140)
        } else {
            (Panel::BookmarksHover, Panel::None, 200)
        };
        if !state
            .try_peek()
            .is_ok_and(|ui| ui.panel == from && ui.grip.is_none())
        {
            return;
        }
        let timer = spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(delay)).await;
            self.0.set(None);
            if let Ok(mut ui) = state.try_write() {
                if ui.panel == from && ui.grip.is_none() {
                    ui.show(to);
                }
            }
        });
        self.0.set(Some(timer));
    }
}

impl WindowDrag {
    fn start(mut self, e: MouseEvent) {
        let p = e.client_coordinates();
        self.0
            .set((e.trigger_button() == Some(MouseButton::Primary)).then_some((p.x, p.y)));
    }

    fn move_window(mut self, e: PointerEvent, window: &super::DesktopContext) {
        let Some((x, y)) = *self.0.peek() else {
            return;
        };
        // Starting the native move loop on mouse-down consumes double-clicks.
        let p = e.client_coordinates();
        if !e.held_buttons().contains(MouseButton::Primary) {
            self.0.set(None);
        } else if (p.x - x).hypot(p.y - y) >= 5. {
            self.0.set(None);
            window.drag();
        }
    }
}

#[component]
fn StyleSheet() -> Element {
    rsx! {style {"{theme::FONTS.as_str()}{styles::STYLE}"}}
}

#[component]
pub(super) fn Shell() -> Element {
    let mut state = use_context::<Signal<State>>();
    let mut mover = use_context_provider(|| WindowDrag(Signal::new(None)));
    let window = dioxus_desktop::use_window();
    let ui = state.read();
    let l = ui.lang;
    let prefs = &ui.settings.ui;
    let side = match prefs.sidebar_side {
        SidebarSide::Top => "top",
        SidebarSide::Left => "side-left",
        SidebarSide::Right => "side-right",
    };
    let grip = ui.grip.map(|resize| resize.kind);
    // A quick press and release can arrive before the next render. Read the
    // current pointer from the signal and leave unrelated input alone.
    let resizing = move |id| {
        state
            .try_peek()
            .is_ok_and(|s| s.grip.is_some_and(|r| r.pointer == id))
    };
    let cancel = move |e: PointerEvent| {
        if resizing(e.pointer_id()) {
            state.write().cancel_resize();
        }
        mover.0.set(None);
    };
    let modal = ui.panel.hides_page() && ui.panel != Panel::BookmarksHover;
    let ratio = ui.tabs.ratio.clamp(15, 85);
    let divider = format!("calc((100% - 6px) * {})", f64::from(ratio) / 100.);
    let active = ui.tabs.active();
    rsx! {
        StyleSheet {}
        div {
            class:"bun",position:"fixed",top:"0",right:"0",bottom:"0",left:"0",style:theme::properties(prefs),
            lang:l.code(),dir:l.dir(),tabindex:"-1",
            "data-surface":theme::surface(prefs.surface_style),
            "data-pastel":if prefs.pastel_mode==PastelMode::Light {"light"} else {"dark"},
            onkeydown:move |e|{
                let mods=e.modifiers();
                if let Some(cmd)=Shortcut::from_key(&e.code().to_string(),mods.ctrl()||mods.meta(),mods.shift(),mods.alt()){
                    e.prevent_default();
                    state.write().shortcut(cmd);
                }
            },
            onpointermove:move |e|if resizing(e.pointer_id()) {
                state.write().drag(e.client_coordinates().x);
            }else{mover.move_window(e,&window);},
            onpointerup:move |e| {
                if resizing(e.pointer_id()) {
                    state.write().end_resize();
                }
                mover.0.set(None);
            },
            onpointercancel:cancel,
            onlostpointercapture:cancel,
            div {class:"shell {side}",class:if prefs.always_show_tab_close {"always-close"},
                class:if prefs.sidebar_side!=SidebarSide::Top && prefs.sidebar_width<240 {"narrow"},
                class:if ui.is_fullscreen() {"fullscreen"},class:if grip.is_some() {"resizing"},
                // Inert is a presence attribute. Dioxus 0.7 otherwise leaves
                // inert="false" on the shell and the browser ignores all input.
                inert:modal.then_some(true),
                Sidebar {}
                if prefs.sidebar_side!=SidebarSide::Top {
                    div {class:"sidebar-resizer",class:if grip==Some(Grip::Sidebar) {"active"}, role:"separator",tabindex:"0", aria_orientation:"vertical",
                        aria_label:l.t("Resize sidebar"),aria_valuenow:"{prefs.sidebar_width}",
                        aria_valuemin:"{SIDEBAR_WIDTH_RANGE.0}",aria_valuemax:"{SIDEBAR_WIDTH_RANGE.1}",
                        title:l.t("Drag to resize the sidebar — double-click to reset"),
                        onpointerdown:move |e|state.write().begin_resize(Grip::Sidebar,e),
                        ondoubleclick:move |_|state.write().save_preferences(|p|p.ui.sidebar_width=UiState::default().sidebar_width),
                        onkeydown:move |e|{
                            let step=match e.key(){Key::ArrowLeft=>-12,Key::ArrowRight=>12,_=>return};
                            e.prevent_default();
                            e.stop_propagation();
                            let sign=if state.read().sidebar()==SidebarSide::Right {-1} else {1};
                            state.write().save_preferences(|p|p.ui.sidebar_width=p.ui.sidebar_width.saturating_add_signed(sign*step));
                        }
                    }
                }
                section {class:"main",
                    Toolbar {}
                    main {class:"viewport",
                        div {position:"absolute",top:"0",bottom:"0",left:"0",width:if ui.tabs.split.is_some() {"{divider}"}else{"100%"},
                            Backdrop {tab:active.id, url:active.url.clone(), suspended:active.suspended}
                        }
                        if let Some(other)=ui.tabs.all().find(|t|Some(t.id)==ui.tabs.split){
                            div {position:"absolute",top:"0",bottom:"0",right:"0",left:"calc({divider} + 6px)",
                                Backdrop {tab:other.id, url:other.url.clone(),suspended:false}
                            }
                            div {class:"split-handle",class:if !(6..=94).contains(&ui.tabs.ratio) {"closing"},
                                class:if grip==Some(Grip::Split) {"dragging"},
                                left:"{divider}",role:"separator",aria_orientation:"vertical",aria_valuenow:"{ratio}",
                                aria_valuemin:"15",aria_valuemax:"85",
                                aria_label:l.t("Resize split panes"),
                                title:l.t("Drag to resize — double-click for 50/50, drag to the edge to close"),
                                onpointerdown:move |e|state.write().begin_resize(Grip::Split,e),
                                ondoubleclick:move |_|{let mut ui=state.write();ui.tabs.ratio=50;ui.resize();},
                                span {class:"split-grip"}
                            }
                        }
                        if ui.panel==Panel::Find {FindBar {}}
                    }
                }
                div {class:"window-controls",onmousedown:move |e|mover.start(e),
                    ondoubleclick:toggle_maximized,
                    for (name,title) in [("minimize","Minimize"),("maximize","Maximize"),("close","Close")] {
                        button {class:"win-btn",class:if name=="close" {"close"},title:l.t(title),aria_label:l.t(title),
                            onmousedown:move |e|e.stop_propagation(),ondoubleclick:move |e|e.stop_propagation(),
                            onclick:move |_|{
                                let window=dioxus_desktop::window();
                                match name {"minimize"=>window.set_minimized(true),"maximize"=>window.toggle_maximized(),_=>window.close()}
                            },
                            Icon {name,size:14}
                        }
                    }
                }
            }
            match ui.panel {
                Panel::None|Panel::Find=>rsx!{},
                Panel::Welcome=>rsx!{Welcome {}},
                Panel::Settings(section)=>rsx!{settings::SettingsPanel {section}},
                Panel::History|Panel::Downloads|Panel::Extensions=>rsx!{ library::Library {} },
                _=>rsx!{Popup {}},
            }
            if !ui.error.is_empty() {
                button {class:"alert",role:"alert",title:"{ui.error}",onclick:move |_|state.write().error.clear(),"{ui.error} ×"}
            }
        }
    }
}

#[component]
fn Backdrop(tab: TabId, url: String, suspended: bool) -> Element {
    let mut state = use_context::<Signal<State>>();
    let ui = state.read();
    let l = ui.lang;
    let frame = ui.frame_id;
    rsx! {
        if ui.previews.get(&tab).is_some_and(|p|p.src.is_some()) {
            Preview {key:"{frame}",frame,tab}
        } else if url==DONATE_URL {
            Support {}
        } else if url==NEWTAB_URL {
            div {class:"backdrop",
                div {class:"backdrop-inner",
                    div {class:"backdrop-halo"}
                    img {class:"backdrop-icon",draggable:"false",src:theme::ICON.as_str(),alt:""}
                    h1 {class:"backdrop-title","Bun"}
                    p {class:"backdrop-tagline","{l.t(\"a quiet browser\")}"}
                }
                if cfg!(debug_assertions) { div {class:"backdrop-foot","Dioxus · WebView · Rust"} }
            }
        } else if suspended {
            div {class:"backdrop",
                button {class:"btn primary",onclick:move |_|state.write().shortcut(Shortcut::Reload),
                    "{l.t(\"Reload page\")}"}
            }
        }
    }
}

// WebView2 can still be compositing a loaded preview when the next animation
// frame runs. Wait for this pane's image to be presented before hiding the
// native pages. WebKit versions without Element Timing get a paint cycle.
async fn wait_for_preview(frame: u64, tab: TabId) {
    let painted = document::eval(&format!(
        r#"
        return new Promise(done => {{
            if (!globalThis.PerformanceObserver?.supportedEntryTypes?.includes('element')) {{
                requestAnimationFrame(() => requestAnimationFrame(done));
                return;
            }}
            const observer = new PerformanceObserver(entries => {{
                if (entries.getEntries().some(e => e.identifier === 'preview-{frame}-{tab}')) finish();
            }});
            function finish() {{
                observer.disconnect();
                clearTimeout(timer);
                done(true);
            }}
            const timer = setTimeout(finish, 500);
            observer.observe({{type:'element', buffered:true}});
        }})"#
    ));
    // A minimized shell can throttle both timers and animation frames.
    let _ = tokio::time::timeout(std::time::Duration::from_secs(1), painted).await;
}

// A snapshot is immutable within its frame. Avoid copying multi-megabyte data
// URLs when the sidebar, download progress or a split divider changes.
#[component]
fn Preview(frame: u64, tab: TabId) -> Element {
    let mut state = use_context::<Signal<State>>();
    let ui = state.peek();
    let Some(src) = ui.previews.get(&tab).and_then(|p| p.src.as_ref()) else {
        return rsx! {};
    };
    rsx! {
        img {class:"page-preview",src:"{src}",alt:"",decoding:"sync",elementtiming:"preview-{frame}-{tab}",
            onload:move |_|async move {
                wait_for_preview(frame,tab).await;
                state.write().finish_preview(frame,tab,true);
            },
            onerror:move |_|state.write().finish_preview(frame,tab,false),
        }
    }
}

#[component]
fn NewTab(bottom: bool) -> Element {
    let mut state = use_context::<Signal<State>>();
    let l = state.read().lang;
    rsx! {button {class:"new-tab",class:if bottom {"new-tab-bottom"},title:l.t("New tab (Ctrl+T)"),aria_label:l.t("New tab"),
        onclick:move |_|state.write().shortcut(Shortcut::NewTab),
        oncontextmenu:move |e|{
            e.prevent_default();
            let pos=e.client_coordinates();
            state.write().show(Panel::NewTabMenu(pos.x as i32,pos.y as i32));
        },
        Icon {name:"plus"} span {"{l.t(\"New tab\")}"} kbd {"Ctrl T"}
    }}
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum DropZone {
    Left,
    Before,
    After,
    Right,
}

impl DropZone {
    fn at(relative: f64) -> Self {
        if relative < 0.3 {
            Self::Left
        } else if relative < 0.5 {
            Self::Before
        } else if relative <= 0.7 {
            Self::After
        } else {
            Self::Right
        }
    }
}

// Keep wheel handling synchronous in the shell WebView. A round trip through
// Rust for each tick would race the native scroll and lose trackpad deltas.
const TAB_SCROLL: &str = r#"(() => {
    const tabs = document.querySelector('.tabs');
    const strip = tabs.parentElement;
    const back = strip.querySelector('.tab-scroll-back');
    const forward = strip.querySelector('.tab-scroll-forward');
    const horizontal = () => tabs.getAttribute('aria-orientation') === 'horizontal';
    const direction = () => tabs.dir === 'rtl' ? -1 : 1;
    function edges() {
        const offset = Math.abs(tabs.scrollLeft);
        back.disabled = offset <= 1;
        forward.disabled = offset + tabs.clientWidth >= tabs.scrollWidth - 1;
    }
    function layout(reveal) {
        // Compare with the full width, including any space used by the arrows.
        strip.toggleAttribute('data-overflow', horizontal() && tabs.scrollWidth > strip.clientWidth);
        if (reveal) tabs.querySelector('.active')?.scrollIntoView({block:'nearest', inline:'nearest'});
        edges();
    }
    function page(step) {
        const width = tabs.firstElementChild.offsetWidth;
        tabs.scrollLeft += step * direction() * Math.max(width, tabs.clientWidth - width);
    }
    back.addEventListener('click', () => page(-1));
    forward.addEventListener('click', () => page(1));
    tabs.addEventListener('scroll', edges);
    strip.addEventListener('wheel', e => {
        if (!horizontal() || e.ctrlKey || e.metaKey || e.shiftKey || e.altKey ||
            Math.abs(e.deltaX) >= Math.abs(e.deltaY) || tabs.scrollWidth <= tabs.clientWidth) return;
        e.preventDefault();
        const unit = e.deltaMode === 1 ? 32 : e.deltaMode === 2 ? tabs.clientWidth : 1;
        tabs.scrollLeft += direction() * e.deltaY * unit;
    }, {passive:false});
    new ResizeObserver(() => layout(true)).observe(strip);
    // Closing a background tab should leave the user where they scrolled.
    new MutationObserver(changes => layout(changes.some(c => c.type === 'attributes'))).observe(tabs, {
        childList:true, attributes:true, attributeFilter:['data-active','aria-orientation','dir']
    });
    layout(true);
})()"#;

#[component]
fn TabStrip() -> Element {
    let mut state = use_context::<Signal<State>>();
    let mover = use_context::<WindowDrag>();
    let mut source = use_signal(|| None::<TabId>);
    let mut target = use_signal(|| None::<(TabId, DropZone)>);
    let mut strip = use_signal(|| None::<std::rc::Rc<MountedData>>);
    let mut strip_drop = use_signal(|| false);
    let mut strip_width = use_signal(|| 0.);
    let ui = state.read();
    let prefs = &ui.settings.ui;
    let l = ui.lang;
    let top = prefs.sidebar_side == SidebarSide::Top;
    let active = ui.tabs.active().id;
    let back = format!("{}: {}", l.t("Tabs"), l.t("Back"));
    let forward = format!("{}: {}", l.t("Tabs"), l.t("Forward"));
    let (back_icon, forward_icon) = if l.rtl() {
        ("forward", "back")
    } else {
        ("back", "forward")
    };
    let count = ui.tabs.all().count().max(1) as f64;
    let tab_width = if top {
        // The row has two 2px insets and a 3px gap between each pair.
        ((strip_width() - 4. - (count - 1.) * 3.) / count).clamp(92., 190.)
    } else {
        f64::from(prefs.sidebar_width) - 16.
    };
    rsx! {
        div {class:"tab-strip",
            button {class:"nav-btn tab-scroll-back",title:"{back}",aria_label:"{back}",
                Icon {name:back_icon}
            }
            div {class:"tabs",class:if strip_drop() {"strip-drop"},role:"tablist",aria_label:l.t("Open tabs"),
                aria_orientation:if top {"horizontal"}else{"vertical"},dir:l.dir(),"data-active":"{active}",
                onmounted:move |e|{
                    strip.set(Some(e.data()));
                    let _=state.peek().window.webview.evaluate_script(TAB_SCROLL);
                },
                onmousedown:move |e|mover.start(e),
                ondoubleclick:toggle_maximized,
                ondragover:move |e|if source().is_some(){
                    e.prevent_default();
                    if !strip_drop(){strip_drop.set(true);target.set(None);}
                },
                ondrop:move |e|{
                    e.prevent_default();
                    if let Some(id)=source.take(){state.write().drop_tab(id,None);}
                    strip_drop.set(false);
                    target.set(None);
                },
                for (tab,disposable) in ui.tabs.with_privacy() {
                    {
                        let id=tab.id;
                        let label=match tab.url.as_str() {
                            NEWTAB_URL=>l.t("New tab"), DONATE_URL=>l.t("Support Bun"),
                            url if tab.title.is_empty()||tab.title==url=>url.split_once("://").map_or(url,|p|p.1).trim_end_matches('/'),
                            _=>tab.title.as_str(),
                        };
                        let glyph=match tab.url.as_str() {NEWTAB_URL=>"✦".to_owned(),DONATE_URL=>"♥".to_owned(),
                            _=>label.trim_start_matches("www.").chars().next().unwrap_or('·').to_uppercase().collect()};
                        rsx!{
                            div {key:"{id}",class:"tab",class:if tab.active {"active"},
                                class:if tab.suspended {"suspended"},
                                class:if ui.tabs.split==Some(id) {"split-second"},
                                class:if ui.tabs.split.is_some() && tab.active {"split-primary"},
                                class:if source()==Some(id) {"dragging"},
                                class:if target()==Some((id,DropZone::Left)) {"drop-left"},
                                class:if target()==Some((id,DropZone::Right)) {"drop-right"},
                                class:if target()==Some((id,DropZone::Before)) {"drop-before"},
                                class:if target()==Some((id,DropZone::After)) {"drop-after"},
                                role:"tab",tabindex:"0",title:"{label}",aria_selected:tab.active,draggable:"true",
                                onmousedown:move |e|e.stop_propagation(),
                                ondoubleclick:move |e|e.stop_propagation(),
                                onclick:move |_|state.write().act(Action::Activate(id)),
                                onauxclick:move |e|if e.trigger_button()==Some(dioxus::html::input_data::MouseButton::Auxiliary){state.write().act(Action::Close(id));},
                                onkeydown:move |e|if e.key()==Key::Enter || e.code()==Code::Space {
                                    e.prevent_default();
                                    state.read().act(Action::Activate(id));
                                },
                                oncontextmenu:move |e|{
                                    e.prevent_default();
                                    if state.read().tabs.active().id==id && state.read().tabs.split.is_none() && internal(&state.read().tabs.active().url){return;}
                                    let p=e.client_coordinates();
                                    state.write().show(Panel::TabMenu(id,p.x as i32,p.y as i32));
                                },
                                ondragstart:move |_|{
                                    source.set(Some(id));
                                    if let Some(node)=strip(){
                                        spawn(async move {
                                            if let Ok(rect)=node.get_client_rect().await {strip_width.set(rect.width());}
                                        });
                                    }
                                },
                                ondragover:move |e|{
                                    e.prevent_default();e.stop_propagation();
                                    if strip_drop(){strip_drop.set(false);}
                                    if source().is_none_or(|dragged|dragged==id) {target.set(None);return;}
                                    let zone=DropZone::at(e.element_coordinates().x/tab_width);
                                    if target()!=Some((id,zone)){target.set(Some((id,zone)));}
                                },
                                ondrop:move |e|{
                                    e.prevent_default();e.stop_propagation();
                                    let zone=target.take().filter(|t|t.0==id).map_or_else(||DropZone::at(e.element_coordinates().x/tab_width),|t|t.1);
                                    if let Some(dragged)=source.take(){state.write().drop_tab(dragged,Some((id,zone)));}
                                    strip_drop.set(false);
                                },
                                ondragend:move |_|{source.set(None);target.set(None);strip_drop.set(false);},
                                span {class:"tab-glyph",class:if tab.loading {"spinning"},"{glyph}"}
                                span {class:"tab-title",if disposable {"{l.t(\"Disposable\")} · "} "{label}"}
                                button {class:"tab-close",aria_label:l.t("Close {title}").replace("{title}",label),
                                    onkeydown:move |e|if e.key()==Key::Enter || e.code()==Code::Space {e.stop_propagation();},
                                    onclick:move |e|{e.stop_propagation();state.write().act(Action::Close(id));},
                                    Icon {name:"close",size:12}
                                }
                            }
                        }
                    }
                }
            }
            button {class:"nav-btn tab-scroll-forward",title:"{forward}",aria_label:"{forward}",
                Icon {name:forward_icon}
            }
        }
    }
}

#[component]
fn Sidebar() -> Element {
    let mut state = use_context::<Signal<State>>();
    let mover = use_context::<WindowDrag>();
    let ui = state.read();
    let prefs = &ui.settings.ui;
    let l = ui.lang;
    let top = prefs.sidebar_side == SidebarSide::Top;
    rsx! {
        aside {class:"sidebar",
            div {class:"brand-row", onmousedown:move |e|mover.start(e),ondoubleclick:toggle_maximized,
                div {class:"brand",
                    img {class:"brand-icon",src:theme::ICON.as_str(),alt:"",draggable:"false"}
                    span {class:"brand-name","Bun"}
                    if ui.desktop.ephemeral {span {class:"ephemeral-pill",
                        title:if ui.desktop.db.is_isolated() {l.t("Private pages require Tor. Sites may still identify you.")} else {""},
                        "{l.t(\"Ephemeral\")}" if ui.desktop.db.is_isolated() {" · Tor"}
                    }}
                }
            }
            if prefs.show_new_tab_button && (top || !prefs.new_tab_button_bottom) {NewTab {bottom:false}}
            div {class:"section-label","{l.t(\"Tabs\")}"}
            TabStrip {}
            div {class:"sidebar-spacer",onmousedown:move |e|mover.start(e)}
            if !top && prefs.show_new_tab_button && prefs.new_tab_button_bottom {NewTab {bottom:true}}
            if !top || prefs.sidebar_shield_widget {
                div {class:"sidebar-footer",
                    if prefs.sidebar_shield_widget {
                        button {class:"shield-card",class:if !ui.shield_on() {"off"},
                            disabled:internal(&ui.tabs.active().url)||ui.desktop.db.is_isolated()||ui.tabs.is_disposable(ui.tabs.active().id),aria_label:l.t("Shield"),aria_pressed:ui.shield_on(),
                            title:l.t(if internal(&ui.tabs.active().url) {"Shield"}else if ui.shield_on() {"Pause shield on this site"}else{"Enable shield on this site"}),
                            onclick:move |_|state.write().toggle_shield(),
                            span {class:"shield-icon",Icon {name:"shield"}}
                            span {class:"shield-text",span {class:"shield-title","{l.t(\"Shield\")}"}
                                span {class:"shield-sub",{ui.shield_status()}}
                            }
                            span {class:"switch",span {class:"switch-knob"}}
                        }
                    }
                    if !top {div {class:"sidebar-actions",Corners {top:false}}}
                }
            }
        }
    }
}

impl State {
    pub(super) fn drop_tab(&mut self, source: TabId, target: Option<(TabId, DropZone)>) {
        let destination = match target {
            Some((other, _)) if other == source => return,
            Some((other, DropZone::Left)) => return self.split(source, other),
            Some((other, DropZone::Right)) => return self.split(other, source),
            Some((other, zone)) => {
                // Insert relative to the remaining tabs after removing the source.
                let Some(i) = self
                    .tabs
                    .all()
                    .filter(|t| t.id != source)
                    .position(|t| t.id == other)
                else {
                    return;
                };
                i + usize::from(zone == DropZone::After)
            }
            None if self.tabs.split.is_some()
                && (self.tabs.split == Some(source) || self.tabs.active().id == source) =>
            {
                return self.unsplit(Some(source))
            }
            None => usize::MAX,
        };
        let result = self.tabs.move_tab(source, destination);
        self.record(result);
        let result = self.save_window();
        self.record(result);
    }

    pub fn shield_status(&self) -> String {
        if !self.settings.adblock_enabled {
            self.lang.t("Shield paused").into()
        } else if !self.shield_on() {
            self.lang.t("Paused on this site").into()
        } else if cfg!(target_os = "macos") {
            self.lang.t("Cosmetic filters only").into()
        } else {
            self.lang.n("Blocked requests: {n}", self.blocked())
        }
    }

    // The toolbar ends before a trailing sidebar. On the other side only the
    // Windows-style caption buttons on the physical right reserve space.
    pub(super) fn toolbar_end_gap(&self) -> u16 {
        let prefs = &self.settings.ui;
        match prefs.sidebar_side {
            SidebarSide::Right => prefs.sidebar_width + 8,
            SidebarSide::Left if !self.lang.rtl() => 142,
            _ => 8,
        }
    }
}

#[component]
fn Corners(top: bool) -> Element {
    let mut state = use_context::<Signal<State>>();
    let hover = use_context::<BookmarkHover>();
    let ui = state.read();
    let l = ui.lang;
    rsx! {
        button {class:if top {"nav-btn bookmarks-top-btn"}else{"bookmarks-corner-btn"},
            class:if matches!(ui.panel,Panel::Bookmarks|Panel::BookmarksHover) {"active"},
            class:if ui.panel==Panel::BookmarksHover {"hover-open"},
            aria_expanded:matches!(ui.panel,Panel::Bookmarks|Panel::BookmarksHover),
            aria_label:l.t("Bookmarks"),title:l.t("Bookmarks (Ctrl+B)"),
            onpointerenter:move |e|if e.pointer_type()=="mouse" {hover.change(state,true)},
            onpointerleave:move |_|hover.change(state,false),
            onclick:move |_|{
                hover.cancel();
                state.write().toggle(Panel::Bookmarks);
            }, Icon {name:"bookmarks"}
        }
        if ui.settings.ui.show_support_button {
            button {class:if top {"nav-btn support-top-btn"}else{"support-corner-btn"},
                aria_label:l.t("Support Bun"),title:l.t("Support Bun"),
                onclick:move |_|state.write().support(),Icon {name:"heart",size:18}
            }
        }
    }
}

#[component]
fn Toolbar() -> Element {
    let mut state = use_context::<Signal<State>>();
    let mover = use_context::<WindowDrag>();
    let mut draft = use_signal(|| None::<(TabId, String)>);
    let ui = state.read();
    let l = ui.lang;
    let tab = ui.tabs.active();
    let id = tab.id;
    let blank = internal(&tab.url);
    let value = draft.read().as_ref().filter(|(k, _)| *k == id).map_or_else(
        || {
            if blank {
                String::new()
            } else {
                tab.url.clone()
            }
        },
        |(_, s)| s.clone(),
    );
    let disposable = ui.tabs.is_disposable(id);
    let saved = !disposable && ui.bookmarks.contains(&tab.url);
    let blocked = ui.blocked();
    rsx! {
        div {class:"toolbar",onmousedown:move |e|mover.start(e),ondoubleclick:toggle_maximized,
            div {class:"nav-group",onmousedown:move |e|e.stop_propagation(),ondoubleclick:move |e|e.stop_propagation(),
                if ui.settings.ui.sidebar_side==SidebarSide::Top {Corners {top:true}}
                for (key,icon,title) in [(Shortcut::Back,"back","Back"),(Shortcut::Forward,"forward","Forward")] {
                    button {class:"nav-btn",aria_label:l.t(title),title:l.t(title),disabled:blank||tab.suspended,
                        onclick:move |_|state.write().shortcut(key),Icon {name:icon}}
                }
                if tab.loading {
                    button {class:"nav-btn",aria_label:l.t("Stop"),onclick:move |_|state.write().act(Action::Navigate(Navigation::Stop)),Icon{name:"stop"}}
                }else{
                    button {class:"nav-btn",aria_label:l.t("Reload"),disabled:blank,onclick:move |_|state.write().shortcut(Shortcut::Reload),Icon{name:"reload"}}
                }
            }
            div {class:"omnibox",role:"search",onmousedown:move |e|e.stop_propagation(),ondoubleclick:move |e|e.stop_propagation(),
                span {class:"omni-dot"}
                input {class:"omni-input",aria_label:l.t("Address and search"),placeholder:l.t("Search or enter address"),
                    spellcheck:"false",autocomplete:"off",value:"{value}",
                    onmounted:move |e|state.write().omnibox=Some(e.data()),
                    onfocus:move |_|{
                        let Ok(ui)=state.try_read() else { return };
                        let initial=if blank {String::new()}else{ui.tabs.active().url.clone()};
                        draft.set(Some((id,initial)));
                        let _=ui.window.webview.evaluate_script("document.querySelector('.omni-input')?.select()");
                    },
                    oninput:move |e|draft.set(Some((id,e.value()))),
                    onblur:move |_|draft.set(None),
                    onkeydown:move |e|{
                        if !matches!(e.key(), Key::Enter | Key::Escape) {return;}
                        // Escape belongs to the field first, even inside a split.
                        e.stop_propagation();
                        e.prevent_default();
                        if let Some(input)=state.read().omnibox.clone() {
                            spawn(async move {let _=input.set_focus(false).await;});
                        }
                        draft.set(None);
                        if e.key()==Key::Enter {
                            let engine=state.read().settings.search_engine;
                            if let Some(url)=normalize_input_with(&value,engine){
                                let _=state.read().events.send(crate::engine::Event::OpenInTab(id,url));
                            }
                        }
                    }
                }
                span {class:"omni-key",dir:"ltr","Ctrl L"}
            }
            div {class:"tool-group",onmousedown:move |e|e.stop_propagation(),ondoubleclick:move |e|e.stop_propagation(),
                super::extensions::StoreInstall {}
                button {class:"tool-btn",class:if saved {"on"},disabled:blank||disposable,aria_label:l.t("Bookmark this page"),
                    title:l.t(if saved {"Remove bookmark"}else{"Bookmark this page"}),aria_pressed:saved,onclick:move |_|state.write().bookmark(),
                    Icon {name:"star",filled:saved}
                }
                button {class:"tool-btn",class:if ui.shield_on() {"on"}else{"off"},disabled:disposable||ui.desktop.db.is_isolated(),aria_label:l.t("Shield"),
                    title:l.t("Pause / enable the shield on this site"),aria_pressed:ui.shield_on(),
                    onclick:move |_|if !blank {state.write().toggle_shield();},Icon {name:"shield"}
                }
                for (index,ext) in ui.extensions.iter().enumerate().filter(|(_,e)|e.enabled && !disposable) {
                    button {class:"tool-btn ext-tool-btn",aria_label:"{ext.name}",title:"{ext.name}",
                        onclick:move |_|{let _=state.read().events.send(crate::engine::Event::OpenPopup(index));},
                        if let Some(icon)=&ext.icon{
                            img {class:"ext-tool-icon",src:"{icon}",alt:"",draggable:"false"}
                        } else {
                            span {class:"ext-tool-letter",aria_hidden:true,"{ext.name.trim().chars().next().unwrap_or('?').to_uppercase()}"}
                        }
                        if !ext.badge.is_empty(){
                            span {class:"tool-badge ext-badge",aria_hidden:true,"{ext.badge}"}
                        }
                    }
                }
                button {class:"tool-btn",title:l.t("Menu"),aria_label:l.t("Menu"),
                    onclick:move |_|state.write().toggle(Panel::Menu),Icon {name:"menu"}
                    if blocked>0 && !ui.settings.ui.sidebar_shield_widget {
                        span {class:"tool-badge",aria_hidden:true,if blocked>99 {"99+"} else {"{blocked}"}}
                    }
                }
            }
        }
    }
}

#[component]
fn Popup() -> Element {
    let mut state = use_context::<Signal<State>>();
    let hover = use_context::<BookmarkHover>();
    let menu = super::menu::use_menu_focus();
    let ui = state.read();
    let panel = ui.panel;
    let l = ui.lang;
    let prefs = &ui.settings.ui;
    let top = prefs.sidebar_side == SidebarSide::Top;
    let active = ui.tabs.active().id;
    let split = ui.tabs.split;
    let offset = prefs.toolbar_height + if top { prefs.tab_height } else { 0 };
    let position = match panel {
        Panel::Bookmarks | Panel::BookmarksHover if !top => {
            if prefs.sidebar_side == SidebarSide::Left {
                "bottom:50px;inset-inline-start:8px;".into()
            } else {
                "bottom:50px;inset-inline-end:max(8px, calc(var(--sidebar-w) - 332px));".into()
            }
        }
        Panel::Bookmarks | Panel::BookmarksHover => {
            format!("top:{offset}px;inset-inline-start:8px;")
        }
        _ => format!(
            "top:{offset}px;inset-inline-end:min({}px, 100vw - 308px);",
            ui.toolbar_end_gap()
        ),
    };
    rsx! {
        div {class:"popup-layer",pointer_events:if panel==Panel::BookmarksHover {"none"},
            onclick:move |_|state.write().show(Panel::None),
            match panel {
                Panel::Popup(index)=> {
                    let r=ui.popup_area(index);
                    let scale=ui.window.scale_factor();
                    let x=f64::from(r.x)/scale;
                    let width=f64::from(r.w)/scale;
                    let height=f64::from(r.h)/scale+34.;
                    let name=ui.extensions.get(index).map_or("",|e|e.name.as_str());
                    rsx!{
                        div {class:"popup-wrap extension-panel",role:"dialog",aria_label:"{name}",
                            left:"{x}px",top:"{offset}px",width:"{width}px",height:"{height}px",
                            onclick:move |e|e.stop_propagation(),
                            strong {"{name}"}
                            button {class:"tool-btn",aria_label:l.t("Close"),onclick:move |_|state.write().show(Panel::None), Icon {name:"close",size:14}}
                        }
                    }
                },
                Panel::TabMenu(_,x,y)|Panel::NewTabMenu(x,y)=>rsx!{
                    div {class:"tab-menu",role:"menu",left:"clamp(4px,{x}px,100vw - 302px)",top:"clamp(4px,{y}px,100vh - 184px)",
                        onclick:move |e|e.stop_propagation(),
                        if let Panel::TabMenu(id,_,_)=panel {
                            if split.is_some() && (split==Some(id)||id==active) {
                                button {class:"tab-menu-item",role:"menuitem",onclick:move |_|state.write().unsplit(Some(id)),"{l.t(\"Remove from split\")}"}
                            }else if active!=id {
                                button {class:"tab-menu-item",role:"menuitem",onclick:move |_|state.write().split(active,id),"{l.t(\"Split with this tab\")}"}
                            }
                            if let Some(tab)=ui.tabs.all().find(|tab|tab.id==id && !internal(&tab.url) && !ui.tabs.is_disposable(id)) {
                                {
                                    let url=tab.url.clone();
                                    let bookmark=if ui.bookmarks.contains(&url){"Remove bookmark"}else{"Add page to favorites"};
                                    rsx!{
                                        button {class:"tab-menu-item",role:"menuitem",onclick:move |_|{
                                            let mut ui=state.write();
                                            ui.show(Panel::None);
                                            ui.open_address_window(&url);
                                        },"{l.t(\"Open in new window\")}"}
                                        button {class:"tab-menu-item",role:"menuitemcheckbox",aria_checked:ui.tabs.keep_awake(id),
                                            onclick:move |_|{
                                                let mut ui=state.write();
                                                ui.tabs.toggle_awake(id);
                                                ui.show(Panel::None);
                                            },if ui.tabs.keep_awake(id) {"✓ "} "{l.t(\"Keep tab awake\")}"}
                                        button {class:"tab-menu-item",role:"menuitem",onclick:move |_|{
                                            let mut ui=state.write();
                                            ui.show(Panel::None);
                                            ui.bookmark_tab(id);
                                        },"{l.t(bookmark)}"}
                                    }
                                }
                            }
                            if active!=id || ui.tabs.is_disposable(id) {
                                button {class:"tab-menu-item",role:"menuitem",onclick:move |_|state.write().act(Action::Close(id)),"{l.t(\"Close tab\")}"}
                            }
                        }else {
                            for (label,enabled,bottom) in [("New tab button at the bottom",prefs.new_tab_button_bottom,true),("Show new tab button",prefs.show_new_tab_button,false)].into_iter().skip(usize::from(top)) {
                                button {class:"tab-menu-item",role:"menuitemcheckbox",aria_checked:enabled,
                                    onclick:move |_|{
                                        let mut ui=state.write();
                                        ui.save_preferences(|s|if bottom{s.ui.new_tab_button_bottom = !enabled}else{s.ui.show_new_tab_button = !enabled});
                                        ui.show(Panel::None);
                                    },
                                    span {class:"tab-menu-check",if enabled {"✓"}} "{l.t(label)}"
                                }
                            }
                        }
                    }
                },
                Panel::Menu=>rsx! {
                    div {class:"popup-wrap",style:"{position}width:300px",onclick:move |e|e.stop_propagation(),
                        div {class:"menu",role:"menu",aria_label:l.t("Browser menu"),
                            div {class:"menu-head",img {class:"menu-avatar",src:theme::ICON.as_str(),alt:""}
                                span {class:"menu-name","Bun"}span {class:"menu-version","{l.t(\"a quiet browser\")}"}
                            }
                            for (index,(label,keys,dest,sep)) in [
                                ("New Tab","Ctrl+T",Panel::None,true),("New Window","Ctrl+N",Panel::None,false),
                                ("History","Ctrl+H",Panel::History,true),("Downloads","Ctrl+J",Panel::Downloads,false),
                                ("Extensions","",Panel::Extensions,false),("Widgets","",Panel::Settings(Section::Widgets),false),
                                ("Settings","Ctrl+,",Panel::Settings(Section::General),true),
                                ("Help & Guide","",Panel::Settings(Section::Help),false),
                                ("About Bun","",Panel::Settings(Section::About),false),
                                ("Disposable tab","",Panel::None,true),("Maximum privacy","Tor",Panel::None,false),
                                ("Exit","Alt+F4",Panel::None,true)
                            ].into_iter().enumerate(){
                                if sep {div {class:"menu-sep",role:"separator"}}
                                button {class:"menu-item",role:"menuitem",
                                    onmounted:move |e|menu.mount(index,e),
                                    onkeydown:move |e|menu.key(index,e),
                                    onclick:move |_|{
                                        let mut ui=state.write();
                                        match label {
                                            "New Tab"=>ui.shortcut(Shortcut::NewTab),"New Window"=>ui.shortcut(Shortcut::NewWindow),
                                            "Maximum privacy"=>ui.private_window(),
                                            "Disposable tab"=>ui.disposable_tab(),
                                            "Exit"=>ui.desktop.quit(&ui.window),_=>ui.show(dest)
                                        }
                                    },
                                    span {class:"menu-icon",Icon {name:label}}
                                    span {class:"menu-label","{l.t(label)}"}
                                    span {class:"menu-shortcut",dir:"ltr","{keys}"}
                                }
                            }
                        }
                    }
                },
                _=>rsx!{div {class:"popup-wrap",style:"{position}width:340px;pointer-events:auto",
                    onpointerenter:move |_|hover.cancel(),
                    onpointerleave:move |_|hover.change(state,false),
                    onpointerdown:move |_|if state.peek().panel==Panel::BookmarksHover {
                        hover.cancel();
                        state.write().show(Panel::Bookmarks);
                    },
                    onclick:move |e|e.stop_propagation(),library::Bookmarks {}}},
            }
        }
    }
}

#[component]
fn Support() -> Element {
    const USDT_NETWORK: &str = "BNB Smart Chain (BEP-20)";
    let mut state = use_context::<Signal<State>>();
    let notice = use_signal(|| None::<super::CopyNotice>);
    let copied = notice().map(|message| message.key);
    let l = state.read().lang;
    rsx! {
        div {class:"donate-page",div {class:"donate-inner",
            div {class:"support-head",
                span {class:"support-head-icon",Icon {name:"heart",size:24}}
                h2 {class:"support-title","{l.t(\"Support Bun\")}"}
            }
            p {class:"support-lead",{l.t("support.intro")}}
            div {class:"support-grid",
                for (name,ticker,icon,qr,alt,address) in [
                    ("Bitcoin","BTC","₿",theme::BTC.as_str(),"Bitcoin address QR code","bc1qa3m59rqdjmp9h9tqs0x9xvllm496qlmmkdqf6q"),
                    ("Ethereum","ETH","◆",theme::ETH.as_str(),"Ethereum address QR code","0x1c3845135961be92b7586c32751B729B5d558fa3"),
                    ("USDT","USDT","₮",theme::USDT_BEP20.as_str(),"support.usdtQr","0x14a7f48dbc93322d9CcB93B7d79d7Be079a3D2f5"),
                ] {
                    div {class:"support-card",key:"{ticker}",
                        div {class:"support-card-head",dir:"ltr",id:"coin-{ticker}",
                            span {class:"support-coin {ticker.to_lowercase()}",aria_hidden:"true","{icon}"}
                            span {class:"support-coin-name","{name}"
                                if ticker=="USDT" {
                                    span {class:"support-network","{USDT_NETWORK}"}
                                }
                            }
                            if ticker!="USDT" {span {class:"support-ticker","{ticker}"}}
                        }
                        img {class:"support-qr",src:qr,alt:l.t(alt)}
                        code {class:"support-address",dir:"ltr","{address}"}
                        button {class:"btn support-copy",class:if copied==Some(ticker) {"copied"},
                            id:"copy-{ticker}",aria_labelledby:"copy-{ticker} coin-{ticker}",
                            onclick:move |_|state.write().record(super::copy_text(address,notice,ticker,1600)),
                            if copied==Some(ticker) {"{l.t(\"Copied\")}"}else{"{l.t(\"Copy address\")}"}}
                    }
                }
            }
        }}
    }
}

#[component]
fn Welcome() -> Element {
    let mut state = use_context::<Signal<State>>();
    let l = state.read().lang;
    rsx! {
        div {class:"welcome-overlay",div {class:"welcome-card",role:"dialog",aria_modal:"true",aria_labelledby:"welcome-title",
            div {class:"welcome-hero",div {class:"welcome-glow"}img {class:"welcome-logo",src:theme::LOGO.as_str(),alt:"Bun"}}
            h1 {class:"welcome-title",id:"welcome-title",{concat!("Bun ",env!("CARGO_PKG_VERSION"))}}
            p {class:"welcome-lead",{l.t("No account required. Password sync is off by default.")}}
            div {class:"welcome-features",
                for (icon,title,body) in [
                    ("shield","Built-in Shield",if cfg!(target_os="macos") {"Cosmetic filters only"} else {"Blocks ads and trackers with bundled filter lists and your own rules."}),
                    ("Privacy & Security","Private by default",if cfg!(target_os="macos") {"WKWebView"} else {"Site permissions are denied by default."}),
                    ("Appearance","Quiet design","Zen-style sidebar, split view, soft themes and 30 languages.")]{
                    div {class:"welcome-feature",span {class:"welcome-feature-icon",Icon {name:icon}}
                        div {strong {"{l.t(title)}"} span {"{l.t(body)}"}}
                    }
                }
            }
            if cfg!(any(windows, target_os="linux")) {div {class:"vault-choice",
                strong {"{l.t(\"Password protection\")}"}
                for (mode,label) in super::passwords::MODES {
                    button {class:"btn",class:if state.read().protection==Some(mode) {"primary"},
                        "data-mode":"{mode:?}",aria_pressed:state.read().protection==Some(mode),
                        onclick:move |_|state.write().protection=Some(mode),"{l.t(label)}"}
                }
            }}
            div {class:"welcome-actions",
                button {class:"btn",onclick:move |_|state.write().show(Panel::Settings(Section::Help)),"{l.t(\"Open Help & Guide\")}"}
                button {class:"btn primary",disabled:state.read().protection.is_none(),onclick:move |_|{
                    let mut ui=state.write();
                    let panel=if ui.protection==Some(crate::vault::Mode::Disabled){Panel::None}else{Panel::Settings(Section::Privacy)};
                    ui.show(panel);
                },"{l.t(\"Get started\")}"}
            }
        }}
    }
}
