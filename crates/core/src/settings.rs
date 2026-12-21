//! Per-profile browser settings, persisted as `settings.json` in the profile
//! directory (atomic write: tmp file + rename, like the session).

use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

/// Where the tabs live: a classic horizontal strip on top, or a vertical
/// sidebar attached to the left/right window edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum SidebarSide {
    /// Classic browsers: horizontal tab strip across the top (default).
    #[default]
    Top,
    Left,
    Right,
}

/// Surface finish of the browser chrome (toolbar, sidebar, dialogs, menus).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum SurfaceStyle {
    /// Flat, quiet surfaces without gradients or glossy effects (default).
    #[default]
    Matte,
    /// Translucent frosted surfaces with blurred layers.
    Glass,
    /// Soft pastel palette; combined with [`PastelMode`] light/dark.
    Pastel,
    /// Matte base with fine ribbed texture and subtle grain.
    Ribbed,
}

/// Base palette for the `Pastel` surface finish.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum PastelMode {
    #[default]
    Light,
    Dark,
}

/// Default accent color (soft periwinkle blue).
pub const DEFAULT_ACCENT_COLOR: &str = "#9db8ff";

/// Default UI language: follow the operating system / Chromium locale.
pub const DEFAULT_LANGUAGE: &str = "system";

/// The 30 supported UI/documentation locales (the 30 most widely used
/// languages of the world, matching `assets/locales`).
pub const SUPPORTED_LANGUAGES: [&str; 30] = [
    "en", "zh-CN", "hi", "es", "ar", "fr", "bn", "ru", "pt-BR", "ur", "id", "de", "ja", "sw", "mr",
    "te", "tr", "ta", "ko", "vi", "fa", "it", "th", "pl", "uk", "nl", "ms", "fil", "gu", "kn",
];

/// Normalises a language preference: `system`, a supported locale code
/// (case-insensitive), or a common alias (`zh-TW` -> `zh-CN`, `pt-PT` ->
/// `pt-BR`, `tl` -> `fil`). Unknown values fall back to `system`.
pub fn normalize_language(input: &str) -> String {
    let text = input.trim().replace('_', "-");
    if text.is_empty() || text.eq_ignore_ascii_case(DEFAULT_LANGUAGE) {
        return DEFAULT_LANGUAGE.to_string();
    }
    for code in SUPPORTED_LANGUAGES {
        if code.eq_ignore_ascii_case(&text) {
            return code.to_string();
        }
    }
    let lower = text.to_ascii_lowercase();
    if lower == "zh" || lower.starts_with("zh-") {
        return "zh-CN".to_string();
    }
    if lower == "pt" || lower.starts_with("pt-") {
        return "pt-BR".to_string();
    }
    if lower == "tl" || lower.starts_with("tl-") || lower == "filipino" {
        return "fil".to_string();
    }
    if lower == "in" || lower == "id-id" {
        return "id".to_string();
    }
    DEFAULT_LANGUAGE.to_string()
}

/// Search engine used by the address bar for non-URL queries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum SearchEngine {
    #[default]
    Google,
    DuckDuckGo,
    Startpage,
    Swisscows,
    Perplexity,
    YahooJapan,
}

impl SearchEngine {
    /// Human-readable name (settings UI / status messages).
    pub const fn name(&self) -> &'static str {
        match self {
            SearchEngine::Google => "Google",
            SearchEngine::DuckDuckGo => "DuckDuckGo",
            SearchEngine::Startpage => "Startpage",
            SearchEngine::Swisscows => "Swisscows",
            SearchEngine::Perplexity => "Perplexity",
            SearchEngine::YahooJapan => "Yahoo! JAPAN",
        }
    }

    /// URL prefix (query string encoded and appended by `bun_core::url`).
    pub const fn search_prefix(&self) -> &'static str {
        match self {
            SearchEngine::Google => "https://www.google.com/search?q=",
            SearchEngine::DuckDuckGo => "https://duckduckgo.com/?q=",
            SearchEngine::Startpage => "https://www.startpage.com/sp/search?query=",
            SearchEngine::Swisscows => "https://swisscows.com/en/web?query=",
            SearchEngine::Perplexity => "https://www.perplexity.ai/search?q=",
            SearchEngine::YahooJapan => "https://search.yahoo.co.jp/search?p=",
        }
    }
}

