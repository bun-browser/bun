use super::{
    icons::Icon, language::LANGUAGES, library::confirm, theme, Change, Panel, Section, State,
};
use crate::{
    profile::{
        ImportOptions, KeepOnExit, PreparedImport, Profile, SnapshotCommit, TabImport,
        TRANSFER_LIMIT,
    },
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
use std::{path::PathBuf, sync::Arc};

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
                                if current==Some(Section::Privacy) {
                                    super::passwords::Passwords {}
                                    Phishing {}
                                }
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
        Shield | Lists | Cookies | Signals if ui.desktop.db.is_isolated() => {
            rsx! {Row {label, hint:"Required in maximum privacy mode",span {class:"set-status ok","{l.t(\"Enabled\")}"}}}
        }
        Locale => rsx! {LocalePicker {item}},
        Engine => rsx! {EnginePicker {item}},
        Theme => rsx! {ThemePicker {item}},
        Layout => rsx! {LayoutPicker {item}},
        Widget => rsx! {ShieldWidget {}},
        Lists => rsx! {FilterLists {item}},
        Retention => rsx! {ExitSelection {hint}},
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
            rsx! {Row {label,hint,span {class:"set-status",if cfg!(windows) && !ui.desktop.ephemeral && !ui.tabs.is_disposable(ui.tabs.active().id) {"UDP · proxy"}else {"WebRTC · {l.t(\"Disabled\")}"}}}}
        }
        Filters => rsx! {Row {label,hint,span {class:"set-status",
            if cfg!(target_os="macos") {"{l.t(\"Cosmetic filters only\")}"}
            else if !prefs.adblock_enabled {"{l.t(\"Disabled\")}"}
            else { {format!("{} / {}", enabled_lists(&prefs.disabled_lists), LISTS.len())} }
        }}},
        Ephemeral => {
            rsx! {Row {label,hint,button {class:"btn",onclick:move |_|state.write().private_window(),"{l.t(\"Maximum privacy\")} · Tor"} }}
        }
        Shortcut(keys) => rsx! {Keys {label,keys}},
        Link(target) => rsx! {Row {label,hint,
            button {class:"btn",onclick:move |_|choose.call(target),"{l.t(target.label())}"}
        }},
    }
}

