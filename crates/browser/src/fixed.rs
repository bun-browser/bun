//! Select the same private engine for the Dioxus shell, pages and popups,
//! before creating any threads. Setup and development builds use the host loader.
use anyhow::{ensure, Context, Result};
use std::{
    fs,
    io::Cursor,
    path::{Path, PathBuf},
};
use windows::{
    core::{w, PCWSTR},
    Win32::System::LibraryLoader::{FindResourceW, LoadResource, LockResource, SizeofResource},
};

pub fn profile(local: &Path, roaming: &Path) -> Result<PathBuf> {
    if local == roaming || (roaming.try_exists()? && local.try_exists()?) {
        return Ok(roaming.to_owned());
    }
    let parent = local.parent().context("missing local profile parent")?;
    fs::create_dir_all(parent)?;
    // The lightweight installer still opens LocalAppData. Prepare its alias
    // before moving any data. Never take over an existing directory or link.
    let temp = tempfile::tempdir_in(parent)?;
    let alias = temp.path().join("default");
    if junction::create(roaming, &alias).is_err() || local.is_symlink() {
        return Ok(if roaming.try_exists()? {
            roaming
        } else {
            local
        }
        .to_owned());
    }
    if !roaming.try_exists()? && local.try_exists()? {
        fs::create_dir_all(roaming.parent().context("missing profile parent")?)?;
        // A locked profile or redirected AppData on another volume must not
        // turn into an empty profile or a partial copy of a live SQLite WAL.
        if fs::rename(local, roaming).is_err() && !roaming.try_exists()? {
            return Ok(local.to_owned());
        }
    }
    fs::create_dir_all(roaming)?;
    if !local.try_exists()? {
        fs::rename(alias, local).or_else(|e| if local.is_dir() { Ok(()) } else { Err(e) })?;
    }
    Ok(roaming.to_owned())
}

fn payload() -> Result<&'static [u8]> {
    // SAFETY: RT_RCDATA (10) is in this executable, mapped until process exit.
    unsafe {
        let resource = FindResourceW(None, w!("BUNWEBVIEW"), PCWSTR(10 as *const u16));
        let size = SizeofResource(None, resource) as usize;
        ensure!(size > 0, "missing WebView2 resource");
        let ptr = LockResource(LoadResource(None, resource)?);
        ensure!(!ptr.is_null(), "cannot read WebView2 resource");
        Ok(std::slice::from_raw_parts(ptr.cast(), size))
    }
}

fn ready(path: &Path, hash: &str) -> bool {
    fs::read_to_string(path.join("ready")).is_ok_and(|s| s == hash)
        && [
            "msedgewebview2.exe",
            "msedge.dll",
            "msedge_renderer.dll",
            "icudtl.dat",
            "resources.pak",
        ]
        .iter()
        .all(|name| path.join(name).is_file())
}