/// Normalises a user supplied accent color: `#rgb` / `#rrggbb` (case
/// insensitive) become lowercase `#rrggbb`; anything else falls back to the
/// default accent.
pub fn normalize_accent_color(input: &str) -> String {
    let text = input.trim();
    let Some(hex) = text.strip_prefix('#') else {
        return DEFAULT_ACCENT_COLOR.to_string();
    };
    let hex = hex.trim();
    if !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return DEFAULT_ACCENT_COLOR.to_string();
    }
    match hex.len() {
        3 => {
            let mut out = String::from("#");
            for ch in hex.chars() {
                let lower = ch.to_ascii_lowercase();
                out.push(lower);
                out.push(lower);
            }
            out
        }
        6 => format!("#{}", hex.to_ascii_lowercase()),
        _ => DEFAULT_ACCENT_COLOR.to_string(),
    }
}

/// Allowed range for [`UiState::sidebar_width`] in CSS pixels.
pub const SIDEBAR_WIDTH_RANGE: (u16, u16) = (180, 480);
/// Allowed range for [`UiState::toolbar_height`] in CSS pixels.
pub const TOOLBAR_HEIGHT_RANGE: (u16, u16) = (36, 64);
/// Allowed range for [`UiState::tab_height`] in CSS pixels.
pub const TAB_HEIGHT_RANGE: (u16, u16) = (28, 48);

/// Visual layout preferences, editable live from the Settings panel (opened
/// with the "⋮" button). Values are in CSS pixels and scaled by the window DPI
/// on the Rust side when computing content-browser rectangles.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct UiState {
    /// `Top` = classic horizontal tab strip above the toolbar (default);
    /// `Left` / `Right` = vertical sidebar on that edge.
    pub sidebar_side: SidebarSide,
    /// Width of the vertical sidebar (ignored in `Top` mode).
    pub sidebar_width: u16,
    pub toolbar_height: u16,
    /// Row height of a tab in a vertical sidebar, or height of the tab strip
    /// in `Top` mode.
    pub tab_height: u16,
    /// Pin the compact Shield widget to the bottom of the sidebar (side modes).
    /// Off by default: the shield lives in Settings → Widgets and as a badge.
    pub sidebar_shield_widget: bool,
    /// Show the "+" new-tab button next to the tab list.
    pub show_new_tab_button: bool,
    /// Put the "+ New tab" button at the bottom of the sidebar instead of
    /// above the tab list (sidebar layouts; ignored in Top mode).
    pub new_tab_button_bottom: bool,
    /// Keep tab close buttons visible all the time (otherwise they show on
    /// hover and on the active tab).
    pub always_show_tab_close: bool,
    /// Show the soft red heart button that opens the support dialog
    /// (Bitcoin / Ethereum addresses). Can be hidden by the user.
    pub show_support_button: bool,
    /// Accent color as lowercase `#rrggbb`.
    pub accent_color: String,
    /// Surface finish: matte (default), glass, pastel, ribbed.
    pub surface_style: SurfaceStyle,
    /// Light/dark base when `surface_style` is `Pastel`.
    pub pastel_mode: PastelMode,
}

impl Default for UiState {
    fn default() -> Self {
        Self {
            sidebar_side: SidebarSide::Top,
            sidebar_width: 256,
            toolbar_height: 44,
            tab_height: 36,
            sidebar_shield_widget: false,
            show_new_tab_button: true,
            new_tab_button_bottom: false,
            always_show_tab_close: false,
            show_support_button: true,
            accent_color: DEFAULT_ACCENT_COLOR.to_string(),
            surface_style: SurfaceStyle::Matte,
            pastel_mode: PastelMode::Light,
        }
    }
}

impl UiState {
    /// Clamps every numeric field into its supported range and normalises the
    /// accent color.
    pub fn sanitized(mut self) -> Self {
        self.sidebar_width = self
            .sidebar_width
            .clamp(SIDEBAR_WIDTH_RANGE.0, SIDEBAR_WIDTH_RANGE.1);
        self.toolbar_height = self
            .toolbar_height
            .clamp(TOOLBAR_HEIGHT_RANGE.0, TOOLBAR_HEIGHT_RANGE.1);
        self.tab_height = self
            .tab_height
            .clamp(TAB_HEIGHT_RANGE.0, TAB_HEIGHT_RANGE.1);
        self.accent_color = normalize_accent_color(&self.accent_color);
        self
    }
}

