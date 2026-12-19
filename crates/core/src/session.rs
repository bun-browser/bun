//! Persistent browsing session: open tabs and main-window placement.
//!
//! Stored as JSON (`session.json` in the profile directory). Writes go through
//! a temporary file + rename so a crash during save never leaves a truncated
//! session behind. Anything unreadable or from another format version is
//! treated as "no session".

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

/// Main-window placement in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowState {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub maximized: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    pub version: u32,
    pub window: Option<WindowState>,
    /// Index into `tabs` of the tab that was active.
    pub active: usize,
    pub tabs: Vec<SessionTab>,
}

impl Session {
    pub const VERSION: u32 = 1;

    /// Loads a session. Returns `None` if the file is missing, unreadable,
    /// malformed or has an unsupported version.
    pub fn load(path: &Path) -> Option<Session> {
        let data = std::fs::read(path).ok()?;
        let session: Session = serde_json::from_slice(&data).ok()?;
        if session.version != Self::VERSION {
            return None;
        }
        Some(session)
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

    /// Clamps `active` into range; returns 0 for an empty tab list.
    pub fn clamped_active(&self) -> usize {
        if self.tabs.is_empty() {
            0
        } else {
            self.active.min(self.tabs.len() - 1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn temp_path(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "kaze-session-test-{}-{}-{}",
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

    fn sample() -> Session {
        Session {
            version: Session::VERSION,
            window: Some(WindowState {
                x: 320,
                y: 140,
                w: 1280,
                h: 800,
                maximized: false,
            }),
            active: 1,
            tabs: vec![
                SessionTab {
                    title: "Example Domain".into(),
                    url: "https://example.com/".into(),
                },
                SessionTab {
                    title: "IANA".into(),
                    url: "https://www.iana.org/".into(),
                },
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
    fn save_replaces_existing_file() {
        let path = temp_path("replace");
        sample().save(&path).unwrap();
        let mut second = sample();
        second.tabs.truncate(1);
        second.active = 0;
        second.save(&path).unwrap();
        let loaded = Session::load(&path).unwrap();
        assert_eq!(loaded.tabs.len(), 1);
        assert_eq!(loaded.active, 0);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn active_is_clamped() {
        let mut session = sample();
        session.active = 99;
        assert_eq!(session.clamped_active(), 1);
        session.tabs.clear();
        assert_eq!(session.clamped_active(), 0);
    }
}