#[component]
fn ExitSelection(hint: &'static str) -> Element {
    let mut state = use_context::<Signal<State>>();
    let ui = state.read();
    let l = ui.lang;
    if ui.desktop.ephemeral {
        return rsx! {p {class:"privacy-ephemeral",{l.t("Ephemeral profile — changes are discarded when Bun closes")}}};
    }
    type Field = fn(&mut KeepOnExit) -> &mut bool;
    let fields: &[(&str, Field)] = &[
        ("History", |s| &mut s.history),
        ("Cookies", |s| &mut s.cookies),
        ("Bookmarks", |s| &mut s.bookmarks),
        #[cfg(any(windows, target_os = "linux"))]
        ("Passwords", |s| &mut s.passwords),
        ("Tabs", |s| &mut s.tabs),
        ("Download history", |s| &mut s.downloads),
    ];
    let mut keep = ui.keep_on_exit;
    rsx! {
        div {class:"keep-on-exit",
            p {class:"set-row-hint",{l.t(hint)}}
            for &(label, field) in fields {
                label {key:"{label}",
                    input {r#type:"checkbox",aria_label:l.t(label),checked:*field(&mut keep),
                        onchange:move |event| {
                            let mut ui = state.write();
                            let result = ui.desktop.db.keep_on_exit().and_then(|mut next| {
                                *field(&mut next) = event.checked();
                                #[cfg(windows)]
                                if next.cookies != ui.keep_on_exit.cookies {
                                    ui.desktop.pages.track_cookie_store(!next.cookies)?;
                                }
                                ui.desktop.db.put("keep_on_exit", &next)?;
                                ui.keep_on_exit = next;
                                ui.notify(Change::Retention);
                                Ok(())
                            });
                            ui.record(result);
                        }
                    }
                    {l.t(label)}
                }
            }
            if !keep.passwords {
                p {class:"set-row-hint",{l.t("Bun deletes passwords on this device only. Synced logins may return the next time you sync.")}}
            }
            if !keep.cookies {
                p {class:"set-row-hint",{l.t("Clearing cookies leaves other site data such as localStorage in place.")}}
            }
        }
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
    let fixed = ui.desktop.db.is_isolated() || ui.tabs.is_disposable(ui.tabs.active().id);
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
                    button {class:"btn",disabled:fixed||crate::tabs::internal(&ui.tabs.active().url),onclick:move |_|state.write().toggle_shield(),
                        if active {"{l.t(\"Pause on this site\")}"} else {"{l.t(\"Enable on this site\")}"}
                    }
                    button {class:"btn",disabled:fixed,onclick:move |_|state.write().save_preferences(|s|s.adblock_enabled = !s.adblock_enabled),
                        if enabled {"{l.t(\"Pause everywhere\")}"}else {"{l.t(\"Enable everywhere\")}"}
                    }
                    button {class:"btn",disabled:fixed,title:l.t("Pick an element on the page to hide it (adds a rule to My filters)"),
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
    ensure!(
        !state.read().desktop.db.is_isolated(),
        "Custom lists are disabled in maximum privacy mode"
    );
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
    ensure!(
        !desktop.db.is_isolated(),
        "Custom lists are disabled in maximum privacy mode"
    );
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
        .update_policy(&ui.settings, desktop.db.extra_lists(&ui.settings)?, true);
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
    if ui.desktop.db.is_isolated() {
        return rsx! {div {class:"network-card",
            Caption {label:"Tor · SOCKS5", hint:tor_hint}
            div {class:"network-status {status_class}",role:"status","{route}"}
            span {class:"set-row-hint","{l.t(\"Private pages require Tor. Sites may still identify you.\")}"}
        }};
    }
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
                    button {class:"btn",aria_describedby:"shield-refresh-hint",disabled:refreshing()||!prefs.custom_lists.iter().any(|i|i.enabled),onclick:move |_|async move{
                        refreshing.set(true);
                        let result=refresh_lists(state).await;
                        state.write().record(result);
                        refreshing.set(false);
                    },"{l.t(\"Refresh lists\")}"}
                }
                span {class:"set-row-hint",id:"shield-refresh-hint",{l.t("shield.refreshHint")}}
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
fn Phishing() -> Element {
    let state = use_context::<Signal<State>>();
    let ui = state.read();
    let l = ui.lang;
    let db = ui.desktop.pages.policy.phishing();
    let mut count = use_signal(|| db.len());
    let changes = db.changes();
    use_future(move || {
        let mut rx = changes.clone();
        async move {
            loop {
                count.set(*rx.borrow_and_update());
                if rx.changed().await.is_err() {
                    break;
                }
            }
        }
    });
    let mut status = use_signal(String::new);
    rsx! {
        h3 {class:"set-group","{l.t(\"Phishing protection\")}"}
        div {class:"set-card vault-fields",
            span {"PhishTank · {count} {l.t(\"addresses · daily updates\")}"}
            if count()==0 {span {role:"alert","{l.t(\"No local list yet. Phishing checks are unavailable.\")}"}}
            div {class:"vault-row",
                button {class:"btn",onclick:move |_|async move {
                    let db=state.peek().desktop.pages.policy.phishing().clone();
                    let root=(!state.peek().desktop.ephemeral).then(||state.peek().desktop.db.root.clone());
                    if let Some(file)=rfd::AsyncFileDialog::new().add_filter("PhishTank",&["csv"]).pick_file().await {
                        let path=file.path().to_owned();
                        let result=tokio::task::spawn_blocking(move ||db.import(root.as_deref(),&path)).await;
                        status.set(if matches!(result,Ok(Ok(_))) {"List updated"}else{"Invalid list or read error"}.into());
                    }
                },"{l.t(\"Import\")} PhishTank CSV"}
                if !ui.desktop.ephemeral && !ui.tabs.is_disposable(ui.tabs.active().id) && std::env::var_os("BUN_SAFE_BROWSING_KEY").is_some() {
                    button {class:"btn",onclick:move |_|async move {
                        let db=state.peek().desktop.pages.policy.phishing().clone();
                        let url=state.peek().tabs.active().url.clone();
                        let proxy=state.peek().desktop.route.port();
                        let message=match db.check_prefix(&url,proxy).await {
                            Ok(true)=>crate::phishing::BLOCKED,Ok(false)=>"No domain match",Err(_)=>"Domain lookup failed"
                        };
                        status.set(message.into());
                    },"Google Safe Browsing · {l.t(\"Check domain prefix\")}"}
                }
            }
            span {role:"status","{l.t(&status())}"}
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
                    li {"{l.t(\"No account required. Password sync is off by default.\")}"}
                    li {{l.t("privacy.bookmarkIcons")}}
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
fn Help() -> Element {
    let l = use_context::<Signal<State>>().read().lang;
    let topics = [
        ("gettingStarted", 2),
        ("tabs", 3),
        ("window", if cfg!(windows) { 2 } else { 0 }),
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
    let mut sections = use_signal(|| vec![None::<std::rc::Rc<MountedData>>; topics.len()]);
    let anchor = |name: &'static str| match name {
        "gettingStarted" => "getting-started",
        other => other,
    };
    rsx! {
        p {class:"help-intro","{l.t(\"docs.intro\")}"}
        div {class:"help-index",
            for (index,(name,_)) in topics.into_iter().enumerate(){
                button {class:"help-chip",aria_controls:"help-{anchor(name)}",
                    onclick:move |_|{
                        let node=sections.peek()[index].clone();
                        async move {
                            if let Some(node)=node {
                                let _=node.scroll_to(ScrollBehavior::Smooth).await;
                            }
                        }
                    },
                    {l.t(&format!("docs.{name}.title")).to_owned()}
                }
            }
        }
        for (index,(name,paragraphs)) in topics.into_iter().enumerate(){
            section {class:"help-section",id:"help-{anchor(name)}",onmounted:move |e|sections.write()[index]=Some(e.data()),
                h3 {class:"set-group",{l.t(&format!("docs.{name}.title")).to_owned()}}
                HelpCard {section:name,paragraphs}
            }
        }
    }
}

#[component]
fn HelpCard(section: &'static str, paragraphs: usize) -> Element {
    let mut state = use_context::<Signal<State>>();
    let ui = state.read();
    let l = ui.lang;
    rsx! {
        div {class:"set-card help-card",
            for n in 1..=paragraphs {p {{l.t(&format!("docs.{section}.p{n}")).to_owned()}}}
            if section=="window" && !cfg!(windows) {
                p {"{l.t(\"Maximize\")} · {l.t(\"Restore\")}"}
                p {"F11 · {l.t(\"Fullscreen\")} · Esc"}
            }
            if section=="shield" {
                p {{l.t("shield.refreshHint")}}
                p {"{l.t(\"Widgets\")} → {l.t(\"Shield\")} → {l.t(\"Pause on this site\")} / {l.t(\"Pause everywhere\")}"}
                p {class:"help-note","{l.t(\"Click an element on the active page to hide it and add a cosmetic rule to My filters.\")}"}
            }
            if section=="library" {
                p {class:"help-note",{l.t("privacy.bookmarkIcons")}}
            }
            if section=="privacy" {
                p {{l.t("No account required. Password sync is off by default.")}}
                p {{l.t("Maximum privacy opens a separate process with a temporary profile. It requires Tor and disables extensions, passwords, profile transfers and MCP.")}}
                p {{l.t("Disposable tabs have separate site data. They use the same network connection as the rest of the window.")}}
                p {{l.t("Bun downloads the PhishTank list daily and checks addresses locally.")}}
                p {class:"help-note",{l.t("DNS-over-HTTPS is handled by Bun's local router (Quad9 by default). It protects DNS queries but does not hide your IP address.")}}
                if std::env::var_os("BUN_TOR_DIR").is_some() {
                    p {"Tor Expert Bundle · BUN_TOR_DIR"}
                }else{p {"Tor · "{l.t("Requires a local Tor SOCKS service at 127.0.0.1:9050")}}}
                p {"{l.t(\"Restart Bun to apply network settings.\")}"}
            }
            if section=="extensions" {
                p {"{l.t(\"Load unpacked…\")} · CRX2 (RSA/SHA-256) / CRX3 / ZIP · Manifest V2 / V3 · JS + CSS content scripts · popup"}
                p {"{l.t(\"docs.extensions.p2\")}"}
                p {class:"help-note","{l.t(\"docs.extensions.p3\")}"}
            }
            if section=="transfer" {
                p {"{l.t(\"Settings key\")} · {l.t(\"A small .bun file without cookies or passwords. Applied immediately, no restart needed.\")}"}
                p {"{l.t(\"Apply settings, layout and Shield\")} · {l.t(\"Open tabs from the key\")} · {l.t(\"Replace bookmarks with the key's bookmarks\")}"}
                p {"{l.t(\"Full snapshot\")} · {l.t(\"History\")} · {l.t(\"Downloads\")} · {l.t(\"Cookies from a loaded page\")} · {l.t(\"Password\")}"}
                p {class:"help-note",{l.t("Choose what to include in Privacy & Security → Keep on exit. Saved passwords are never included.")}}
                if !ui.desktop.automated && !ui.desktop.ephemeral {
                    p {class:"help-note",{l.t("The browser closes and reopens to write a consistent snapshot. The password you enter encrypts the file, including any site logins.")}}
                }
                p {"{l.t(\"Full snapshots are disabled in ephemeral mode\")}"}
            }
            if section=="search" {
                p {"{l.t(\"Settings\")} → {l.t(\"General\")} → {l.t(\"Search engine\")}"}
                p {"{l.t(\"Used by the address bar when the input is not a URL\")} · Google · DuckDuckGo · Startpage · Swisscows · Perplexity · Yahoo! JAPAN"}
            }
            if section=="shortcuts" {
                p {"{l.t(\"docs.shortcuts.intro\")}"}
                ul {for &(label,keys) in KEYBOARD {
                    li {kbd {dir:"ltr","{keys}"} " — {l.t(label)}"}
                }}
            }
            if section=="faq" {
                h4 {"{l.t(\"docs.faq.q1\")}"} p {"{l.t(\"docs.faq.a1\")}"}
                h4 {"{l.t(\"docs.faq.q2\")}"} p {"{l.t(\"docs.faq.a2\")}"}
                h4 {"{l.t(\"docs.faq.q3\")}"}p {"{l.t(\"Settings\")} → {l.t(\"About\")} → {l.t(\"Open profile folder\")} (bun.sqlite3) / {l.t(\"Open logs folder\")}"}
                h4 {"{l.t(\"docs.faq.q4\")}"}p {"{l.t(\"Settings\")} → {l.t(\"Appearance\")} → {l.t(\"Restore default layout\")} → {l.t(\"Reset to defaults\")}"}
                h4 {"{l.t(\"docs.faq.q5\")}"}p {"{l.t(\"docs.extensions.p2\")}"}
            }
            if section=="report" {
                button {class:"btn",onclick:move |_|state.write().act(Action::NewTab(Some("https://github.com/bun-browser/bun/issues".into()))),"{l.t(\"docs.report.title\")}"}
            }
        }
    }
}

fn enabled_lists(disabled: &[String]) -> usize {
    LISTS
        .iter()
        .filter(|(file, _)| !disabled.iter().any(|d| d == file))
        .count()
}

fn engine_label() -> String {
    let engine = if cfg!(windows) {
        "WebView2"
    } else if cfg!(target_os = "linux") {
        "WebKitGTK"
    } else {
        "WKWebView"
    };
    let runtime = option_env!("BUN_FIXED_VERSION")
        .map(str::to_owned)
        .unwrap_or_else(|| wry::webview_version().unwrap_or_default());
    format!("{engine} {runtime}")
}

pub(super) async fn diagnostics(state: Signal<State>) -> Result<String> {
    // Query only the trusted shell. Omit profile paths, tab URLs and filter
    // contents from text that a user may paste into a public issue.
    let agent = document::eval("return navigator.userAgent")
        .join::<String>()
        .await?;
    let ui = state.read();
    let settings = &ui.settings;
    let mut extensions = ui.extensions.len().to_string();
    if !ui.extensions.is_empty() {
        let names = ui
            .extensions
            .iter()
            .map(|e| e.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        extensions.push_str(&format!(" ({})", names.replace(char::is_control, " ")));
    }
    Ok(format!(
        "Bun {}\nEngine: {}\nInterface: Dioxus Desktop · Rust · adblock-rust\n\
         Language: {} ({})\nEphemeral: {}\nShield: {} · {}/{} lists · {} custom lists\n\
         Extensions: {extensions}\nPlatform: {} {}\nUser agent: {agent}",
        env!("CARGO_PKG_VERSION"),
        engine_label(),
        settings.language,
        ui.lang.code(),
        if ui.desktop.ephemeral { "yes" } else { "no" },
        if settings.adblock_enabled {
            "on"
        } else {
            "off"
        },
        enabled_lists(&settings.disabled_lists),
        LISTS.len(),
        settings.custom_lists.len(),
        std::env::consts::OS,
        std::env::consts::ARCH,
    ))
}

#[component]
fn About() -> Element {
    let mut state = use_context::<Signal<State>>();
    let ui = state.read();
    let l = ui.lang;
    let version = env!("CARGO_PKG_VERSION");
    let engine = use_hook(engine_label);
    let origin = ui.desktop.service.origin();
    let mut licenses = use_signal(|| false);
    let notice = use_signal(|| None::<super::CopyNotice>);
    rsx! {
        div {class:"about-hero",
            div {class:"about-logo",img {src:theme::LOGO.as_str(),alt:"Bun"}}
            div {class:"about-hero-text",h3 {"Bun {version}"}p {"{l.t(\"a quiet browser\")}"}span {class:"about-version","{engine} · Rust"}}
        }
        div {class:"set-card",
            super::updates::Updates {}
            Row {label:"Local service",span {dir:"ltr",if ui.desktop.db.is_isolated() {"{l.t(\"Disabled\")}"} else {"{origin}"}}}
            Row {label:"MCP",span {class:"set-status",if ui.desktop.automated {"{l.t(\"Enabled\")}"}else{"{l.t(\"Disabled\")}"}}}
        }
        div {class:"about-actions",
            button {class:"btn",disabled:ui.desktop.db.is_isolated(),onclick:move |_|{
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
            button {class:"btn copy-diagnostics",onclick:move |_|async move {
                let result = diagnostics(state).await.and_then(|text| super::copy_text(&text, notice, "Diagnostics copied", 1800));
                state.write().record(result);
            },{l.t(notice().map_or("Copy diagnostics", |message|message.key))}}
            button {class:"btn",onclick:move |_|licenses.toggle(),"{l.t(\"Open-source licenses\")}"}
            button {class:"btn",onclick:move |_|state.write().support(),"{l.t(\"Support Bun\")}"}
        }
        if licenses(){pre {white_space:"pre-wrap",user_select:"text",{concat!(
            include_str!("../../../../LICENSES.txt"), "\n\n",
            include_str!("../../../../LICENSE-MIT"), "\n\n",
            include_str!("../../../../LICENSE-APACHE"), "\n\n",
            include_str!("../../../../assets/fonts/OFL.txt")
        )}}}
    }
}

// Persist only the result and file path. Render it in the current language
// even if the transfer itself changed the language or restarted the browser.
#[derive(serde::Serialize, serde::Deserialize)]
pub(super) enum TransferNotice {
    KeySaved {
        path: String,
        tabs: usize,
        paused: usize,
        bookmarks: usize,
    },
    SnapshotSaved {
        path: String,
        cookies: usize,
        files: usize,
    },
    Restored {
        backup: String,
        tabs: usize,
        cookies: usize,
    },
    Applied {
        settings: bool,
        bookmarks: Option<usize>,
        added: Option<usize>,
        restored: Option<usize>,
    },
}

impl TransferNotice {
    fn message(&self, l: super::Language) -> String {
        match self {
            Self::KeySaved {
                tabs,
                paused,
                bookmarks,
                ..
            } => l
                .t("Settings key saved: {tabs} tabs, {paused} paused sites, {bookmarks} bookmarks")
                .replace("{tabs}", &tabs.to_string())
                .replace("{paused}", &paused.to_string())
                .replace("{bookmarks}", &bookmarks.to_string()),
            Self::SnapshotSaved { cookies, files, .. } => l
                .t("Full snapshot saved: {cookies} cookies, {files} storage files (encrypted)")
                .replace("{cookies}", &cookies.to_string())
                .replace("{files}", &files.to_string()),
            Self::Restored {
                backup,
                tabs,
                cookies,
            } => l
                .t("Snapshot imported: {tabs} tabs, {cookies} cookies (backup kept in {path})")
                .replace("{tabs}", &tabs.to_string())
                .replace("{cookies}", &cookies.to_string())
                .replace("{path}", backup),
            Self::Applied {
                settings,
                bookmarks,
                added,
                restored,
            } => {
                let mut parts = Vec::new();
                if *settings {
                    parts.push(l.t("settings applied").to_owned());
                }
                if let Some(n) = bookmarks {
                    parts.push(l.n(
                        if *n == 1 {
                            "{n} bookmark imported"
                        } else {
                            "{n} bookmarks imported"
                        },
                        n,
                    ));
                }
                if let Some(n) = added {
                    parts.push(l.n("{n} tabs added", n));
                }
                if let Some(n) = restored {
                    parts.push(l.n("{n} tabs restored", n));
                }
                l.t("Key applied: {parts}")
                    .replace("{parts}", &parts.join(", "))
            }
        }
    }
}

impl State {
    fn set_transfer_notice(&mut self, notice: Option<TransferNotice>) {
        let result = self.desktop.db.put("transfer_notice", &notice);
        self.transfer_notice = notice;
        if result.is_ok() {
            self.notify(Change::Transfer);
        }
        self.record(result);
    }
}

#[component]
fn Transfer() -> Element {
    let mut state = use_context::<Signal<State>>();
    let ui = state.read();
    let l = ui.lang;
    if ui.desktop.db.is_isolated() {
        return rsx! {p {class:"privacy-ephemeral","{l.t(\"Profile transfers are disabled in maximum privacy mode.\")}"}};
    }
    let mut secret = use_signal(String::new);
    let restart = !ui.desktop.automated;
    let mut busy = use_signal(|| false);
    let mut preview = use_signal(|| None::<Preview>);
    let mut password = use_signal(String::new);
    let mut confirming = use_signal(|| false);
    let mut failure = use_signal(String::new);
    let mut options = use_signal(|| ImportOptions {
        tabs: TabImport::Append,
        ..ImportOptions::ALL
    });
    let selected = options();
    let mut unlock = move || {
        if busy() || password.peek().is_empty() {
            return;
        }
        let Some(Preview::Locked { path, bytes, .. }) = &*preview.peek() else {
            return;
        };
        let path = path.clone();
        let bytes = bytes.clone();
        let pass = password.take();
        busy.set(true);
        failure.set(String::new());
        spawn(async move {
            let result =
                tokio::task::spawn_blocking(move || PreparedImport::read(&bytes, Some(&pass)))
                    .await;
            match result {
                Ok(Ok(bundle)) => preview.set(Some(Preview::Ready {
                    path,
                    bundle: Box::new(bundle),
                })),
                Ok(Err(e)) => {
                    let detail = e.to_string();
                    let reason = if detail == "wrong password or corrupted snapshot" {
                        l.t("Wrong password or corrupted snapshot")
                    } else {
                        &detail
                    };
                    failure.set(
                        l.t("Cannot open snapshot: {detail}")
                            .replace("{detail}", reason),
                    );
                }
                Err(e) => failure.set(e.to_string()),
            }
            busy.set(false);
        });
    };
    let mut apply = move || {
        if busy() {
            return;
        }
        let Some(Preview::Ready { bundle, .. }) = preview.take() else {
            return;
        };
        let snapshot = bundle.manifest.kind == bun_transfer::TransferKind::Snapshot;
        let backup = snapshot.then(|| password.take());
        let parts = if snapshot {
            ImportOptions::ALL
        } else {
            selected
        };
        busy.set(true);
        confirming.set(false);
        failure.set(String::new());
        // A confirmed import belongs to the window even if the user
        // leaves this section while the recovery copy is being written.
        dioxus::dioxus_core::spawn_forever(async move {
            let result = apply_bundle(state, *bundle, backup, parts).await;
            if let Ok(mut flag) = busy.try_write() {
                *flag = false;
            }
            match result {
                Ok(Some(notice)) => state.write().set_transfer_notice(Some(notice)),
                Ok(None) => {}
                Err(e) => match failure.try_write() {
                    Ok(mut message) => *message = e.to_string(),
                    Err(_) => state.write().error = e.to_string(),
                },
            }
        });
    };
    let current = preview.read();
    let keep = ui.keep_on_exit;
    let categories = [
        (keep.tabs, "Tabs"),
        (keep.bookmarks, "Bookmarks"),
        (keep.history, "History"),
        (keep.downloads, "Download history"),
        (keep.cookies, "Cookies"),
    ];
    let excluded = categories
        .iter()
        .filter(|(on, _)| !on)
        .map(|(_, label)| l.t(label))
        .collect::<Vec<_>>()
        .join(", ");
    rsx! {
        p {class:"set-row-hint",{l.t("Choose what to include in Privacy & Security → Keep on exit. Saved passwords are never included.")}}
        if let Some(notice)=&ui.transfer_notice {div {class:"transfer-banner ok",role:"status",
            span {class:"transfer-banner-text",overflow_wrap:"anywhere",{notice.message(l)}}
            if let TransferNotice::KeySaved{path,..} | TransferNotice::SnapshotSaved{path,..}=notice {
                span {class:"transfer-banner-path",title:"{path}","{path}"}
            }
            button {class:"transfer-banner-close",aria_label:l.t("Dismiss notification"),onclick:move |_|state.write().set_transfer_notice(None),"×"}
        }}
        if !failure.read().is_empty(){div {class:"transfer-error",role:"alert","{failure}"}}
        for (full,label,export,import) in [(false,"Settings key","Export key…","Import key…"),(true,"Full snapshot","Export snapshot…","Import snapshot…")]{
            h3 {class:"set-group","{l.t(label)}"}
            div {class:"set-card",
              div {class:"transfer-block",
                div {class:"set-row-text",
                    span {class:"set-row-label",
                        {l.t("Settings")}
                        for &(on, name) in categories.iter().take(if full {5} else {2}) {
                            if on {" · "{l.t(name)}}
                        }
                        if full {" · localStorage"}
                    }
                    if full && restart && !ui.desktop.ephemeral {
                        span {class:"set-row-hint",{l.t("The browser closes and reopens to write a consistent snapshot. The password you enter encrypts the file, including any site logins.")}}
                    } else if !full {
                        span {class:"set-row-hint",{l.t("A small .bun file without cookies or passwords. Applied immediately, no restart needed.")}}
                    }
                }
                if full && !current.as_ref().is_some_and(Preview::snapshot) {
                    div {class:"transfer-password-row",
                        input {class:"transfer-input",r#type:"password",autocomplete:"new-password",value:"{secret}",disabled:ui.desktop.ephemeral||busy(),
                            aria_label:l.t("Snapshot password"),placeholder:l.t("Password"),oninput:move |e|secret.set(e.value())}
                    }
                    if ui.desktop.ephemeral {span {class:"transfer-note","{l.t(\"Full snapshots are disabled in ephemeral mode\")}"}}
                }
                div {class:"widget-actions",
                    for (save,title) in [(true,export),(false,import)]{
                        button {class:match (save,full){
                            (true,true)=>"btn export-snapshot", (true,false)=>"btn export-key",
                            (false,true)=>"btn import-snapshot", (false,false)=>"btn import-key",
                        },
                            disabled:ui.desktop.db.is_isolated()||busy()||current.is_some()||(full&&(ui.desktop.ephemeral||(save&&secret.read().is_empty()))),
                            onclick:move |_|async move{
                                if busy() {return;}
                                busy.set(true);
                                failure.set(String::new());
                                let pass=if full && save {secret.take()}else{String::new()};
                                let result=transfer(state,full,save,pass,preview,options).await;
                                busy.set(false);
                                match result {
                                    Ok(Some(notice))=>state.write().set_transfer_notice(Some(notice)),
                                    Ok(None)=>{},
                                    Err(e)=>failure.set(e.to_string())
                                }
                            },"{l.t(title)}"
                        }
                    }
                }
              }
                if let Some(item)=current.as_ref().filter(|item|item.snapshot()==full){
                    div {class:"transfer-preview",
                        {item.header(l)}
                        if matches!(item,Preview::Locked{..}){
                            div {class:"transfer-password-row",
                                input {class:"transfer-input unlock",r#type:"password",autocomplete:"off",disabled:busy(),
                                    aria_label:l.t("Snapshot password"),placeholder:l.t("Snapshot password"),value:"{password}",
                                    oninput:move |e|password.set(e.value()),
                                    onkeydown:move |e|if e.key()==Key::Enter {e.prevent_default();unlock();}}
                                button {class:"btn primary",disabled:busy()||password.read().is_empty(),onclick:move |_|unlock(),{l.t("Unlock")}}
                            }
                        }else if full {
                            if confirming() {
                                p {class:"transfer-note",
                                    if restart {
                                        {l.t("The current profile is backed up to {path} and then replaced by the snapshot. The browser closes and reopens.").replace("{path}","backups/before-import-…")}
                                    }else{
                                        {l.t("Replace current settings and tabs?")}
                                    }
                                }
                                if !excluded.is_empty() {
                                    p {class:"transfer-error",role:"alert",
                                        {l.t("The recovery copy will omit these categories. You cannot restore them from this copy: {items}").replace("{items}",&excluded)}
                                    }
                                }
                                label {class:"transfer-password-row",
                                    {l.t("Password for the backup of your current profile")}
                                    input {class:"transfer-input backup-password",r#type:"password",autocomplete:"new-password",value:"{password}",
                                        placeholder:l.t("Password"),oninput:move |e|password.set(e.value())}
                                }
                            }
                        }else{
                        div {class:"transfer-options",
                            label {class:"transfer-check",input {r#type:"checkbox",checked:selected.settings,
                                onchange:move |e|options.write().settings=e.checked()} "{l.t(\"Apply settings, layout and Shield\")}"}
                            if matches!(item,Preview::Ready{bundle,..} if bundle.bookmarks.is_some()) {
                                label {class:"transfer-check",input {r#type:"checkbox",checked:selected.bookmarks,
                                    onchange:move |e|options.write().bookmarks=e.checked()} "{l.t(\"Replace bookmarks with the key's bookmarks\")}"}
                            }
                            if matches!(item,Preview::Ready{bundle,..} if !bundle.session.windows.is_empty()) {
                                label {class:"transfer-check",input {r#type:"checkbox",checked:selected.tabs!=TabImport::Keep,
                                    onchange:move |e|options.write().tabs=if e.checked(){TabImport::Append}else{TabImport::Keep}} "{l.t(\"Open tabs from the key\")}"}
                                div {class:"transfer-radio",class:if selected.tabs==TabImport::Keep {"disabled"},
                                    for (mode,caption) in [(TabImport::Append,"Add to current tabs"),(TabImport::Replace,"Replace all current tabs")] {
                                        label {class:"transfer-check",input {r#type:"radio",name:"tabsMode",checked:selected.tabs==mode,disabled:selected.tabs==TabImport::Keep,
                                            onchange:move |_|options.write().tabs=mode} "{l.t(caption)}"}
                                    }
                                }
                            }
                        }
                        }
                        div {class:"widget-actions",
                            if !full {
                                button {class:"btn primary", disabled:busy()||(!selected.settings&&!selected.bookmarks&&selected.tabs==TabImport::Keep),
                                    onclick:move |_|apply(),{l.t("Apply key")}}
                            }else if matches!(item,Preview::Ready{..}) {
                                if confirming() {
                                    button {class:"btn danger",disabled:busy()||password.read().is_empty(),onclick:move |_|apply(),
                                        {l.t(if restart {"Confirm: replace profile & restart"} else {"Restore"})}}
                                }else{
                                    button {class:"btn primary",disabled:busy(),onclick:move |_|confirming.set(true),
                                        {l.t(if restart {"Import & restart"} else {"Import snapshot…"})}}
                                }
                            }
                            button {class:"btn cancel",disabled:busy(),onclick:move |_|{
                                preview.set(None);password.set(String::new());confirming.set(false);failure.set(String::new());
                            },{l.t("Cancel")}}
                        }
                    }
                }
            }
        }
    }
}

enum Preview {
    Locked {
        path: PathBuf,
        manifest: Box<bun_transfer::Manifest>,
        bytes: Arc<Vec<u8>>,
    },
    Ready {
        path: PathBuf,
        bundle: Box<PreparedImport>,
    },
}

impl Preview {
    fn snapshot(&self) -> bool {
        match self {
            Self::Locked { .. } => true,
            Self::Ready { bundle, .. } => {
                bundle.manifest.kind == bun_transfer::TransferKind::Snapshot
            }
        }
    }

    fn header(&self, l: super::Language) -> Element {
        let (path, manifest, bundle) = match self {
            Self::Locked { path, manifest, .. } => (path, manifest.as_ref(), None),
            Self::Ready { path, bundle } => (path, &bundle.manifest, Some(bundle)),
        };
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let counts = &manifest.counts;
        let version = manifest.app_version.chars().take(32).collect::<String>();
        let created = time::OffsetDateTime::from_unix_timestamp(manifest.created_at).ok();
        rsx! {
            div {class:"transfer-preview-head",
                span {class:"transfer-file",title:"{path.display()}","{name}"}
                if bundle.is_some() {span {class:"set-status ok",{l.t("Bun {version}").replace("{version}",&version)}}}
                else {span {class:"set-status",{l.t("encrypted")}}}
            }
            div {class:"transfer-meta",
                if let Some(date)=created {span {"{date.date()} {date.hour():02}:{date.minute():02} UTC"}}
                if bundle.is_none() {span {{l.t("Bun {version}").replace("{version}",&version)}}}
                span {{l.n("Tabs: {n}",counts.tabs)}}
                if self.snapshot(){
                    span {{l.n("Cookies: {n}",counts.cookies)}}
                    span {{l.n("Storage files: {n}",counts.storage_files)}}
                }else{span {{l.n("Paused sites: {n}",counts.paused_sites)}}}
                if let Some(data)=bundle {
                    if data.bookmarks.is_some() {span {{l.t("Bookmarks")}}}
                    if data.has_history() {span {{l.t("History")}}}
                    if data.has_downloads() {span {{l.t("Downloads")}}}
                    span {{l.t(match data.settings.ui.sidebar_side {
                        SidebarSide::Top => "Tabs on top", SidebarSide::Left => "Sidebar left", SidebarSide::Right => "Sidebar right"
                    })}}
                }
            }
            if let Some(data)=bundle {
                div {class:"transfer-tabs",
                    for tab in data.session.windows.iter().flat_map(|w|&w.tabs).take(24) {
                        span {class:"transfer-tab",title:"{tab.url}",
                            {(if tab.title.is_empty(){&tab.url}else{&tab.title}).chars().take(160).collect::<String>()}
                        }
                    }
                }
            }
        }
    }
}

async fn transfer(
    state: Signal<State>,
    full: bool,
    save: bool,
    secret: String,
    mut preview: Signal<Option<Preview>>,
    mut options: Signal<ImportOptions>,
) -> Result<Option<TransferNotice>> {
    ensure!(
        !state.read().desktop.db.is_isolated(),
        "Profile transfers are disabled in maximum privacy mode"
    );
    ensure!(
        !full || (!state.read().desktop.ephemeral && (!save || !secret.is_empty())),
        "snapshot password and persistent profile required"
    );
    let root = state.read().desktop.db.root.clone();
    #[cfg(test)]
    let file = root.join(if full { "snapshot.bun" } else { "settings.bun" });
    #[cfg(not(test))]
    let dialog = rfd::FileDialog::new().add_filter("Bun", &["bun"]);
    #[cfg(not(test))]
    let Some(file) = (if save {
        dialog
            .set_file_name(if full { "snapshot.bun" } else { "settings.bun" })
            .save_file()
    } else {
        dialog.pick_file()
    }) else {
        return Ok(None);
    };
    let path = file.display().to_string();
    let pass = (!secret.is_empty()).then_some(secret);
    if save {
        enum Export {
            Saved(TransferNotice),
            Restart(super::restart::Restart),
        }
        let desktop = state.read().desktop.clone();
        let _guard = desktop
            .transferring
            .try_lock()
            .context("another profile transfer is in progress")?;
        let restart = full && !desktop.automated;
        ensure!(
            !restart || !desktop.downloads.busy(),
            "finish current downloads before exporting a snapshot"
        );
        let revision = desktop.db.revision()?;
        let session = desktop.session();
        let sites = if full {
            // Return from the synchronous WebView2 event before querying cookies.
            tokio::task::yield_now().await;
            desktop
                .pages
                .capture_sites(desktop.db.keep_on_exit()?.cookies)
                .await?
        } else {
            Default::default()
        };
        let (staged, file, result) = tokio::task::spawn_blocking(move || -> Result<_> {
            let db = Profile::open(&root)?;
            let bytes = db.export_with_sites(&session, full, pass.as_deref(), &sites)?;
            ensure!(
                bytes.len() <= TRANSFER_LIMIT,
                "transfer file exceeds 128 MiB"
            );
            let counts = bun_transfer::read_manifest(&bytes)
                .map_err(anyhow::Error::msg)?
                .counts;
            let notice = if full {
                TransferNotice::SnapshotSaved {
                    path,
                    cookies: counts.cookies,
                    files: counts.storage_files,
                }
            } else {
                TransferNotice::KeySaved {
                    path,
                    tabs: counts.tabs,
                    paused: counts.paused_sites,
                    bookmarks: if db.keep_on_exit()?.bookmarks {
                        db.bookmarks()?.items.len()
                    } else {
                        0
                    },
                }
            };
            let staged = bun_transfer::stage_file(&file, &bytes).map_err(anyhow::Error::msg)?;
            drop(bytes);
            let result = if restart {
                Export::Restart(super::restart::Restart::prepare(&root, sites, notice)?)
            } else {
                Export::Saved(notice)
            };
            Ok((staged, file, result))
        })
        .await??;
        let digest = match &result {
            Export::Saved(_) => None,
            Export::Restart(next) => Some(next.digest.as_slice()),
        };
        desktop.db.finish_export(revision, staged, &file, digest)?;
        match result {
            Export::Saved(notice) => Ok(Some(notice)),
            Export::Restart(next) => {
                desktop.restart.replace(Some(next));
                desktop.quit(&state.read().window);
                Ok(None)
            }
        }
    } else {
        let item = tokio::task::spawn_blocking(move || -> Result<_> {
            use std::io::Read;
            let mut bytes = Vec::new();
            std::fs::File::open(&file)?
                .take(TRANSFER_LIMIT as u64 + 1)
                .read_to_end(&mut bytes)?;
            ensure!(
                bytes.len() <= TRANSFER_LIMIT,
                "transfer file exceeds 128 MiB"
            );
            let manifest = bun_transfer::read_manifest(&bytes).map_err(anyhow::Error::msg)?;
            ensure!(
                (manifest.kind == bun_transfer::TransferKind::Snapshot) == full,
                "select the matching transfer type"
            );
            if full {
                ensure!(manifest.encrypted, "select an encrypted snapshot");
                Ok(Preview::Locked {
                    path: file,
                    manifest: Box::new(manifest),
                    bytes: Arc::new(bytes),
                })
            } else {
                Ok(Preview::Ready {
                    path: file,
                    bundle: Box::new(PreparedImport::read(&bytes, None)?),
                })
            }
        })
        .await??;
        if let Preview::Ready { bundle, .. } = &item {
            options.set(ImportOptions {
                settings: true,
                bookmarks: bundle.bookmarks.is_some(),
                tabs: if bundle.session.windows.is_empty() {
                    TabImport::Keep
                } else {
                    TabImport::Append
                },
            });
        }
        preview.set(Some(item));
        Ok(None)
    }
}

async fn apply_bundle(
    mut state: Signal<State>,
    mut bundle: PreparedImport,
    backup_password: Option<String>,
    options: ImportOptions,
) -> Result<Option<TransferNotice>> {
    let desktop = state.read().desktop.clone();
    let _guard = desktop
        .transferring
        .try_lock()
        .context("another profile transfer is in progress")?;
    ensure!(
        !desktop.downloads.busy(),
        "finish current downloads before importing"
    );
    let snapshot = bundle.manifest.kind == bun_transfer::TransferKind::Snapshot;
    let mut message = None;
    let mut commit = None;
    let mut restart = None;
    if snapshot {
        ensure!(!desktop.ephemeral, "persistent profile required");
        let password = backup_password.context("backup password required")?;
        tokio::task::yield_now().await;
        let revision = desktop.db.revision()?;
        let sites = desktop
            .pages
            .capture_sites(desktop.db.keep_on_exit()?.cookies)
            .await?;
        let session = desktop.session();
        let folder = desktop.db.root.clone();
        let backup = tokio::task::spawn_blocking(move || {
            Profile::open(&folder)?.backup_before_import(&session, &sites, &password)
        })
        .await??;
        let counts = &bundle.manifest.counts;
        let banner = TransferNotice::Restored {
            tabs: counts.tabs,
            cookies: counts.cookies,
            backup: backup.path().display().to_string(),
        };
        if desktop.automated {
            // An MCP client owns this process and its transport.
            message = Some(banner);
        } else {
            let folder = desktop.db.root.clone();
            let sites = std::mem::take(&mut bundle.sites);
            restart = Some(
                tokio::task::spawn_blocking(move || {
                    super::restart::Restart::prepare(&folder, sites, banner)
                })
                .await??,
            );
        }
        ensure!(
            !desktop.downloads.busy(),
            "finish current downloads before importing"
        );
        commit = Some(SnapshotCommit {
            revision,
            backup,
            restart: restart.as_ref().map(|r| r.digest.as_slice()),
        });
    } else {
        let tabs = bundle.session.tabs_len();
        message = Some(TransferNotice::Applied {
            settings: options.settings,
            bookmarks: bundle
                .bookmarks
                .as_ref()
                .filter(|_| options.bookmarks)
                .map(|b| b.items.len()),
            added: (options.tabs == TabImport::Append).then_some(tabs),
            restored: (options.tabs == TabImport::Replace).then_some(tabs),
        });
    }
    // Parsing, validation and password processing have finished off-thread.
    // Do not yield between checking the revision, committing and updating
    // the windows: their close handlers could otherwise save the old session.
    let (session, sites, recovery) = desktop.db.apply_import(bundle, options, commit)?;
    if let Some(next) = restart {
        desktop.restart.replace(Some(next));
        desktop.quit(&state.read().window);
        // Rotation must finish before the event loop exits.
        if let Some(backup) = recovery {
            desktop.db.rotate_backups(backup)?;
        }
        return Ok(message);
    }
    if let Some(backup) = recovery {
        let folder = desktop.db.root.clone();
        tokio::task::spawn_blocking(move || {
            if let Err(e) = Profile::open(&folder).and_then(|db| db.rotate_backups(backup)) {
                eprintln!("Bun backup rotation: {e}");
            }
        });
    }
    let mut ui = state.write();
    ui.desktop.downloads.reload(&ui.desktop.db)?;
    for change in [Change::Preferences, Change::History, Change::Bookmarks] {
        ui.refresh(change)?;
        ui.notify(change);
    }
    if options.tabs == TabImport::Keep {
        return Ok(message);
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
    Ok(message)
}