/// DNS-over-HTTPS provider preset. `Custom` uses [`NetworkSettings::doh_url`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum DohProvider {
    /// Quad9 (9.9.9.9) — privacy/security oriented resolver with malware filtering.
    #[default]
    Quad9,
    /// Cloudflare (1.1.1.1) — fast, unfiltered resolver.
    Cloudflare,
    /// Google Public DNS (dns.google).
    Google,
    /// User-provided HTTPS DoH endpoint.
    Custom,
}

impl DohProvider {
    /// Stable identifier used in logs and UI status.
    pub const fn id(&self) -> &'static str {
        match self {
            DohProvider::Quad9 => "quad9",
            DohProvider::Cloudflare => "cloudflare",
            DohProvider::Google => "google",
            DohProvider::Custom => "custom",
        }
    }
}

/// Validates and normalises a custom DoH endpoint. Only `https://` URLs with
/// a host are accepted; anything else returns an empty string.
pub fn normalize_doh_url(input: &str) -> String {
    let text = input.trim();
    if text.is_empty() || text.len() > 512 {
        return String::new();
    }
    if text.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return String::new();
    }
    let Some(rest) = text.strip_prefix("https://") else {
        return String::new();
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    if host.is_empty() || host.starts_with(':') || host.contains('@') {
        return String::new();
    }
    text.to_string()
}

/// Network / DNS privacy preferences (DNS-over-HTTPS via Bun's local router).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct NetworkSettings {
    /// Resolve site hostnames through DNS-over-HTTPS instead of the system DNS.
    pub doh_enabled: bool,
    /// Selected DoH provider (Quad9 by default).
    pub doh_provider: DohProvider,
    /// Custom `https://` DoH endpoint (only for `DohProvider::Custom`).
    pub doh_url: String,
    /// Never fall back to system DNS when DoH fails/returns an error.
    pub doh_strict: bool,
    /// Route all browser and internal traffic through the bundled Tor helper
    /// (IP hiding, kill switch: no direct connections while enabled).
    pub tor_enabled: bool,
}

impl Default for NetworkSettings {
    fn default() -> Self {
        Self {
            // External resolvers require an explicit choice in this profile.
            doh_enabled: false,
            doh_provider: DohProvider::Quad9,
            doh_url: String::new(),
            doh_strict: false,
            tor_enabled: false,
        }
    }
}

impl NetworkSettings {
    /// Normalises persisted values and drops an unusable custom endpoint.
    pub fn sanitized(mut self) -> Self {
        self.doh_url = normalize_doh_url(&self.doh_url);
        if self.doh_provider == DohProvider::Custom && self.doh_url.is_empty() {
            self.doh_provider = DohProvider::Quad9;
        }
        self
    }
}

/// Validates an update feed URL (platform manifest, e.g. `latest-linux.json`).
/// Only `https://` URLs with a host are accepted; anything else returns an
/// empty string (use the built-in feed).
pub fn normalize_update_url(input: &str) -> String {
    let text = input.trim();
    if text.is_empty() || text.len() > 512 {
        return String::new();
    }
    if text.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return String::new();
    }
    let Some(rest) = text.strip_prefix("https://") else {
        return String::new();
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    if host.is_empty() || host.starts_with(':') || host.contains('@') {
        return String::new();
    }
    text.to_string()
}

/// In-browser updater preferences.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct UpdateSettings {
    /// `https://` URL of the platform update manifest. Empty means the
    /// built-in release feed compiled into the browser.
    pub feed_url: String,
}

impl UpdateSettings {
    pub fn sanitized(mut self) -> Self {
        self.feed_url = normalize_update_url(&self.feed_url);
        self
    }
}

/// One user-provided remote filter list (Shield → Custom lists).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CustomList {
    pub url: String,
    pub enabled: bool,
}

impl Default for CustomList {
    fn default() -> Self {
        Self {
            url: String::new(),
            enabled: true,
        }
    }
}

