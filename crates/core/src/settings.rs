//! Per-profile browser settings, persisted as `settings.json` in the profile
//! directory (atomic write: tmp file + rename, like the session).

use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

/// Which window edge the sidebar is attached to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum SidebarSide {
    #[default]
    Left,
    Right,
}

/// Allowed range for [`UiState::sidebar_width`] in CSS pixels.
pub const SIDEBAR_WIDTH_RANGE: (u16, u16) = (180, 480);
/// Allowed range for [`UiState::toolbar_height`] in CSS pixels.
pub const TOOLBAR_HEIGHT_RANGE: (u16, u16) = (36, 64);
/// Allowed range for [`UiState::tab_height`] in CSS pixels.
pub const TAB_HEIGHT_RANGE: (u16, u16) = (28, 48);

/// Visual layout preferences, editable live from the in-browser "Customize"
/// panel. Values are in CSS pixels and scaled by the window DPI on the Rust
/// side when computing content-browser rectangles.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct UiState {
    pub sidebar_side: SidebarSide,
    pub sidebar_width: u16,
    pub toolbar_height: u16,
    pub tab_height: u16,
    /// Pin the compact Shield widget to the bottom of the sidebar. Off by
    /// default: the shield lives in the Widgets panel and as a small badge.
    pub sidebar_shield_widget: bool,
}

impl Default for UiState {
    fn default() -> Self {
        Self {
            sidebar_side: SidebarSide::Left,
            sidebar_width: 256,
            toolbar_height: 44,
            tab_height: 36,
            sidebar_shield_widget: false,
        }
    }
}

impl UiState {
    /// Clamps every numeric field into its supported range.
    pub fn sanitized(mut self) -> Self {
        self.sidebar_width = self
            .sidebar_width
            .clamp(SIDEBAR_WIDTH_RANGE.0, SIDEBAR_WIDTH_RANGE.1);
        self.toolbar_height = self
            .toolbar_height
            .clamp(TOOLBAR_HEIGHT_RANGE.0, TOOLBAR_HEIGHT_RANGE.1);
        self.tab_height = self.tab_height.clamp(TAB_HEIGHT_RANGE.0, TAB_HEIGHT_RANGE.1);
        self
    }
}

/// Settings for one profile. Unknown/missing fields fall back to defaults, so
/// adding new settings never invalidates an existing file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Master switch for the ad/tracker shield.
    pub adblock_enabled: bool,
    /// Site keys (see `bam_core::url::site_key_of`) where the shield is paused.
    pub disabled_sites: Vec<String>,
    /// Block cookies whose site differs from the top-level page's site.
    pub block_third_party_cookies: bool,
    /// Send `DNT: 1` and `Sec-GPC: 1` headers with requests.
    pub send_dnt: bool,
    /// Layout / appearance preferences.
    pub ui: UiState,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            adblock_enabled: true,
            disabled_sites: Vec::new(),
            block_third_party_cookies: true,
            send_dnt: true,
            ui: UiState::default(),
        }
    }
}

impl Settings {
    /// Loads settings; a missing, unreadable or malformed file yields defaults.
    pub fn load(path: &Path) -> Settings {
        std::fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Settings>(&bytes).ok())
            .map(|settings: Settings| Settings {
                ui: settings.ui.sanitized(),
                ..settings
            })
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
            "bam-settings-test-{}-{}-{}",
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
        let mut s = Settings::default();
        s.adblock_enabled = false;
        assert!(!s.shield_enabled_for_site("example.com"));
    }

    #[test]
    fn ui_state_is_clamped_and_round_trips_as_camel_case() {
        let raw = r#"{"sidebarSide":"right","sidebarWidth":9999,"toolbarHeight":5,"tabHeight":100,"sidebarShieldWidget":true}"#;
        let ui: UiState = serde_json::from_str(raw).unwrap();
        assert_eq!(ui.sidebar_side, SidebarSide::Right);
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
        assert_eq!(s.ui.sidebar_side, SidebarSide::Left);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
}
