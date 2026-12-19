//! Per-profile browser settings, persisted as `settings.json` in the profile
//! directory (atomic write: tmp file + rename, like the session).

use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

/// Settings for one profile. Unknown/missing fields fall back to defaults, so
/// adding new settings never invalidates an existing file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Master switch for the ad/tracker shield.
    pub adblock_enabled: bool,
    /// Site keys (see `bam_core::url::site_key_of`) where the shield is paused.
    pub disabled_sites: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            adblock_enabled: true,
            disabled_sites: Vec::new(),
        }
    }
}

impl Settings {
    /// Loads settings; a missing, unreadable or malformed file yields defaults.
    pub fn load(path: &Path) -> Settings {
        std::fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Settings>(&bytes).ok())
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
    fn defaults_enable_the_shield() {
        let s = Settings::default();
        assert!(s.adblock_enabled);
        assert!(s.disabled_sites.is_empty());
        assert!(s.shield_enabled_for_site("example.com"));
    }

    #[test]
    fn round_trip_and_missing_file() {
        let path = temp_path("roundtrip");
        assert_eq!(Settings::load(&path), Settings::default());
        let mut s = Settings::default();
        s.toggle_site("example.com");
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
}