pub fn prepare() -> Result<()> {
    let Some(version) = option_env!("BUN_FIXED_VERSION") else {
        ensure!(
            cfg!(any(debug_assertions, bun_setup)),
            "missing Fixed Version"
        );
        wry::webview_version().context("Install or repair Microsoft Edge WebView2 Runtime")?;
        return Ok(());
    };
    let hash = option_env!("BUN_FIXED_HASH").context("missing engine checksum")?;
    let base = dirs::data_local_dir()
        .context("missing LocalAppData")?
        .join("Bun/Fixed");
    let path = base.join(version);
    if !ready(&path, hash) {
        fs::create_dir_all(&base)?;
        let lock = fs::File::create(base.join("extract.lock"))?;
        lock.lock()?;
        if !ready(&path, hash) {
            let bytes = payload()?;
            let digest = ring::digest::digest(&ring::digest::SHA256, bytes);
            ensure!(
                bun_transfer::to_hex(digest.as_ref()) == hash,
                "damaged WebView2 archive"
            );
            let tmp = tempfile::tempdir_in(&base)?;
            sevenz_rust2::decompress(Cursor::new(bytes), tmp.path())?;
            // Microsoft's required AppContainer read/execute grants for
            // unpackaged Win32 apps on Windows 10. Never grant profile access.
            use std::os::windows::process::CommandExt;
            let acl =
                PathBuf::from(std::env::var_os("SystemRoot").context("missing Windows directory")?)
                    .join("System32/icacls.exe");
            let status = std::process::Command::new(acl)
                .arg(tmp.path())
                .args([
                    "/grant",
                    "*S-1-15-2-2:(OI)(CI)(RX)",
                    "*S-1-15-2-1:(OI)(CI)(RX)",
                    "/Q",
                ])
                .creation_flags(0x08000000) // CREATE_NO_WINDOW
                .stdout(std::process::Stdio::null())
                .status()?;
            ensure!(status.success(), "could not grant WebView2 sandbox access");
            fs::write(tmp.path().join("ready"), hash)?;
            ensure!(ready(tmp.path(), hash), "incomplete WebView2");
            if path.try_exists()? {
                fs::remove_dir_all(&path)?;
            }
            fs::rename(tmp.path(), &path)?;
        }
    }
    std::env::set_var("WEBVIEW2_BROWSER_EXECUTABLE_FOLDER", &path);
    std::env::remove_var("WEBVIEW2_USER_DATA_FOLDER");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installed_and_portable_copies_share_the_migrated_profile() {
        let home = tempfile::tempdir().unwrap();
        let local = home.path().join("Local/default");
        let roaming = home.path().join("Roaming/default");
        std::fs::create_dir_all(local.join("web")).unwrap();
        std::fs::write(local.join("bun.sqlite3"), b"existing").unwrap();
        assert_eq!(profile(&local, &roaming).unwrap(), roaming);
        assert!(roaming.join("web").is_dir());
        assert_eq!(
            local.canonicalize().unwrap(),
            roaming.canonicalize().unwrap()
        );
        std::fs::write(local.join("bun.sqlite3"), b"updated").unwrap();
        assert_eq!(profile(&local, &roaming).unwrap(), roaming);
        assert_eq!(
            std::fs::read(roaming.join("bun.sqlite3")).unwrap(),
            b"updated"
        );
    }

    #[test]
    fn fresh_profile_is_also_reachable_from_the_installed_copy() {
        let home = tempfile::tempdir().unwrap();
        let local = home.path().join("Local/default");
        let roaming = home.path().join("Roaming/default");
        assert_eq!(profile(&local, &roaming).unwrap(), roaming);
        assert_eq!(
            local.canonicalize().unwrap(),
            roaming.canonicalize().unwrap()
        );
    }

    #[test]
    fn independent_existing_profiles_are_never_merged() {
        let home = tempfile::tempdir().unwrap();
        let local = home.path().join("Local/default");
        let roaming = home.path().join("Roaming/default");
        std::fs::create_dir_all(&roaming).unwrap();
        std::fs::write(roaming.join("bun.sqlite3"), b"existing").unwrap();
        std::fs::create_dir_all(&local).unwrap();
        std::fs::write(local.join("bun.sqlite3"), b"other").unwrap();
        assert_eq!(profile(&local, &roaming).unwrap(), roaming);
        assert_eq!(
            std::fs::read(roaming.join("bun.sqlite3")).unwrap(),
            b"existing"
        );
        assert_eq!(std::fs::read(local.join("bun.sqlite3")).unwrap(), b"other");
    }

    #[test]
    fn partial_extraction_is_never_selected() {
        let cache = tempfile::tempdir().unwrap();
        std::fs::write(cache.path().join("msedgewebview2.exe"), b"stub").unwrap();
        assert!(!ready(cache.path(), "a"));
        std::fs::write(cache.path().join("ready"), "a").unwrap();
        assert!(!ready(cache.path(), "a"));
    }
}