/// Settings for one profile. Unknown/missing fields fall back to defaults, so
/// adding new settings never invalidates an existing file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Master switch for the ad/tracker shield.
    pub adblock_enabled: bool,
    /// Site keys (see `bun_core::url::site_key_of`) where the shield is paused.
    pub disabled_sites: Vec<String>,
    /// Bundled filter list file names (in the `lists/` directory) that the
    /// user switched off (e.g. `easyprivacy.txt`).
    pub disabled_lists: Vec<String>,
    /// The user's own filter rules ("My filters"), one rule per line.
    pub custom_filters: String,
    /// User-provided remote filter lists.
    pub custom_lists: Vec<CustomList>,
    /// Block cookies whose site differs from the top-level page's site.
    pub block_third_party_cookies: bool,
    /// Send `DNT: 1` and `Sec-GPC: 1` headers with requests.
    pub send_dnt: bool,
    /// Layout / appearance preferences.
    pub ui: UiState,
    /// Search engine used by the omnibox (Google by default).
    pub search_engine: SearchEngine,
    /// Ask where to save each download (native Save dialog). When off, files
    /// are saved automatically to the user's Downloads folder.
    pub downloads_ask: bool,
    /// UI and documentation language: `system` or one of
    /// [`SUPPORTED_LANGUAGES`].
    pub language: String,
    /// DNS-over-HTTPS / network privacy settings.
    pub network: NetworkSettings,
    /// In-browser updater settings.
    pub updates: UpdateSettings,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            adblock_enabled: true,
            disabled_sites: Vec::new(),
            disabled_lists: Vec::new(),
            custom_filters: String::new(),
            custom_lists: Vec::new(),
            block_third_party_cookies: true,
            send_dnt: true,
            ui: UiState::default(),
            search_engine: SearchEngine::Google,
            downloads_ask: true,
            language: DEFAULT_LANGUAGE.to_string(),
            network: NetworkSettings::default(),
            updates: UpdateSettings::default(),
        }
    }
}

impl Settings {
    pub fn sanitized(self) -> Self {
        Self {
            ui: self.ui.sanitized(),
            language: normalize_language(&self.language),
            network: self.network.sanitized(),
            updates: self.updates.sanitized(),
            ..self
        }
    }

