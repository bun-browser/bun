//! Persistent browsing session: open windows with their tabs and placement.
//!
//! Stored as JSON (`session.json` in the profile directory). Version 2 stores
//! a list of windows, each with its own tab list, active tab and placement.
//! Version 1 files (single window at the top level) are still read and are
//! migrated to the new shape on load. Writes go through a temporary file +
//! rename so a crash during save never leaves a truncated session behind.

use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

/// One saved tab. Only what is needed to show a tab as "sleeping" and load it
/// on demand: the browser itself is never restored, only its URL.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionTab {
    pub title: String,
    pub url: String,
}

/// Window placement in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowState {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub maximized: bool,
}

/// One saved browser window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionWindow {
    pub window: Option<WindowState>,
    /// Index into `tabs` of the tab that was active.
    pub active: usize,
    pub tabs: Vec<SessionTab>,
}

impl Default for SessionWindow {
    fn default() -> Self {
        Self {
            window: None,
            active: 0,
            tabs: Vec::new(),
        }
    }
}

impl SessionWindow {
    /// Clamps `active` into range; returns 0 for an empty tab list.
    pub fn clamped_active(&self) -> usize {
        if self.tabs.is_empty() {
            0
        } else {
            self.active.min(self.tabs.len() - 1)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    pub version: u32,
    #[serde(default)]
    pub windows: Vec<SessionWindow>,
}

/// Version 1 layout: a single window at the top level.
#[derive(Debug, Deserialize)]
struct SessionV1 {
    #[allow(dead_code)]
    version: u32,
    window: Option<WindowState>,
    active: usize,
    #[serde(default)]
    tabs: Vec<SessionTab>,
}

impl Session {
    pub const VERSION: u32 = 2;

    /// Loads a session. Returns `None` if the file is missing, unreadable,
    /// malformed or has an unsupported version. Version 1 files become a
    /// single-window v2 session.
    pub fn load(path: &Path) -> Option<Session> {
        let data = std::fs::read(path).ok()?;
        let value: serde_json::Value = serde_json::from_slice(&data).ok()?;
        let version = value.get("version")?.as_u64()?;
        match version {
            1 => {
                let v1: SessionV1 = serde_json::from_value(value).ok()?;
                Some(Session {
                    version: Self::VERSION,
                    windows: vec![SessionWindow {
                        window: v1.window,
                        active: v1.active,
                        tabs: v1.tabs,
                    }],
                })
            }
            2 => {
                let mut session: Session = serde_json::from_value(value).ok()?;
                session.version = Self::VERSION;
                Some(session)
            }
            _ => None,
        }
    }

    /// Atomically writes the session (`session.json.tmp` -> rename).
    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_vec_pretty(self).map_err(io::Error::other)?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, &json)?;
        std::fs::rename(&tmp, path)
    }

    /// Total number of tabs across all saved windows.
    pub fn tabs_len(&self) -> usize {
        self.windows.iter().map(|w| w.tabs.len()).sum()
    }

    /// All saved tabs of all windows, in window order.
    pub fn all_tabs(&self) -> Vec<SessionTab> {
        self.windows
            .iter()
            .flat_map(|w| w.tabs.iter().cloned())
            .collect()
    }

    /// The first window, if any (used where only one set of tabs is needed).
    pub fn primary(&self) -> Option<&SessionWindow> {
        self.windows.first()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn temp_path(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "bam-session-test-{}-{}-{}",
            std::process::id(),
            name,
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("session.json")
    }

    fn sample_window(active: usize, tabs: &[(&str, &str)], x: i32) -> SessionWindow {
        SessionWindow {
            window: Some(WindowState {
                x,
                y: 140,
                w: 1280,
                h: 800,
                maximized: false,
            }),
            active,
            tabs: tabs
                .iter()
                .map(|(title, url)| SessionTab {
                    title: title.to_string(),
                    url: url.to_string(),
                })
                .collect(),
        }
    }

    fn sample() -> Session {
        Session {
            version: Session::VERSION,
            windows: vec![
                sample_window(
                    1,
                    &[
                        ("Example", "https://example.com/"),
                        ("Rust", "https://www.rust-lang.org/"),
                    ],
                    320,
                ),
                sample_window(0, &[("Bam", "https://bam.example/")], 400),
            ],
        }
    }

    #[test]
    fn round_trip() {
        let path = temp_path("roundtrip");
        let session = sample();
        session.save(&path).unwrap();
        assert_eq!(Session::load(&path), Some(session));
        // The temporary file must not be left behind.
        assert!(!path.with_extension("json.tmp").exists());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn missing_file_is_none() {
        let path = temp_path("missing");
        assert_eq!(Session::load(&path), None);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn corrupt_json_is_none() {
        let path = temp_path("corrupt");
        std::fs::write(&path, b"{ not json").unwrap();
        assert_eq!(Session::load(&path), None);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn other_versions_are_ignored() {
        let path = temp_path("version");
        let mut session = sample();
        session.version = 999;
        std::fs::write(&path, serde_json::to_vec(&session).unwrap()).unwrap();
        assert_eq!(Session::load(&path), None);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn version_1_is_migrated_to_one_window() {
        let path = temp_path("v1");
        let v1 = r#"{
            "version": 1,
            "window": { "x": 10, "y": 20, "w": 1280, "h": 800, "maximized": true },
            "active": 1,
            "tabs": [
                { "title": "Example", "url": "https://example.com/" },
                { "title": "Rust", "url": "https://www.rust-lang.org/" }
            ]
        }"#;
        std::fs::write(&path, v1).unwrap();
        let loaded = Session::load(&path).unwrap();
        assert_eq!(loaded.version, 2);
        assert_eq!(loaded.windows.len(), 1);
        let window = &loaded.windows[0];
        assert_eq!(window.active, 1);
        assert_eq!(window.tabs.len(), 2);
        assert_eq!(window.tabs[1].title, "Rust");
        let placement = window.window.unwrap();
        assert_eq!((placement.x, placement.w, placement.maximized), (10, 1280, true));
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn save_replaces_existing_file() {
        let path = temp_path("replace");
        sample().save(&path).unwrap();
        let mut second = sample();
        second.windows.truncate(1);
        second.windows[0].tabs.truncate(1);
        second.windows[0].active = 0;
        second.save(&path).unwrap();
        let loaded = Session::load(&path).unwrap();
        assert_eq!(loaded.windows.len(), 1);
        assert_eq!(loaded.windows[0].tabs.len(), 1);
        assert_eq!(loaded.windows[0].active, 0);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn active_is_clamped() {
        let mut window = sample_window(0, &[("A", "https://a/"), ("B", "https://b/")], 0);
        window.active = 99;
        assert_eq!(window.clamped_active(), 1);
        window.tabs.clear();
        assert_eq!(window.clamped_active(), 0);
    }

    #[test]
    fn helpers_count_and_flatten_tabs() {
        let session = sample();
        assert_eq!(session.tabs_len(), 3);
        let urls: Vec<String> = session.all_tabs().into_iter().map(|t| t.url).collect();
        assert_eq!(
            urls,
            vec![
                "https://example.com/",
                "https://www.rust-lang.org/",
                "https://bam.example/"
            ]
        );
        assert_eq!(session.primary().unwrap().tabs.len(), 2);
    }
}
