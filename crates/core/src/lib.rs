//! Core domain logic for Bun: profile locations, settings, and (from M1 on)
//! the tab/session model and privacy policy types.
//!
//! This crate is deliberately free of CEF and Win32 dependencies so it can be
//! unit-tested anywhere and reused by a future Linux backend.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub mod assets;
pub mod library;
pub mod session;
pub mod settings;
pub mod url;

/// Human-readable application name (window titles, profile directory).
pub const APP_NAME: &str = "Bun";

/// Prefix for every profile directory on disk.
pub const APP_DIR: &str = "Bun";

/// Directories belonging to a single profile.
///
/// `cache` is what CEF should use as its `cache_path` (HTTP cache, code cache,
/// GPU cache). `data` is the profile root for persistent storage. Keeping both
/// under one directory makes "wipe this profile" a single `remove_dir_all`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfilePaths {
    pub root: PathBuf,
    pub cache: PathBuf,
    pub data: PathBuf,
    pub logs: PathBuf,
}

impl ProfilePaths {
    /// Builds the layout for a named profile below `base`.
    ///
    /// Example: `base = C:\Users\x\AppData\Local`, `profile = "default"` gives
    /// `...\AppData\Local\Bun\profiles\default\{cache,data,logs}`.
    pub fn under(base: impl AsRef<Path>, profile: &str) -> Self {
        let root = base.as_ref().join(APP_DIR).join("profiles").join(profile);
        Self {
            cache: root.join("cache"),
            data: root.join("data"),
            logs: root.join("logs"),
            root,
        }
    }

    /// The persistent profile used for normal browsing.
    pub fn default_profile() -> Self {
        Self::under(default_base_dir(), "default")
    }

    /// Creates all profile directories if they do not exist yet.
    pub fn ensure(&self) -> std::io::Result<()> {
        for dir in [&self.root, &self.cache, &self.data, &self.logs] {
            std::fs::create_dir_all(dir)?;
        }
        Ok(())
    }

    /// Location of the persisted browsing session (tabs + window placement).
    pub fn session_file(&self) -> PathBuf {
        self.root.join("session.json")
    }

    /// Location of the per-profile settings (shield state, paused sites, ...).
    pub fn settings_file(&self) -> PathBuf {
        self.root.join("settings.json")
    }

    /// The profile directory used by this process (normally the persistent
    /// default profile; a temporary directory for `--ephemeral` sessions).
    pub fn active() -> &'static ProfilePaths {
        ACTIVE_PROFILE.get_or_init(ProfilePaths::default_profile)
    }

    /// Selects the active profile. Only the first call has an effect (must
    /// happen before anything reads [`ProfilePaths::active`]).
    pub fn set_active(paths: ProfilePaths) {
        let _ = ACTIVE_PROFILE.set(paths);
    }
}

/// Process-wide active profile (see [`ProfilePaths::active`]).
static ACTIVE_PROFILE: OnceLock<ProfilePaths> = OnceLock::new();

/// Platform-appropriate base directory for per-user application data.
fn default_base_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("XDG_DATA_HOME")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        })
        .or_else(|| {
            std::env::var_os("HOME")
                .filter(|v| !v.is_empty())
                .map(|h| PathBuf::from(h).join(".local").join("share"))
        })
        .unwrap_or_else(std::env::temp_dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_is_nested_under_base() {
        let base = PathBuf::from(r"C:\Users\test\AppData\Local");
        let p = ProfilePaths::under(&base, "default");
        assert_eq!(p.root, base.join("Bun").join("profiles").join("default"));
        assert_eq!(p.cache, p.root.join("cache"));
        assert_eq!(p.data, p.root.join("data"));
        assert_eq!(p.logs, p.root.join("logs"));
    }

    #[test]
    fn profiles_are_isolated_from_each_other() {
        let base = std::env::temp_dir();
        let a = ProfilePaths::under(&base, "default");
        let b = ProfilePaths::under(&base, "ephemeral");
        assert_ne!(a.root, b.root);
        assert!(!b.cache.starts_with(&a.root));
    }

    #[test]
    fn ensure_creates_every_directory() {
        let base = std::env::temp_dir().join(format!(
            "bun-core-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let p = ProfilePaths::under(&base, "unit");
        p.ensure().expect("ensure() must create profile dirs");
        assert!(p.root.is_dir());
        assert!(p.cache.is_dir());
        assert!(p.data.is_dir());
        assert!(p.logs.is_dir());
        let _ = std::fs::remove_dir_all(&base);
    }
}
