//! The normal sections and search results use the same labels, hints and controls.
use super::{Section, KEYBOARD, LANGUAGES};
use crate::ui::Language;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Control {
    Locale,
    Engine,
    Theme,
    Layout,
    Width,
    ToolbarHeight,
    TabHeight,
    NewTabButton,
    NewTabBottom,
    AlwaysClose,
    Support,
    Reset,
    Widget,
    Pin,
    Shield,
    Lists,
    Cookies,
    Retention,
    Signals,
    WebRtc,
    Filters,
    Permissions,
    Ephemeral,
    Network,
    Shortcut(&'static str),
    Link(Section),
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Item {
    pub control: Control,
    pub label: &'static str,
    pub hint: &'static str,
    keywords: &'static str,
}

const fn item(
    control: Control,
    label: &'static str,
    hint: &'static str,
    keywords: &'static str,
) -> Item {
    Item {
        control,
        label,
        hint,
        keywords,
    }
}

use Control::*;
use Section::{Appearance, General, Privacy, Widgets};

const GROUPS: &[(Section, &str, &[Item])] = &[
    (General, "Language", &[item(Locale, "Language",
        "Interface and guide language. Arabic, Urdu and Persian use a right-to-left layout.",
        "language locale english chinese hindi spanish arabic french bengali russian portuguese urdu indonesian german japanese swahili marathi telugu turkish tamil korean vietnamese persian italian thai polish ukrainian dutch malay filipino gujarati kannada")]),
    (General, "Search", &[item(Engine, "Search engine",
        "Used by the address bar when the input is not a URL",
        "search engine google duckduckgo startpage swisscows perplexity yahoo japan web search")]),
    (Appearance, "Color & finish", &[item(Theme, "Theme",
        "Accent color and surface finish of the browser chrome",
        "accent color theme style matte glass pastel ribbed texture finish palette")]),
    (Appearance, "Layout", &[item(Layout, "Sidebar position",
        "Classic tabs on top, or a sidebar on the left / right edge",
        "top classic tabs horizontal left right side placement layout")]),
    (Appearance, "Sidebar", &[item(Width, "Sidebar width",
        "Width of the vertical sidebar — or drag its inner edge in the window",
        "size wide narrow resize drag")]),
    (Appearance, "Top bar & tabs", &[
        item(ToolbarHeight, "Toolbar height", "Height of the top bar with navigation and the address field", "top bar address size"),
        item(TabHeight, "Tab height", "Row height in a vertical sidebar, or height of the top tab strip", "tabs size rows strip"),
    ]),
    (Appearance, "Tabs", &[
        item(NewTabButton, "Show the new tab button", "Show the + button next to the tab list", "plus add create tab button"),
        item(NewTabBottom, "New tab button at the bottom", "Place the + New tab button at the bottom of the sidebar (sidebar layouts)", "plus add create tab button bottom lower sidebar down"),
        item(AlwaysClose, "Always show tab close buttons", "Otherwise they appear on hover and on the active tab", "close x button hover tabs"),
    ]),
    (Appearance, "Interface", &[item(Support, "Show support button",
        "support.buttonHint",
        "support donate donation bitcoin btc ethereum eth usdt tether bnb smart chain bep-20 bep20 bsc crypto heart tip")]),
    (Appearance, "Reset", &[item(Reset, "Restore default layout",
        "Tabs on top (classic) · toolbar 44 px · tabs 36 px", "reset defaults restore")]),
    (Widgets, "Shield", &[item(Widget, "Shield", "", "shield blocking requests ads trackers widget counter pause")]),
    (Widgets, "Sidebar", &[item(Pin, "Pin Shield to the sidebar", "Keep the compact shield widget at the bottom of the sidebar", "widget shield pinned sidebar")]),
    (Privacy, "Keep on exit", &[item(Retention, "Keep on exit",
        "Bun deletes unchecked data when you close the last window. New .bun files omit it, including recovery copies. Existing files are unchanged.",
        "save clear close cookies history passwords bookmarks downloads tabs при закрытии сохранять история пароли закладки вкладки куки")]),
    (Privacy, "Shield", &[
        item(Shield, "Block ads & trackers", "Master switch for the shield on every site", "adblock shield pause everywhere"),
        item(Lists, "Filter lists & My filters", "Bundled lists, your own uBlock-compatible rules, custom lists and the element picker", "filter lists my filters custom rules scriptlets redirects easylist easyprivacy ublock picker block element zapper"),
    ]),
    (Privacy, "Protections", &[
        #[cfg(not(target_os = "macos"))]
        item(Cookies, "Block third-party cookies", "", "cookies tracking"),
        #[cfg(not(target_os = "macos"))]
        item(Signals, "Send tracking opt-out signals", "DNT: 1 · Sec-GPC: 1", "do not track gpc dnt"),
        #[cfg(not(target_os = "macos"))]
        item(WebRtc, "WebRTC IP leaks", "", "webrtc ip leak udp ice"),
        item(Filters, "Ad & tracker filters", "EasyList, EasyPrivacy and uBlock Origin lists", "adblock easylist easyprivacy ublock filters"),
        item(Permissions, "Site permissions", "Camera, microphone, location, notifications", "camera mic geolocation notifications"),
        item(Ephemeral, "Ephemeral profile", "--ephemeral", "private incognito temporary clean maximum privacy максимальная приватность"),
    ]),
    (Privacy, "Network & DNS", &[item(Network, "Secure DNS (DoH)",
        "Resolve hostnames over HTTPS (DNS-over-HTTPS) through Bun's local router. Protects DNS queries from your network provider; it does not hide your IP address.",
        "doh dns https quad9 cloudflare google secure dns network resolver privacy strict custom tor socks5")]),
];

fn shortcut_keywords(label: &str) -> &'static str {
    match label {
        "New tab" => "create open",
        "New window" => "window open",
        "Focus address field" => "omnibox url search",
        "Reload page" => "refresh f5",
        "Reload page (alternate)" => "refresh",
        "Next / previous tab" => "cycle switch",
        "Switch to tab 1–9" => "select",
        "Back" | "Forward" => "history",
        "History" => "library visits",
        "Downloads" => "files save",
        "Bookmarks" => "bookmark panel popup",
        "Open settings" => "preferences",
        "Find in page" => "search text",
        "Find next match" => "find next",
        "Find previous match" => "find previous",
        "Block element" => "picker shield hide",
        "Fullscreen" => "full screen",
        "Close panel / leave address field" => "escape dismiss",
        "Exit" => "quit close",
        _ => "",
    }
}

pub(super) struct Group {
    pub section: Section,
    pub heading: &'static str,
    pub items: Vec<Item>,
}

pub(super) fn groups(selected: Option<Section>, lang: Language, query: &str) -> Vec<Group> {
    let query = query.trim().to_lowercase();
    let matches =
        |s: &str| s.to_lowercase().contains(&query) || lang.t(s).to_lowercase().contains(&query);
    let mut groups = Vec::new();
    let mut add = |section: Section, heading: &'static str, rows: &[Item]| {
        if selected.is_some_and(|s| s != section) {
            return;
        }
        let items: Vec<_> = rows
            .iter()
            .copied()
            .filter(|row| {
                query.is_empty()
                    || matches(row.label)
                    || matches(row.hint)
                    || row.keywords.contains(&query)
                    || match row.control {
                        Locale => LANGUAGES.iter().any(|(_, name)| matches(name)),
                        Theme => ["Matte", "Glass", "Pastel", "Ribbed", "Accent color"]
                            .iter()
                            .any(|s| matches(s)),
                        Layout => ["Top tabs", "Sidebar left", "Sidebar right"]
                            .iter()
                            .any(|s| matches(s)),
                        Network => [
                            "DNS-over-HTTPS provider",
                            "Strict mode (never fall back to system DNS)",
                            "Custom DoH URL",
                        ]
                        .iter()
                        .any(|s| matches(s)),
                        Shortcut(keys) => matches(keys),
                        _ => false,
                    }
            })
            .collect();
        if !items.is_empty() {
            groups.push(Group {
                section,
                heading,
                items,
            });
        }
    };
    for &(section, heading, rows) in GROUPS {
        add(section, heading, rows);
    }
    if selected.is_none_or(|s| s == Section::Shortcuts) {
        let keys: Vec<_> = KEYBOARD
            .iter()
            .map(|&(label, keys)| item(Shortcut(keys), label, "", shortcut_keywords(label)))
            .collect();
        add(Section::Shortcuts, "Keyboard", &keys);
    }
    // Keep password inputs and update/download state in their own panels.
    if !query.is_empty() {
        use Section::{About, Help, Transfer};
        add(
            Privacy,
            Privacy.label(),
            &[
                item(
                    Link(Privacy),
                    "Passwords",
                    "Encrypted sync",
                    "vault login password manager import csv chrome firefox pairing lan пароли импорт логины синхронизация",
                ),
                item(
                    Link(Privacy),
                    "Phishing protection",
                    "PhishTank",
                    "safe browsing phishing антифишинг",
                ),
            ],
        );
        add(
            About,
            "About",
            &[
                item(Link(About), "Version", "", env!("CARGO_PKG_VERSION")),
                item(
                    Link(About),
                    "About",
                    "Check for updates",
                    "mcp profile logs licenses default browser",
                ),
            ],
        );
        add(
            Transfer,
            Transfer.label(),
            &[
                item(
                    Link(Transfer),
                    "Settings key",
                    "Import key…",
                    "export .bun bookmarks",
                ),
                item(
                    Link(Transfer),
                    "Full snapshot",
                    "Import snapshot…",
                    "export history downloads password",
                ),
            ],
        );
        add(
            Help,
            Help.label(),
            &[item(
                Link(Help),
                Help.label(),
                "docs.faq.title",
                "guide support",
            )],
        );
    }
    groups
}

impl Section {
    pub fn matches(self, language: Language, query: &str) -> bool {
        let query = query.trim().to_lowercase();
        language.t(self.label()).to_lowercase().contains(&query)
            || !groups(Some(self), language, &query).is_empty()
    }
}