    /// Loads settings; a missing, unreadable or malformed file yields defaults.
    pub fn load(path: &Path) -> Settings {
        std::fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Settings>(&bytes).ok())
            .map(Settings::sanitized)
            .unwrap_or_default()
    }

    /// Atomically writes the settings (`settings.json.tmp` -> rename).
    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_vec_pretty(self).map_err(io::Error::other)?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, &json)?;
        std::fs::rename(&tmp, path)
    }

    pub fn is_site_disabled(&self, site: &str) -> bool {
        self.disabled_sites.iter().any(|disabled| disabled == site)
    }

    /// Whether the shield should be active for pages of `site`.
    pub fn shield_enabled_for_site(&self, site: &str) -> bool {
        self.adblock_enabled && !self.is_site_disabled(site)
    }

    /// Flips the shield for `site`; returns whether it is now enabled there.
    pub fn toggle_site(&mut self, site: &str) -> bool {
        if let Some(pos) = self.disabled_sites.iter().position(|s| s == site) {
            self.disabled_sites.remove(pos);
            true
        } else {
            self.disabled_sites.push(site.to_string());
            self.disabled_sites.sort();
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn temp_path(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "bun-settings-test-{}-{}-{}",
            std::process::id(),
            name,
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("settings.json")
    }

    #[test]
    fn defaults_enable_the_shield_and_privacy() {
        let s = Settings::default();
        assert!(s.adblock_enabled);
        assert!(s.disabled_sites.is_empty());
        assert!(s.block_third_party_cookies);
        assert!(s.send_dnt);
        assert_eq!(s.ui, UiState::default());
        assert!(s.shield_enabled_for_site("example.com"));
        assert_eq!(s.search_engine, SearchEngine::Google);
        assert!(s.downloads_ask);
        assert_eq!(s.language, "system");
        assert_eq!(SUPPORTED_LANGUAGES.len(), 30);
        assert_eq!(normalize_language("RU"), "ru");
        assert_eq!(normalize_language("zh-TW"), "zh-CN");
        assert_eq!(normalize_language("pt_PT"), "pt-BR");
        assert_eq!(normalize_language("tl"), "fil");
        assert_eq!(normalize_language("klingon"), "system");
        assert_eq!(normalize_language(""), "system");
        assert!(
            !s.network.doh_enabled,
            "a new profile must not opt in to an external resolver"
        );
        assert_eq!(s.network.doh_provider, DohProvider::Quad9);
        assert!(!s.network.doh_strict);
        assert!(s.network.doh_url.is_empty());
        assert_eq!(
            normalize_doh_url("https://dns.example/dns-query"),
            "https://dns.example/dns-query"
        );
        assert_eq!(normalize_doh_url("http://dns.example/dns-query"), "");
        assert_eq!(
            normalize_doh_url(" https://dns.example/q "),
            "https://dns.example/q"
        );
        assert_eq!(normalize_doh_url("https://"), "");
        let custom = NetworkSettings {
            doh_provider: DohProvider::Custom,
            doh_url: "http://bad".into(),
            ..NetworkSettings::default()
        }
        .sanitized();
        assert_eq!(custom.doh_provider, DohProvider::Quad9);
        assert!(custom.doh_url.is_empty());
        assert!(s.disabled_lists.is_empty());
        assert!(s.custom_filters.is_empty());
        assert!(s.custom_lists.is_empty());
        let custom = CustomList::default();
        assert!(custom.enabled);
        assert!(custom.url.is_empty());
    }

    #[test]
    fn search_engines_serialise_and_build_prefixes() {
        let engines = [
            (
                SearchEngine::Google,
                "google",
                "https://www.google.com/search?q=",
            ),
            (
                SearchEngine::DuckDuckGo,
                "duckDuckGo",
                "https://duckduckgo.com/?q=",
            ),
            (
                SearchEngine::Startpage,
                "startpage",
                "https://www.startpage.com/sp/search?query=",
            ),
            (
                SearchEngine::Swisscows,
                "swisscows",
                "https://swisscows.com/en/web?query=",
            ),
            (
                SearchEngine::Perplexity,
                "perplexity",
                "https://www.perplexity.ai/search?q=",
            ),
            (
                SearchEngine::YahooJapan,
                "yahooJapan",
                "https://search.yahoo.co.jp/search?p=",
            ),
        ];
        for (engine, id, prefix) in engines {
            assert_eq!(serde_json::to_string(&engine).unwrap(), format!("\"{id}\""));
            assert_eq!(engine.search_prefix(), prefix);
            assert!(!engine.name().is_empty());
        }
        let s = Settings {
            search_engine: SearchEngine::YahooJapan,
            ..Settings::default()
        };
        let json = serde_json::to_vec(&s).unwrap();
        assert!(String::from_utf8_lossy(&json).contains("\"search_engine\":\"yahooJapan\""));
        assert_eq!(
            serde_json::from_slice::<Settings>(&json)
                .unwrap()
                .search_engine,
            SearchEngine::YahooJapan
        );
    }

    #[test]
    fn round_trip_and_missing_file() {
        let path = temp_path("roundtrip");
        assert_eq!(Settings::load(&path), Settings::default());
        let mut s = Settings::default();
        s.toggle_site("example.com");
        s.ui.sidebar_side = SidebarSide::Right;
        s.ui.sidebar_width = 300;
        s.ui.sidebar_shield_widget = true;
        s.language = "ja".into();
        s.network.doh_provider = DohProvider::Cloudflare;
        s.network.doh_strict = true;
        s.save(&path).unwrap();
        assert_eq!(Settings::load(&path), s);
        assert!(!path.with_extension("json.tmp").exists());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn corrupt_file_falls_back_to_defaults() {
        let path = temp_path("corrupt");
        std::fs::write(&path, b"{oops").unwrap();
        assert_eq!(Settings::load(&path), Settings::default());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn partial_file_uses_defaults_for_missing_fields() {
        let path = temp_path("partial");
        std::fs::write(&path, br#"{"disabled_sites":["example.org"]}"#).unwrap();
        let s = Settings::load(&path);
        assert!(s.adblock_enabled);
        assert!(s.is_site_disabled("example.org"));
        assert!(!s.shield_enabled_for_site("example.org"));
        assert!(s.shield_enabled_for_site("example.com"));
        assert!(s.block_third_party_cookies);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn toggle_site_flips_and_keeps_list_sorted() {
        let mut s = Settings::default();
        assert!(!s.toggle_site("zeta.example"));
        assert!(!s.toggle_site("alpha.example"));
        assert_eq!(s.disabled_sites, vec!["alpha.example", "zeta.example"]);
        assert!(s.toggle_site("zeta.example"));
        assert_eq!(s.disabled_sites, vec!["alpha.example"]);
        assert!(s.shield_enabled_for_site("zeta.example"));
        assert!(!s.shield_enabled_for_site("alpha.example"));
    }

    #[test]
    fn master_switch_disables_everywhere() {
        let s = Settings {
            adblock_enabled: false,
            ..Settings::default()
        };
        assert!(!s.shield_enabled_for_site("example.com"));
    }

    #[test]
    fn ui_state_is_clamped_and_round_trips_as_camel_case() {
        let raw = r#"{"sidebarSide":"right","sidebarWidth":9999,"toolbarHeight":5,"tabHeight":100,"sidebarShieldWidget":true}"#;
        let ui: UiState = serde_json::from_str(raw).unwrap();
        assert_eq!(ui.sidebar_side, SidebarSide::Right);
        // Missing appearance switches fall back to their defaults.
        assert!(ui.show_new_tab_button);
        assert!(!ui.new_tab_button_bottom);
        assert!(!ui.always_show_tab_close);
        assert!(ui.show_support_button);
        assert!(serde_json::to_string(&UiState::default())
            .unwrap()
            .contains("\"newTabButtonBottom\":false"));
        assert!(serde_json::to_string(&UiState::default())
            .unwrap()
            .contains("\"showSupportButton\":true"));
        let with_bottom = UiState {
            new_tab_button_bottom: true,
            show_support_button: false,
            ..UiState::default()
        };
        let bottom_json = serde_json::to_string(&with_bottom).unwrap();
        assert!(
            bottom_json.contains("\"newTabButtonBottom\":true"),
            "{bottom_json}"
        );
        assert!(
            bottom_json.contains("\"showSupportButton\":false"),
            "{bottom_json}"
        );
        // Hiding the support button survives sanitization/serialization.
        let hidden = with_bottom.clone().sanitized();
        assert!(!hidden.show_support_button);
        assert_eq!(
            serde_json::from_str::<UiState>(&bottom_json).unwrap(),
            with_bottom
        );
        let clamped = ui.clone().sanitized();
        assert_eq!(clamped.sidebar_width, SIDEBAR_WIDTH_RANGE.1);
        assert_eq!(clamped.toolbar_height, TOOLBAR_HEIGHT_RANGE.0);
        assert_eq!(clamped.tab_height, TAB_HEIGHT_RANGE.1);
        assert!(clamped.sidebar_shield_widget);
        let json = serde_json::to_string(&clamped).unwrap();
        assert!(json.contains("\"sidebarSide\":\"right\""), "{json}");
        assert!(json.contains("\"sidebarWidth\":480"), "{json}");
        assert_eq!(serde_json::from_str::<UiState>(&json).unwrap(), clamped);
    }

    #[test]
    fn out_of_range_ui_file_is_clamped_on_load() {
        let path = temp_path("clamp");
        std::fs::write(&path, br#"{"ui":{"sidebarWidth":10,"toolbarHeight":500}}"#).unwrap();
        let s = Settings::load(&path);
        assert_eq!(s.ui.sidebar_width, SIDEBAR_WIDTH_RANGE.0);
        assert_eq!(s.ui.toolbar_height, TOOLBAR_HEIGHT_RANGE.1);
        // Missing sidebar position falls back to the classic top tab strip.
        assert_eq!(s.ui.sidebar_side, SidebarSide::Top);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn theme_defaults_and_accent_normalisation() {
        let ui = UiState::default();
        assert_eq!(ui.accent_color, "#9db8ff");
        assert_eq!(ui.surface_style, SurfaceStyle::Matte);
        assert_eq!(ui.pastel_mode, PastelMode::Light);
        assert_eq!(normalize_accent_color("# ABC "), "#aabbcc");
        assert_eq!(normalize_accent_color("#FF8800"), "#ff8800");
        assert_eq!(normalize_accent_color("red"), DEFAULT_ACCENT_COLOR);
        assert_eq!(normalize_accent_color("#12345"), DEFAULT_ACCENT_COLOR);
        assert_eq!(normalize_accent_color("#gggggg"), DEFAULT_ACCENT_COLOR);
        let bad = UiState {
            accent_color: "nope".into(),
            surface_style: SurfaceStyle::Pastel,
            pastel_mode: PastelMode::Dark,
            ..UiState::default()
        };
        let clean = bad.sanitized();
        assert_eq!(clean.accent_color, DEFAULT_ACCENT_COLOR);
        assert_eq!(clean.surface_style, SurfaceStyle::Pastel);
        assert_eq!(clean.pastel_mode, PastelMode::Dark);

        let json = serde_json::to_string(&UiState::default()).unwrap();
        assert!(json.contains("\"accentColor\":\"#9db8ff\""), "{json}");
        assert!(json.contains("\"surfaceStyle\":\"matte\""), "{json}");
        assert!(json.contains("\"pastelMode\":\"light\""), "{json}");
        assert!(!json.contains("showBookmarksBar"), "{json}");
        assert_eq!(
            serde_json::to_string(&SurfaceStyle::Ribbed).unwrap(),
            "\"ribbed\""
        );
        assert_eq!(
            serde_json::to_string(&SurfaceStyle::Glass).unwrap(),
            "\"glass\""
        );
    }

    #[test]
    fn locale_catalogs_cover_all_supported_languages() {
        use std::collections::BTreeSet;
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/locales");
        let en: serde_json::Map<String, serde_json::Value> =
            serde_json::from_slice(&std::fs::read(dir.join("en.json")).unwrap()).unwrap();
        assert_eq!(SUPPORTED_LANGUAGES.len(), 30);
        let mut files: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|entry| {
                let path = entry.ok()?.path();
                if path.extension().and_then(|ext| ext.to_str()) == Some("json") {
                    Some(path.file_stem()?.to_string_lossy().to_string())
                } else {
                    None
                }
            })
            .collect();
        files.sort();
        let mut expected: Vec<String> = SUPPORTED_LANGUAGES
            .iter()
            .map(|code| code.to_string())
            .collect();
        expected.sort();
        assert_eq!(
            files, expected,
            "locale files must match SUPPORTED_LANGUAGES"
        );

        fn placeholders(text: &str) -> BTreeSet<String> {
            let mut out = BTreeSet::new();
            let mut rest = text;
            while let Some(start) = rest.find('{') {
                let after = &rest[start + 1..];
                let Some(end) = after.find('}') else {
                    break;
                };
                let name = &after[..end];
                if !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                    out.insert(name.to_string());
                }
                rest = &after[end + 1..];
            }
            out
        }

        // The brand is the standalone token "Bun" (also "Bun's", "Bun."), not
        // English words that merely start with those letters (e.g. "Bundled").
        fn contains_bun_brand(text: &str) -> bool {
            text.match_indices("Bun").any(|(i, _)| {
                let before = text[..i].chars().next_back();
                let after = text[i + 3..].chars().next();
                !before.is_some_and(|c| c.is_ascii_alphabetic())
                    && !after.is_some_and(|c| c.is_ascii_alphabetic())
            })
        }

        for code in SUPPORTED_LANGUAGES {
            let raw = std::fs::read_to_string(dir.join(format!("{code}.json"))).unwrap();
            let map: serde_json::Map<String, serde_json::Value> =
                serde_json::from_str(&raw).unwrap_or_else(|err| panic!("{code}: {err}"));
            assert_eq!(map.len(), en.len(), "{code}: key count");
            for (key, en_value) in &en {
                let text = map
                    .get(key)
                    .and_then(|value| value.as_str())
                    .unwrap_or_else(|| panic!("{code}: missing string key {key:?}"));
                let source = en_value.as_str().unwrap();
                assert!(
                    !text.trim().is_empty(),
                    "{code}: empty translation for {key:?}"
                );
                assert!(
                    !text.contains("QZX"),
                    "{code}: leaked mask token in {key:?}"
                );
                assert_eq!(
                    placeholders(text),
                    placeholders(source),
                    "{code}: placeholders differ for {key:?}"
                );
                if key == "Shield" {
                    assert_eq!(text, "Shield", "{code}: Shield must stay the feature name");
                }
                if contains_bun_brand(source) {
                    assert!(
                        contains_bun_brand(text),
                        "{code}: Bun brand missing in {key:?}: {text}"
                    );
                }
                if key == "New tab" && code != "en" {
                    assert_ne!(text, source, "{code}: New tab is untranslated");
                }
            }
        }
    }

    #[test]
    fn sidebar_side_serialises_as_camel_case_and_defaults_to_top() {
        assert_eq!(SidebarSide::default(), SidebarSide::Top);
        assert_eq!(serde_json::to_string(&SidebarSide::Top).unwrap(), "\"top\"");
        assert_eq!(
            serde_json::to_string(&SidebarSide::Left).unwrap(),
            "\"left\""
        );
        assert_eq!(
            serde_json::to_string(&SidebarSide::Right).unwrap(),
            "\"right\""
        );
        assert_eq!(
            serde_json::from_str::<SidebarSide>("\"top\"").unwrap(),
            SidebarSide::Top
        );
    }
}
