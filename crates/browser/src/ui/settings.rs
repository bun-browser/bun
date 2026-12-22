use super::{
    icons::Icon, language::LANGUAGES, library::confirm, theme, Change, Panel, Section, State,
};
use crate::{
    profile::{ImportOptions, Profile, TabImport},
    service::NativeClient,
    shield::LISTS,
    shortcuts::KEYBOARD,
};
use anyhow::{ensure, Context, Result};
use bun_automation::Action;
use bun_core::settings::{
    CustomList, DohProvider, PastelMode, SearchEngine, SidebarSide, SurfaceStyle, UiState,
    SIDEBAR_WIDTH_RANGE, TAB_HEIGHT_RANGE, TOOLBAR_HEIGHT_RANGE,
};
use dioxus::prelude::*;

mod catalog;
use catalog::{Control, Item};

#[component]
pub(super) fn SettingsPanel(section: Section) -> Element {
    let mut state = use_context::<Signal<State>>();
    let mut query = use_signal(String::new);
    let l = state.read().lang;
    let search = query();
    let current = search.trim().is_empty().then_some(section);
    let groups = catalog::groups(current, l, &search);
    let title = current.map_or("Search", Section::label);
    let mut choose = move |item| {
        query.set(String::new());
        state.write().panel = Panel::Settings(item);
    };
    rsx! {
        div {class:"settings-overlay",onclick:move |_|state.write().show(Panel::None),
            div {class:"settings-window",role:"dialog",aria_modal:"true",aria_label:l.t("Settings"),onclick:move |e|e.stop_propagation(),
                onkeydown:move |e|if e.key()==Key::Escape && !query.peek().is_empty(){
                    e.prevent_default();
                    e.stop_propagation();
                    query.set(String::new());
                },
                div {class:"settings-panel",
                    aside {class:"set-nav",
                        div {class:"set-search",Icon{name:"search",size:15}
                            input {class:"set-search-input",placeholder:l.t("Search settings"),aria_label:l.t("Search settings"),spellcheck:"false",autocomplete:"off",
                                value:"{query}",oninput:move |e|query.set(e.value()),onmounted:move |e|super::menu::focus(e.data())}
                            if current.is_none(){button {class:"set-search-clear",aria_label:l.t("Clear search"),onclick:move |_|query.set(String::new()),"×"}}
                        }
                        nav {class:"set-nav-list",aria_label:l.t("Settings sections"),
                            for item in Section::ALL {
                                if item==Section::Privacy{div {class:"set-nav-sep",role:"presentation"}}
                                button {class:"set-nav-item",class:if current==Some(item) {"active"},aria_current:(current==Some(item)).then_some("page"),
                                    onclick:move |_|choose(item),
                                    Icon {name:item.label(),size:17}span {"{l.t(item.label())}"}
                                }
                            }
                        }
                    }
                    section {class:"set-content",
                        button {class:"panel-close set-close",aria_label:l.t("Close settings"),title:l.t("Close (Esc)"),
                            onclick:move |_|state.write().show(Panel::None),Icon{name:"close",size:14}}
                        div {class:"set-scroll",key:"{current:?}",
                            div {class:"set-inner",
                                h2 {class:"set-title","{l.t(title)}"}
                                if current==Some(Section::Transfer) {Transfer {}}
                                else if current==Some(Section::Help) {Help {}}
                                else if current==Some(Section::About) {About {}}
                                else if groups.is_empty(){
                                    p {class:"set-empty",{l.t("No settings match “{query}”.").replace("{query}",search.trim())}}
                                }
                                for group in groups {
                                    Fragment {key:"{group.section:?}:{group.heading}",
                                        h3 {class:"set-group","{l.t(group.heading)}"}
                                        div {class:"set-card",
                                            for item in group.items {Setting {key:"{item.label}",item,choose}}
                                        }
                                    }
                                }
                                if current==Some(Section::Privacy) {PrivacySummary {}}
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn Caption(label: &'static str, hint: &'static str) -> Element {
    let l = use_context::<Signal<State>>().read().lang;
    rsx! {
        div {class:"set-row-text",span {class:"set-row-label","{l.t(label)}"}
            if !hint.is_empty(){span {class:"set-row-hint","{l.t(hint)}"}}
        }
    }
}

#[component]
fn Row(
    label: &'static str,
    #[props(default = "")] hint: &'static str,
    children: Element,
) -> Element {
    rsx! {div {class:"set-row",
        Caption {label,hint}
        div {class:"set-row-control",{children}}
    }}
}

#[component]
fn Toggle(
    label: &'static str,
    #[props(default = "")] hint: &'static str,
    on: bool,
    change: EventHandler<bool>,
) -> Element {
    let l = use_context::<Signal<State>>().read().lang;
    rsx! {Row {label,hint,
        button {class:"toggle",class:if on {"on"},role:"switch",aria_label:l.t(label),aria_checked:on,onclick:move |_|change.call(!on),span {class:"toggle-knob"}}
    }}
}

#[component]
fn Setting(item: Item, choose: EventHandler<Section>) -> Element {
    use Control::*;
    let mut state = use_context::<Signal<State>>();
    let ui = state.read();
    let l = ui.lang;
    let prefs = &ui.settings;
    let Item {
        label,
        hint,
        control,
        ..
    } = item;
    let toggle = |on: bool, change: fn(&mut bun_core::settings::Settings, bool)| {
        rsx! {Toggle {label,hint,on,change:move |v|state.write().save_preferences(|p|change(p,v))}}
    };
    let slider = |value: u16, (min, max): (u16, u16), step: u16, change: fn(&mut UiState, u16)| {
        rsx! {Row {label,hint,
            input {class:"set-range",r#type:"range",min:"{min}",max:"{max}",step:"{step}",value:"{value}",aria_label:l.t(label),
                oninput:move |e|if let Ok(v)=e.value().parse(){state.write().save_preferences(|p|change(&mut p.ui,v));}}
            b {class:"set-value","{value}px"}
        }}
    };
    match control {
        Locale => rsx! {LocalePicker {item}},
        Engine => rsx! {EnginePicker {item}},
        Theme => rsx! {ThemePicker {item}},
        Layout => rsx! {LayoutPicker {item}},
        Widget => rsx! {ShieldWidget {}},
        Lists => rsx! {FilterLists {item}},
        Network => rsx! {NetworkSettings {item}},
        Width => slider(prefs.ui.sidebar_width, SIDEBAR_WIDTH_RANGE, 2, |p, v| {
            p.sidebar_width = v
        }),
        ToolbarHeight => slider(prefs.ui.toolbar_height, TOOLBAR_HEIGHT_RANGE, 1, |p, v| {
            p.toolbar_height = v
        }),
        TabHeight => slider(prefs.ui.tab_height, TAB_HEIGHT_RANGE, 1, |p, v| {
            p.tab_height = v
        }),
        NewTabButton => toggle(prefs.ui.show_new_tab_button, |p, v| {
            p.ui.show_new_tab_button = v
        }),
        NewTabBottom => toggle(prefs.ui.new_tab_button_bottom, |p, v| {
            p.ui.new_tab_button_bottom = v
        }),
        AlwaysClose => toggle(prefs.ui.always_show_tab_close, |p, v| {
            p.ui.always_show_tab_close = v
        }),
        Support => toggle(prefs.ui.show_support_button, |p, v| {
            p.ui.show_support_button = v
        }),
        Pin => toggle(prefs.ui.sidebar_shield_widget, |p, v| {
            p.ui.sidebar_shield_widget = v
        }),
        Shield => toggle(prefs.adblock_enabled, |p, v| p.adblock_enabled = v),
        Cookies => toggle(prefs.block_third_party_cookies, |p, v| {
            p.block_third_party_cookies = v
        }),
        Signals => toggle(prefs.send_dnt, |p, v| p.send_dnt = v),
        Reset => {
            rsx! {Row {label,hint,button {class:"btn",onclick:move |_|state.write().save_preferences(|p|p.ui=UiState::default()),"{l.t(\"Reset to defaults\")}"} }}
        }
        Permissions => {
            rsx! {Row {label,hint,span {class:"set-status",if cfg!(target_os="macos") {"WKWebView"}else{"{l.t(\"Deny by default\")}"}}}}
        }
        WebRtc => {
            rsx! {Row {label,hint,span {class:"set-status",if cfg!(windows) {"UDP · proxy"}else {"WebRTC · {l.t(\"Disabled\")}"}}}}
        }
        Filters => rsx! {Row {label,hint,span {class:"set-status",
            if cfg!(target_os="macos") {"{l.t(\"Cosmetic filters only\")}"}
            else if !prefs.adblock_enabled {"{l.t(\"Disabled\")}"}
            else { {format!("{} / {}", LISTS.iter().filter(|(file,_)| !prefs.disabled_lists.iter().any(|d| d==file)).count(), LISTS.len())} }
        }}},
        Ephemeral => rsx! {Row {label,hint,button {class:"btn",onclick:move |_|{
            let result=std::env::current_exe().and_then(|exe|std::process::Command::new(exe).arg("--ephemeral").spawn());
            if let Err(e)=result{state.write().error=e.to_string();}
        },"{l.t(\"New Window\")}"} }},
        Shortcut(keys) => rsx! {Keys {label,keys}},
        Version => rsx! {Row {label,span {{env!("CARGO_PKG_VERSION")}}}},
        Link(target) => rsx! {Row {label,hint,
            button {class:"btn",onclick:move |_|choose.call(target),"{l.t(target.label())}"}
        }},
    }
}

#[component]
fn LocalePicker(item: Item) -> Element {
    let mut state = use_context::<Signal<State>>();
    let ui = state.read();
    let l = ui.lang;
    let name = LANGUAGES
        .iter()
        .find(|(tag, _)| *tag == l.code())
        .map_or("English", |(_, name)| *name);
    rsx! {
        div {class:"language-picker",
            Caption {label:item.label,hint:item.hint}
            div {class:"language-line",
            select {class:"transfer-input language-select",aria_label:l.t("Language"),value:"{ui.settings.language}",
                onchange:move |e|state.write().save_preferences(|p|p.language=e.value()),
                option {value:"system","{l.t(\"System default\")}"}
                for &(tag,name) in LANGUAGES {option {value:tag,lang:tag,"{name}"}}
            }
            span {class:"language-current","{name}"}
        }}
    }
}

#[component]
fn EnginePicker(item: Item) -> Element {
    let mut state = use_context::<Signal<State>>();
    let ui = state.read();
    let l = ui.lang;
    rsx! {div {class:"search-picker",
        Caption {label:item.label,hint:item.hint}
        div {class:"engine-grid",role:"radiogroup",aria_label:l.t(item.label),
            for (engine,letter,domain,description) in [
                (SearchEngine::Google,"G","google.com","The most widely used search engine"),
                (SearchEngine::DuckDuckGo,"D","duckduckgo.com","Private search without personal tracking"),
                (SearchEngine::Startpage,"S","startpage.com","Google results, privately"),
                (SearchEngine::Swisscows,"S","swisscows.com","Swiss private search, family friendly"),
                (SearchEngine::Perplexity,"P","perplexity.ai","AI answer engine with sources"),
                (SearchEngine::YahooJapan,"Y","search.yahoo.co.jp","Japanese web search portal")
            ]{
                button {class:"engine-card",class:if ui.settings.search_engine==engine {"active"},
                    role:"radio",aria_checked:ui.settings.search_engine==engine,onclick:move |_|state.write().save_preferences(|p|p.search_engine=engine),
                    span {class:"engine-badge",aria_hidden:"true","{letter}"}
                    span {class:"engine-text",span {class:"engine-name","{engine.name()}"}span {class:"engine-hint","{l.t(description)}"}span {class:"engine-site","{domain}"}}
                    span {class:"engine-radio",aria_hidden:"true"}
                }
            }
        }
    }}
}

#[component]
fn ThemePicker(item: Item) -> Element {
    let mut state = use_context::<Signal<State>>();
    let ui = state.read();
    let prefs = &ui.settings.ui;
    let l = ui.lang;
    rsx! {
        div {class:"theme-picker",
            Caption {label:item.label,hint:item.hint}
            div {class:"theme-line",span {class:"theme-caption","{l.t(\"Accent color\")}"}
                div {class:"swatches",role:"group",aria_label:l.t("Accent color"),
                    for color in theme::PRESETS {
                        button {class:"swatch",class:if prefs.accent_color==color {"active"},style:"--swatch:{color}",
                            aria_label:l.t("Accent {color}").replace("{color}",color),aria_pressed:prefs.accent_color==color,
                            onclick:move |_|state.write().save_preferences(|s|s.ui.accent_color=color.into())}
                    }
                    label {class:"swatch swatch-custom",style:"--swatch:{prefs.accent_color}",
                        span {class:"swatch-plus","+"}
                        input {r#type:"color",aria_label:l.t("Accent color"),value:"{prefs.accent_color}",onchange:move |e|state.write().save_preferences(|s|s.ui.accent_color=e.value())}
                    }
                    code {class:"theme-hex","{prefs.accent_color}"}
                }
            }
            div {class:"theme-line",span {class:"theme-caption","{l.t(\"Surface finish\")}"}
            div {class:"finish-cards",role:"radiogroup",aria_label:l.t("Surface finish"),
                for (finish,label) in [(SurfaceStyle::Matte,"Matte"),(SurfaceStyle::Glass,"Glass"),(SurfaceStyle::Pastel,"Pastel"),(SurfaceStyle::Ribbed,"Ribbed")]{
                    button {class:"finish-card",class:if prefs.surface_style==finish {"active"},role:"radio",aria_checked:prefs.surface_style==finish,
                        onclick:move |_|state.write().save_preferences(|s|s.ui.surface_style=finish),
                        span {class:"finish-thumb {theme::surface(finish)}"}span {class:"finish-label","{l.t(label)}"}
                    }
                }
            }}
            if prefs.surface_style==SurfaceStyle::Pastel{
                div {class:"theme-line",span {class:"theme-caption","{l.t(\"Pastel base\")}"}
                div {class:"segmented theme-seg",role:"group",aria_label:l.t("Pastel base"),for (mode,label) in [(PastelMode::Light,"Light"),(PastelMode::Dark,"Dark")]{
                    button {class:if prefs.pastel_mode==mode {"active"},aria_pressed:prefs.pastel_mode==mode,onclick:move |_|state.write().save_preferences(|s|s.ui.pastel_mode=mode),"{l.t(label)}"}
                }}}
            }
        }
    }
}

#[component]
fn LayoutPicker(item: Item) -> Element {
    let mut state = use_context::<Signal<State>>();
    let ui = state.read();
    let prefs = &ui.settings.ui;
    let l = ui.lang;
    rsx! {
            div {class:"layout-picker",Caption {label:item.label,hint:item.hint}
                div {class:"layout-cards",role:"radiogroup",aria_label:l.t(item.label),
                    for (side,label,style) in [(SidebarSide::Top,"Top tabs","top"),(SidebarSide::Left,"Sidebar left","left"),(SidebarSide::Right,"Sidebar right","right")]{
                        button {class:"layout-card",class:if prefs.sidebar_side==side {"active"},role:"radio",aria_checked:prefs.sidebar_side==side,
                            onclick:move |_|state.write().save_preferences(|s|s.ui.sidebar_side=side),
                            span {class:"layout-thumb {style}",
                                span {class:"lt-side",span {class:"lt-pill on"}span {class:"lt-pill"}span {class:"lt-pill short"}}
                                span {class:"lt-tool"}
                            }
                            span {class:"layout-card-label","{l.t(label)}"}
                        }
                    }
                }
            }
    }
}

#[component]
fn ShieldWidget() -> Element {
    let mut state = use_context::<Signal<State>>();
    let ui = state.read();
    let l = ui.lang;
    let enabled = ui.settings.adblock_enabled;
    let active = ui.shield_on();
    rsx! {
            div {class:"shield-widget",class:if !active {"off"},
                div {class:"shield-widget-head",span {class:"widget-icon",Icon {name:"shield",size:17}}
                    div {class:"shield-widget-text",span {class:"set-row-label","{l.t(\"Shield\")}"}span {class:"set-row-hint",
                        if enabled {{ui.shield_status()}}else{"{l.t(\"Shield is paused everywhere\")}"}
                    }}
                    span {class:"pill",class:if active {"ok"},
                        {l.t(if !enabled {"paused everywhere"}else if active {"active"}else{"paused here"})}
                    }
                }
                div {class:"widget-actions",
                    button {class:"btn",disabled:crate::tabs::internal(&ui.tabs.active().url),onclick:move |_|state.write().toggle_shield(),
                        if active {"{l.t(\"Pause on this site\")}"} else {"{l.t(\"Enable on this site\")}"}
                    }
                    button {class:"btn",onclick:move |_|state.write().save_preferences(|s|s.adblock_enabled = !s.adblock_enabled),
                        if enabled {"{l.t(\"Pause everywhere\")}"}else {"{l.t(\"Enable everywhere\")}"}
                    }
                    button {class:"btn",title:l.t("Pick an element on the page to hide it (adds a rule to My filters)"),
                        onclick:move |_|state.write().pick_element(),"{l.t(\"Block element…\")}"}
                }
            }
    }
}

async fn load_list(client: &NativeClient, url: &str) -> Result<String> {
    ensure!(url.starts_with("https://"), "use an HTTPS filter list");
    let data = client.fetch(url, 8 * 1024 * 1024).await?;
    let text = String::from_utf8(data)?;
    ensure!(
        !text.trim().is_empty() && !text.trim_start().starts_with('<'),
        "expected a text filter list"
    );
    Ok(text)
}

async fn add_list(mut state: Signal<State>, url: String) -> Result<()> {
    let proxy = state.read().desktop.route.port();
    let lists = state.read().settings.custom_lists.clone();
    ensure!(
        lists.len() < 16 && !lists.iter().any(|list| list.url == url),
        "duplicate list or list limit reached"
    );
    let text = load_list(&NativeClient::routed(proxy)?, &url).await?;
    let mut ui = state.write();
    ensure!(
        ui.settings.custom_lists.len() < 16,
        "at most 16 custom lists"
    );
    ui.desktop.db.put(&format!("list:{url}"), &text)?;
    ui.save_preferences(|s| {
        s.custom_lists.retain(|v| v.url != url);
        s.custom_lists.push(CustomList { url, enabled: true });
    });
    Ok(())
}

async fn refresh_lists(state: Signal<State>) -> Result<()> {
    let desktop = state.read().desktop.clone();
    let lists = state.read().settings.custom_lists.clone();
    let client = NativeClient::routed(desktop.route.port())?;
    let mut cached = Vec::new();
    for list in lists.iter().filter(|l| l.enabled).take(16) {
        cached.push((&list.url, load_list(&client, &list.url).await?));
    }
    let ui = state.read();
    ensure!(
        lists == ui.settings.custom_lists,
        "filter selection changed"
    );
    for (url, content) in cached {
        desktop.db.put(&format!("list:{url}"), &content)?;
    }
    desktop
        .pages
        .policy
        .update(&ui.settings, desktop.db.extra_lists(&ui.settings)?, true);
    Ok(())
}

#[component]
fn NetworkSettings(item: Item) -> Element {
    let mut state = use_context::<Signal<State>>();
    let ui = state.read();
    let l = ui.lang;
    let prefs = &ui.settings;
    let mut endpoint = use_signal(|| prefs.network.doh_url.clone());
    let mut editing = use_signal(|| false);
    let mut invalid = use_signal(|| false);
    let custom = editing() || prefs.network.doh_provider == DohProvider::Custom;
    let mut commit = move || {
        let value = bun_core::settings::normalize_doh_url(&endpoint());
        if bun_automation::web_url(&value).is_err() {
            invalid.set(true);
            return;
        }
        state.write().save_preferences(|p| {
            p.network.doh_url = value;
            p.network.doh_provider = DohProvider::Custom;
        });
        editing.set(false);
        invalid.set(false);
    };
    let active = &ui.desktop.route.settings;
    let tor_hint = if std::env::var_os("BUN_TOR_DIR").is_some() {
        "Tor Expert Bundle · BUN_TOR_DIR"
    } else {
        "Requires a local Tor SOCKS service at 127.0.0.1:9050"
    };
    let mut bootstrap = use_signal(|| {
        ui.desktop
            .route
            .tor_status
            .as_ref()
            .map(|s| s.borrow().clone())
    });
    use_hook(move || {
        if let Some(mut updates) = state.peek().desktop.route.tor_status.clone() {
            spawn(async move {
                while updates.changed().await.is_ok() {
                    bootstrap.set(Some(updates.borrow_and_update().clone()));
                }
            });
        }
    });
    let (status_class, route) = match bootstrap() {
        Some(Ok(100)) => ("ok", "Tor · 100%".to_owned()),
        Some(Ok(n)) => (
            "warn",
            l.t("Connecting to the Tor network… {progress}%")
                .replace("{progress}", &n.to_string()),
        ),
        Some(Err(error)) => (
            "bad",
            l.t("Tor error: {detail}").replace("{detail}", &error),
        ),
        None if active.tor_enabled => ("", "SOCKS5 · 127.0.0.1:9050".to_owned()),
        None if active.doh_enabled => ("", format!("DoH · {}", active.doh_provider.id())),
        None => ("", l.t("System DNS (no DoH)").to_owned()),
    };
    let restart = prefs.network != *active;
    #[cfg(windows)]
    let restart = restart || ui.desktop.pages.restrict_cookies != prefs.block_third_party_cookies;
    rsx! {div {class:"network-card",
        div {class:"network-head",
            Caption {label:item.label,hint:item.hint}
            button {class:"toggle",class:if prefs.network.doh_enabled {"on"},role:"switch",
                aria_label:l.t(item.label),aria_checked:prefs.network.doh_enabled,
                onclick:move |_|state.write().save_preferences(|p|{
                    p.network.doh_enabled = !p.network.doh_enabled;
                    if p.network.doh_enabled {p.network.tor_enabled=false;}
                }),span {class:"toggle-knob"}
            }
        }
        div {class:"network-grid",
            label {class:"network-field",
                span {class:"network-caption","{l.t(\"DNS-over-HTTPS provider\")}"}
                select {class:"transfer-input network-select",aria_label:l.t("DNS-over-HTTPS provider"),
                    value:if custom {"custom"}else{prefs.network.doh_provider.id()},disabled:!prefs.network.doh_enabled,
                    onchange:move |e|{
                        let provider=match e.value().as_str(){
                            "cloudflare"=>DohProvider::Cloudflare,"google"=>DohProvider::Google,"custom"=>DohProvider::Custom,_=>DohProvider::Quad9
                        };
                        invalid.set(false);
                        let draft = provider==DohProvider::Custom && state.read().settings.network.doh_url.is_empty();
                        editing.set(draft);
                        if !draft {state.write().save_preferences(|p|p.network.doh_provider=provider);}
                    },
                    option {value:"quad9","Quad9"}option {value:"cloudflare","Cloudflare"}option {value:"google","Google"}
                    option {value:"custom","{l.t(\"Custom URL\")}"}
                }
            }
            if prefs.network.doh_enabled && custom {
                label {class:"network-field network-field-wide",
                    span {class:"network-caption","{l.t(\"Custom DoH URL\")}"}
                    input {class:"transfer-input",r#type:"url","data-doh-url":"true",dir:"ltr",spellcheck:"false",autocomplete:"off",
                        aria_label:l.t("Custom DoH URL"),value:"{endpoint}",placeholder:"https://dns.example/dns-query",
                        oninput:move |e|endpoint.set(e.value()),onblur:move |_|commit(),
                        onkeydown:move |e|if e.key()==Key::Enter{e.prevent_default();commit();}}
                }
            }
        }
        if prefs.network.doh_enabled {
            label {class:"transfer-check network-strict",
                input {r#type:"checkbox",checked:prefs.network.doh_strict,onchange:move |e|state.write().save_preferences(|p|p.network.doh_strict=e.checked())}
                "{l.t(\"Strict mode (never fall back to system DNS)\")}"
            }
            if custom && invalid() {span {class:"network-error",role:"alert",{l.t("Enter a valid https:// DoH URL")}}}
        }
        div {class:"network-status {status_class}",class:if prefs.network!=*active {"warn"},role:"status",
            span {class:"network-dot",aria_hidden:"true"}
            "{route}"
        }
        div {class:"tor-row",
            Caption {label:"Tor · SOCKS5",hint:tor_hint}
            button {class:"toggle",class:if prefs.network.tor_enabled {"on"},role:"switch",aria_label:"Tor · SOCKS5",
                aria_checked:prefs.network.tor_enabled,onclick:move |_|state.write().save_preferences(|p|{
                    p.network.tor_enabled = !p.network.tor_enabled;
                    if p.network.tor_enabled {p.network.doh_enabled=false;}
                }),span {class:"toggle-knob"}
            }
        }
        if restart {div {class:"network-status warn",role:"status","{l.t(\"Restart Bun to apply network settings.\")}"}}
    }}
}

#[component]
fn FilterLists(item: Item) -> Element {
    let mut state = use_context::<Signal<State>>();
    let ui = state.read();
    let l = ui.lang;
    let prefs = &ui.settings;
    let mut filters = use_signal(|| prefs.custom_filters.clone());
    let mut url = use_signal(String::new);
    let mut refreshing = use_signal(|| false);
    let mut add = move || {
        let value = url.peek().trim().to_owned();
        if value.is_empty() || refreshing() {
            return;
        }
        refreshing.set(true);
        spawn(async move {
            match add_list(state, value).await {
                Ok(()) => url.set(String::new()),
                Err(e) => state.write().error = e.to_string(),
            }
            refreshing.set(false);
        });
    };
    rsx! {
            div {class:"shield-config",
                Caption {label:item.label,hint:item.hint}
                span {class:"shield-section-title","{l.t(\"Filter lists\")}"}
                div {class:"shield-lists",
                    for &(file,title) in LISTS{
                        label {class:"shield-list-row",
                            input {r#type:"checkbox",checked:!prefs.disabled_lists.iter().any(|d|d==file),onchange:move |e|state.write().save_preferences(|s|{
                                s.disabled_lists.retain(|name|name!=file);
                                if !e.checked(){s.disabled_lists.push(file.into());}
                            })}
                            span {class:"shield-list-title","{title}"}
                        }
                    }
                    for (i,item) in prefs.custom_lists.iter().enumerate(){
                        div {class:"shield-list-row",
                            input {r#type:"checkbox",aria_label:"{item.url}",checked:item.enabled,onchange:move |e|state.write().save_preferences(|s|if let Some(row)=s.custom_lists.get_mut(i){row.enabled=e.checked();})}
                            span {class:"shield-list-url","{item.url}"}
                            button {class:"lib-btn",onclick:move |_|state.write().save_preferences(|s|{if i<s.custom_lists.len(){s.custom_lists.remove(i);}}),"{l.t(\"Delete\")}"}
                        }
                    }
                }
                div {class:"shield-add-row",
                    input {class:"transfer-input shield-url-input",r#type:"url",value:"{url}",placeholder:"https://example.com/filters.txt",
                        disabled:refreshing(),spellcheck:"false",autocomplete:"off",aria_label:l.t("Custom list URL"),
                        oninput:move |e|url.set(e.value()),onkeydown:move |e|if e.key()==Key::Enter {e.prevent_default();add();}}
                    button {class:"btn",disabled:refreshing()||url.read().trim().is_empty(),onclick:move |_|add(),"{l.t(\"Add list\")}"}
                    button {class:"btn",disabled:refreshing()||!prefs.custom_lists.iter().any(|i|i.enabled),onclick:move |_|async move{
                        refreshing.set(true);
                        let result=refresh_lists(state).await;
                        state.write().record(result);
                        refreshing.set(false);
                    },"{l.t(\"Refresh lists\")}"}
                }
                span {class:"shield-section-title","{l.t(\"My filters\")}"}
                textarea {class:"shield-textarea",aria_label:l.t("My filters"),value:"{filters}",dir:"ltr",spellcheck:"false",oninput:move |e|filters.set(e.value())}
                div {class:"shield-picker-row",
                    button {class:"btn primary",onclick:move |_|state.write().save_preferences(|s|s.custom_filters=filters()),"{l.t(\"Save rules\")}"}
                    button {class:"btn",onclick:move |_|state.write().pick_element(),"{l.t(\"Block element\")}"}
                }
            }
    }
}

#[component]
fn PrivacySummary() -> Element {
    let state = use_context::<Signal<State>>();
    let ui = state.read();
    let l = ui.lang;
    rsx! {
        h3 {class:"set-group","{l.t(\"privacy.summaryTitle\")}"}
        div {class:"set-card privacy-card",
            if ui.desktop.ephemeral {p {class:"privacy-ephemeral",role:"status","{l.t(\"Ephemeral profile — changes are discarded when Bun closes\")}"}}
            p {class:"privacy-lead","{l.t(\"privacy.summaryLead\")}"}
            div {class:"privacy-cols",
                div {h4 {"{l.t(\"What Bun does\")}"}ul {
                    if cfg!(target_os="macos") {
                        li {"{l.t(\"Cosmetic filters only\")}"}
                    }else{
                        if ui.settings.adblock_enabled {li {"{l.t(\"Shield blocks ads and trackers using bundled filter lists and your own rules.\")}"}}
                        if ui.settings.send_dnt {li {"{l.t(\"Send tracking opt-out signals\")} · DNT · Sec-GPC"}}
                        li {"{l.t(\"Camera, microphone, geolocation and notification requests are denied by default.\")}"}
                    }
                }}
                div {h4 {"{l.t(\"What Bun does not do\")}"}ul {
                    li {"{l.t(\"No account, no telemetry, no crash reports and no cloud sync.\")}"}
                    li {{l.t("No remote favicons: bookmark icons are fetched once and cached locally.")}}
                    li {"{l.t(\"Bun never uploads your history, bookmarks, downloads or filter rules anywhere.\")}"}
                }}
            }
            p {class:"privacy-limit",{l.t("DNS-over-HTTPS is handled by Bun's local router (Quad9 by default). It protects DNS queries but does not hide your IP address.")}}
        }
    }
}

#[component]
fn Keys(label: &'static str, keys: &'static str) -> Element {
    rsx! {Row {label,div {class:"keys",dir:"ltr",for key in keys.split_whitespace(){kbd {class:"key","{key}"}}}}}
}

#[component]
fn Shortcuts() -> Element {
    rsx! {div {class:"set-card",
        for &(label,keys) in KEYBOARD {Keys {label,keys}}
    }}
}

#[component]
fn Help() -> Element {
    let mut state = use_context::<Signal<State>>();
    let l = state.read().lang;
    let mut open = use_signal(|| "gettingStarted");
    let sections = [
        ("gettingStarted", 2),
        ("tabs", 3),
        ("window", 0),
        ("shield", 1),
        ("privacy", 0),
        ("library", 2),
        ("extensions", 0),
        ("transfer", 0),
        ("search", 0),
        ("appearance", 2),
        ("support", 1),
        ("language", 1),
        ("shortcuts", 0),
        ("faq", 0),
        ("report", 1),
    ];
    let section = open();
    let paragraphs = sections
        .iter()
        .find(|row| row.0 == section)
        .map_or(0, |row| row.1);
    rsx! {
        p {class:"help-intro","{l.t(\"docs.intro\")}"}
        div {class:"help-index",
            for (name,_) in sections{
                button {class:"help-chip",aria_pressed:section==name,onclick:move |_|open.set(name),{l.t(&format!("docs.{name}.title")).to_owned()}}
            }
        }
        div {class:"set-card help-card",
            h4 {{l.t(&format!("docs.{section}.title")).to_owned()}}
            for n in 1..=paragraphs {p {{l.t(&format!("docs.{section}.p{n}")).to_owned()}}}
            if section=="window" {
                p {"{l.t(\"Maximize\")} · {l.t(\"Restore\")}"}
                p {"F11 · {l.t(\"Fullscreen\")} · Esc"}
            }
            if section=="privacy" {
                p {{l.t("Bun is a quiet, fast browser with privacy on by default: no account, no telemetry and no cloud sync.")}}
                p {"{l.t(\"docs.privacy.p2\")}"}
                p {"{l.t(\"DNS-over-HTTPS is handled by Bun's local router (Quad9 by default). It protects DNS queries but does not hide your IP address.\")}"}
                if std::env::var_os("BUN_TOR_DIR").is_some() {
                    p {"Tor Expert Bundle · BUN_TOR_DIR"}
                }else{p {"Tor · "{l.t("Requires a local Tor SOCKS service at 127.0.0.1:9050")}}}
                p {"{l.t(\"Restart Bun to apply network settings.\")}"}
            }
            if section=="extensions" {
                p {"{l.t(\"Load unpacked…\")} · CRX3 / ZIP · Manifest V2 / V3 · JS + CSS content scripts · popup"}
                p {"{l.t(\"docs.extensions.p2\")}"}
                p {"{l.t(\"docs.extensions.p3\")}"}
            }
            if section=="transfer" {
                p {"{l.t(\"Settings key\")} · {l.t(\"Apply settings, layout and Shield\")} · {l.t(\"Open tabs from the key\")} · {l.t(\"Replace bookmarks with the key's bookmarks\")}"}
                p {"{l.t(\"Full snapshot\")} · {l.t(\"History\")} · {l.t(\"Downloads\")} · {l.t(\"Cookies from a loaded page\")} · {l.t(\"Password\")}"}
                p {"{l.t(\"Full snapshots are disabled in ephemeral mode\")}"}
            }
            if section=="search" {
                p {"{l.t(\"Settings\")} → {l.t(\"General\")} → {l.t(\"Search engine\")}"}
                p {"Google · DuckDuckGo · Startpage · Swisscows · Perplexity · Yahoo! JAPAN"}
            }
            if section=="shortcuts" {Shortcuts {}}
            if section=="faq" {
                h4 {"{l.t(\"docs.faq.q1\")}"} p {"{l.t(\"docs.faq.a1\")}"}
                h4 {"{l.t(\"docs.faq.q2\")}"} p {"{l.t(\"docs.faq.a2\")}"}
                h4 {"{l.t(\"docs.faq.q3\")}"}p {"{l.t(\"Settings\")} → {l.t(\"About\")} → {l.t(\"Open profile folder\")} · bun.sqlite3"}
                h4 {"{l.t(\"docs.faq.q4\")}"}p {"{l.t(\"Settings\")} → {l.t(\"Appearance\")} → {l.t(\"Restore default layout\")} → {l.t(\"Reset to defaults\")}"}
                h4 {"{l.t(\"docs.faq.q5\")}"}p {"{l.t(\"docs.extensions.p2\")}"}
            }
        }
        button {class:"btn",onclick:move |_|state.write().act(Action::NewTab(Some("https://github.com/bun-browser/bun/issues".into()))),"{l.t(\"docs.report.title\")}"}
    }
}

#[component]
fn About() -> Element {
    let mut state = use_context::<Signal<State>>();
    let ui = state.read();
    let l = ui.lang;
    let version = env!("CARGO_PKG_VERSION");
    let engine = if cfg!(windows) {
        "WebView2"
    } else if cfg!(target_os = "linux") {
        "WebKitGTK"
    } else {
        "WKWebView"
    };
    let runtime = use_hook(|| wry::webview_version().unwrap_or_default());
    let engine = format!("{engine} {runtime}");
    let origin = ui.desktop.service.origin();
    let mut licenses = use_signal(|| false);
    let mut status = use_signal(String::new);
    let diagnostics = format!(
        "Bun {version} · {engine} · {} {}\n{}\n{}",
        std::env::consts::OS,
        std::env::consts::ARCH,
        ui.desktop.db.root.display(),
        ui.extensions
            .iter()
            .map(|e| e.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    );
    rsx! {
        div {class:"about-hero",
            div {class:"about-logo",img {src:theme::LOGO.as_str(),alt:"Bun"}}
            div {class:"about-hero-text",h3 {"Bun"}p {"{l.t(\"a quiet browser\")}"}span {class:"about-version","{version} · {engine} · Rust"}}
        }
        div {class:"set-card",
            Row {label:"Version",span {"{version}"}}
            super::updates::Updates {}
            Row {label:"Local service",span {dir:"ltr","{origin}"}}
            Row {label:"MCP",span {class:"set-status",if ui.desktop.automated {"{l.t(\"Enabled\")}"}else{"{l.t(\"Disabled\")}"}}}
        }
        div {class:"about-actions",
            button {class:"btn",onclick:move |_|{
                if confirm(l.t("Default browser"),l.t("Set Bun as your default browser?")){state.write().record(crate::registration::register(true));}
            },"{l.t(\"Default browser\")}"}
            button {class:"btn",onclick:move |_|{
                let mut ui=state.write();let result=open::that(&ui.desktop.db.root);ui.record(result.map_err(Into::into));
            },"{l.t(\"Open profile folder\")}"}
            button {class:"btn",onclick:move |_|{
                let mut ui=state.write();
                let path=ui.desktop.db.root.join("logs");
                let result=std::fs::create_dir_all(&path).and_then(|_|open::that(path));
                ui.record(result.map_err(Into::into));
            },"{l.t(\"Open logs folder\")}"}
            button {class:"btn",onclick:move |_|match arboard::Clipboard::new().and_then(|mut c|c.set_text(diagnostics.clone())){
                Ok(())=>status.set(l.t("Copied").into()),Err(e)=>state.write().error=e.to_string()
            },"{l.t(\"Copy diagnostics\")}"}
            button {class:"btn",onclick:move |_|licenses.toggle(),"{l.t(\"Open-source licenses\")}"}
            button {class:"btn",onclick:move |_|state.write().support(),"{l.t(\"Support Bun\")}"}
        }
        p {role:"status","{status}"}
        if licenses(){pre {white_space:"pre-wrap",user_select:"text",{include_str!("../../../../LICENSES.txt")}}}
    }
}

#[component]
fn Transfer() -> Element {
    let mut state = use_context::<Signal<State>>();
    let ui = state.read();
    let l = ui.lang;
    let mut secret = use_signal(String::new);
    let mut status = use_signal(String::new);
    let mut busy = use_signal(|| false);
    let mut preview = use_signal(|| None::<KeyPreview>);
    let mut options = use_signal(|| ImportOptions {
        tabs: TabImport::Append,
        ..ImportOptions::ALL
    });
    let selected = options();
    rsx! {
        if !status.read().is_empty(){div {class:"transfer-banner",role:"status","{status}"}}
        for (full,label,export,import) in [(false,"Settings key","Export key…","Import key…"),(true,"Full snapshot","Export snapshot…","Import snapshot…")]{
            h3 {class:"set-group","{l.t(label)}"}
            div {class:"set-card transfer-block",
                p {class:"set-row-hint","{l.t(\"Settings\")} · {l.t(\"Tabs\")} · {l.t(\"Bookmarks\")}"
                    if full {" · {l.t(\"History\")} · {l.t(\"Downloads\")} · {l.t(\"Cookies from a loaded page\")}" }}
                if full {
                    input {class:"transfer-input",r#type:"password",autocomplete:"new-password",value:"{secret}",
                        aria_label:l.t("Password"),placeholder:l.t("Password"),oninput:move |e|secret.set(e.value())}
                    if ui.desktop.ephemeral {span {class:"transfer-note","{l.t(\"Full snapshots are disabled in ephemeral mode\")}"}}
                    else if secret.read().is_empty(){span {class:"transfer-note","{l.t(\"Enter the snapshot password.\")}"}}
                }else if let Some(key)=preview.read().as_ref(){
                    div {class:"transfer-preview",
                        strong {class:"transfer-file","{key.path}"}
                        div {class:"transfer-meta","{l.t(\"Tabs\")}: {key.tabs}"}
                        div {class:"transfer-tabs", for title in &key.titles {span {class:"transfer-tab","{title}"}}}
                        div {class:"transfer-options",
                            label {class:"transfer-check",input {r#type:"checkbox",checked:selected.settings,
                                onchange:move |e|options.write().settings=e.checked()} "{l.t(\"Apply settings, layout and Shield\")}"}
                            if key.bookmarks {
                                label {class:"transfer-check",input {r#type:"checkbox",checked:selected.bookmarks,
                                    onchange:move |e|options.write().bookmarks=e.checked()} "{l.t(\"Replace bookmarks with the key's bookmarks\")}"}
                            }
                            label {class:"transfer-check",input {r#type:"checkbox",checked:selected.tabs!=TabImport::Keep,
                                onchange:move |e|options.write().tabs=if e.checked(){TabImport::Append}else{TabImport::Keep}} "{l.t(\"Open tabs from the key\")}"}
                            div {class:"transfer-radio",class:if selected.tabs==TabImport::Keep {"disabled"},
                                for (mode,caption) in [(TabImport::Append,"Add to current tabs"),(TabImport::Replace,"Replace all current tabs")] {
                                    label {class:"transfer-check",input {r#type:"radio",name:"tabsMode",checked:selected.tabs==mode,disabled:selected.tabs==TabImport::Keep,
                                        onchange:move |_|options.write().tabs=mode} "{l.t(caption)}"}
                                }
                            }
                        }
                        div {class:"widget-actions",
                            button {class:"btn primary", disabled:busy()||(!selected.settings&&!selected.bookmarks&&selected.tabs==TabImport::Keep),
                                onclick:move |_|async move{
                                    let Some(key)=preview.take() else { return };
                                    busy.set(true);
                                    let result=apply_bundle(state,key.bytes,None,selected).await;
                                    busy.set(false);
                                    match result {Ok(())=>status.set(format!("✓ {}",key.path)),Err(e)=>state.write().error=e.to_string()}
                                },"{l.t(\"Apply key\")}"}
                            button {class:"btn",onclick:move |_|preview.set(None),"{l.t(\"Cancel\")}"}
                        }
                    }
                }
                div {class:"widget-actions",
                    for (save,title) in [(true,export),(false,import)]{
                        button {class:"btn",disabled:busy()||(full&&(ui.desktop.ephemeral||secret.read().is_empty())),
                            onclick:move |_|async move{
                                busy.set(true);
                                let pass=if full {secret.take()}else{String::new()};
                                let result=transfer(state,full,save,pass,preview,options).await;
                                busy.set(false);
                                match result {Ok(message)=>status.set(message),Err(e)=>{status.set(String::new());state.write().error=e.to_string();}}
                            },"{l.t(title)}"
                        }
                    }
                }
            }
        }
    }
}

struct KeyPreview {
    path: String,
    bytes: Vec<u8>,
    tabs: usize,
    titles: Vec<String>,
    bookmarks: bool,
}

async fn transfer(
    state: Signal<State>,
    full: bool,
    save: bool,
    secret: String,
    mut preview: Signal<Option<KeyPreview>>,
    mut options: Signal<ImportOptions>,
) -> Result<String> {
    let l = state.read().lang;
    ensure!(
        !full || (!state.read().desktop.ephemeral && !secret.is_empty()),
        "snapshot password and persistent profile required"
    );
    let dialog = rfd::FileDialog::new().add_filter("Bun", &["bun"]);
    let Some(file) = (if save {
        dialog
            .set_file_name(if full { "snapshot.bun" } else { "settings.bun" })
            .save_file()
    } else {
        dialog.pick_file()
    }) else {
        return Ok(String::new());
    };
    let root = state.read().desktop.db.root.clone();
    let path = file.display().to_string();
    let pass = (!secret.is_empty()).then_some(secret);
    if save {
        let session = state.read().desktop.session();
        let sites = if full {
            let pages = state.read().desktop.pages.clone();
            // Return from the synchronous WebView2 event before querying cookies.
            tokio::task::yield_now().await;
            pages.capture_sites().await?
        } else {
            Default::default()
        };
        tokio::task::spawn_blocking(move || -> Result<()> {
            let db = Profile::open(&root)?;
            let bytes = db.export_with_sites(&session, full, pass.as_deref(), &sites)?;
            bun_transfer::write_file_atomic(&file, &bytes).map_err(anyhow::Error::msg)
        })
        .await??;
    } else {
        let (bytes, key) = tokio::task::spawn_blocking(move || -> Result<_> {
            ensure!(
                file.metadata()?.len() <= 128 * 1024 * 1024,
                "transfer file exceeds 128 MiB"
            );
            let bytes = std::fs::read(file)?;
            let manifest = bun_transfer::read_manifest(&bytes).map_err(anyhow::Error::msg)?;
            ensure!(
                (manifest.kind == bun_transfer::TransferKind::Snapshot) == full,
                "select the matching transfer type"
            );
            let key = if full {
                None
            } else {
                Some(bun_transfer::read_key(&bytes).map_err(anyhow::Error::msg)?)
            };
            Ok((bytes, key))
        })
        .await??;
        if let Some(key) = key {
            let bookmarks = key.bookmarks.is_some();
            let tabs = key.session.tabs_len();
            let titles = key
                .session
                .windows
                .iter()
                .flat_map(|w| &w.tabs)
                .take(6)
                .map(|t| if t.title.is_empty() { &t.url } else { &t.title })
                .map(|s| s.chars().take(80).collect())
                .collect();
            options.set(ImportOptions {
                settings: true,
                bookmarks,
                tabs: TabImport::Append,
            });
            preview.set(Some(KeyPreview {
                path,
                bytes,
                tabs,
                titles,
                bookmarks,
            }));
            return Ok(String::new());
        }
        if !confirm(
            l.t("Import snapshot…"),
            &format!(
                "{}\n{}\n{} · {} · {} · cookies · localStorage",
                path,
                l.t("Replace current settings and tabs?"),
                l.t("Bookmarks"),
                l.t("History"),
                l.t("Downloads")
            ),
        ) {
            return Ok(String::new());
        }
        apply_bundle(state, bytes, pass, ImportOptions::ALL).await?;
    }
    Ok(format!("✓ {path}"))
}

pub(super) async fn apply_bundle(
    mut state: Signal<State>,
    bytes: Vec<u8>,
    pass: Option<String>,
    options: ImportOptions,
) -> Result<()> {
    let root = state.read().desktop.db.root.clone();
    ensure!(
        !state.read().desktop.downloads.busy(),
        "finish current downloads before importing"
    );
    let snapshot = pass.is_some();
    let (session, sites) = tokio::task::spawn_blocking(move || {
        Profile::open(&root)?.import_selected(&bytes, pass.as_deref(), options)
    })
    .await
    .context("import stopped")??;
    let mut ui = state.write();
    ui.desktop.downloads.reload(&ui.desktop.db)?;
    for change in [Change::Preferences, Change::History, Change::Bookmarks] {
        ui.refresh(change)?;
        ui.notify(change);
    }
    if options.tabs == TabImport::Keep {
        return Ok(());
    }
    let mut windows = session.windows.into_iter();
    if snapshot {
        ui.desktop.pages.restore_sites(sites);
    }
    if let Some(window) = windows.next() {
        let replace = options.tabs == TabImport::Replace;
        if replace {
            ui.desktop.close_others(&ui.window);
        }
        ui.tabs.restore(&window, replace, false)?;
    }
    for window in windows {
        ui.desktop.new_window(&ui.window, window);
    }
    ui.save_window()?;
    Ok(())
}
