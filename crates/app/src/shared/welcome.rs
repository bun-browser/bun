//! One-time "Welcome to Bam" marker.
//!
//! The fact that the welcome screen has already been shown is stored in the
//! Windows registry (`HKCU\Software\Bam` -> `WelcomeVersion`), **not** in the
//! browser profile. Clearing the profile, resetting settings, importing a
//! snapshot or running `--ephemeral` therefore never brings the welcome screen
//! back; only a fresh installation / Windows user sees it again.

/// Registry value name under `HKCU\Software\Bam`.
const VALUE_NAME: &str = "WelcomeVersion";
/// Current welcome screen revision.
const CURRENT_VERSION: u32 = 1;

#[cfg(target_os = "windows")]
mod imp {
    use super::{CURRENT_VERSION, VALUE_NAME};
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
        HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, REG_DWORD,
    };

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn seen() -> bool {
        let subkey = wide("Software\\Bam");
        let value = wide(VALUE_NAME);
        unsafe {
            let mut key: HKEY = std::ptr::null_mut();
            if RegOpenKeyExW(
                HKEY_CURRENT_USER,
                subkey.as_ptr(),
                0,
                KEY_READ,
                &mut key,
            ) != ERROR_SUCCESS
            {
                return false;
            }
            let mut data: u32 = 0;
            let mut size = std::mem::size_of::<u32>() as u32;
            let mut kind: u32 = 0;
            let rc = RegQueryValueExW(
                key,
                value.as_ptr(),
                std::ptr::null(),
                &mut kind,
                &mut data as *mut u32 as *mut u8,
                &mut size,
            );
            RegCloseKey(key);
            rc == ERROR_SUCCESS && kind == REG_DWORD && data >= CURRENT_VERSION
        }
    }

    pub(super) fn pending() -> bool {
        !seen()
    }

    pub(super) fn mark_shown() {
        let subkey = wide("Software\\Bam");
        let value = wide(VALUE_NAME);
        unsafe {
            let mut key: HKEY = std::ptr::null_mut();
            let mut disposition: u32 = 0;
            let rc = RegCreateKeyExW(
                HKEY_CURRENT_USER,
                subkey.as_ptr(),
                0,
                std::ptr::null(),
                0, // REG_OPTION_NON_VOLATILE
                KEY_SET_VALUE,
                std::ptr::null(),
                &mut key,
                &mut disposition,
            );
            if rc != ERROR_SUCCESS {
                return;
            }
            let data = CURRENT_VERSION;
            RegSetValueExW(
                key,
                value.as_ptr(),
                0,
                REG_DWORD,
                &data as *const u32 as *const u8,
                std::mem::size_of::<u32>() as u32,
            );
            RegCloseKey(key);
        }
    }
}

/// On Linux/Unix the "already shown" marker lives in the per-user config
/// directory (`$XDG_CONFIG_HOME/Bam/welcome-<version>`), outside the browser
/// profile, so clearing/importing a profile never brings the welcome back.
#[cfg(not(target_os = "windows"))]
mod imp {
    use super::CURRENT_VERSION;
    use std::path::PathBuf;

    fn marker_path() -> PathBuf {
        let base = std::env::var_os("XDG_CONFIG_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME")
                    .filter(|v| !v.is_empty())
                    .map(|h| PathBuf::from(h).join(".config"))
            })
            .unwrap_or_else(|| PathBuf::from("."));
        base.join("Bam")
            .join(format!("welcome-{CURRENT_VERSION}"))
    }

    pub(super) fn pending() -> bool {
        !marker_path().exists()
    }

    pub(super) fn mark_shown() {
        let path = marker_path();
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(path, b"shown\n");
    }
}

/// True when this installation has never shown the welcome screen.
pub fn pending() -> bool {
    imp::pending()
}

/// Records that the welcome screen is being shown (persistent across profile
/// cleanup and ephemeral sessions).
pub fn mark_shown() {
    imp::mark_shown();
}
