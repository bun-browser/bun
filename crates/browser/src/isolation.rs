//! A lease lives next to the engine directory so that retries cannot remove
//! the ownership marker while the WebView process still holds a file open.
use anyhow::{ensure, Result};
use std::{
    fs::{self, File},
    path::{Path, PathBuf},
};

const PREFIX: &str = "bun-private-v2-";
const LEASE: &str = ".bun-lease";

pub struct PrivateDir {
    lease: File,
    root: tempfile::TempDir,
    data: PathBuf,
}

impl PrivateDir {
    pub fn create() -> Result<Self> {
        Self::under(&std::env::temp_dir())
    }

    fn under(base: &Path) -> Result<Self> {
        let mut builder = tempfile::Builder::new();
        builder.prefix(PREFIX).rand_bytes(16);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            builder.permissions(fs::Permissions::from_mode(0o700));
        }
        let root = builder.tempdir_in(base)?;
        let lease = File::create_new(root.path().join(LEASE))?;
        lease.try_lock()?;
        let data = root.path().join("data");
        fs::create_dir(&data)?;
        ensure!(
            data.is_absolute(),
            "temporary profile requires an absolute path"
        );
        Ok(Self { lease, root, data })
    }

    pub fn path(&self) -> &Path {
        &self.data
    }

    pub(crate) fn cleanup(self) {
        let path = self.root.keep();
        crate::ui::remove_private_profile(&self.data);
        drop(self.lease);
        if !self.data.exists() {
            let _ = fs::remove_file(path.join(LEASE));
            let _ = fs::remove_dir(path);
        }
    }
}

pub fn cleanup_abandoned() {
    reap(&std::env::temp_dir());
}

fn reap(base: &Path) {
    let Ok(items) = base.read_dir() else { return };
    for item in items.flatten() {
        let name = item.file_name();
        if !name
            .to_str()
            .and_then(|n| n.strip_prefix(PREFIX))
            .is_some_and(|s| s.len() == 16 && s.bytes().all(|c| c.is_ascii_alphanumeric()))
            || !item.file_type().is_ok_and(|t| t.is_dir())
        {
            continue;
        }
        let root = item.path();
        let marker = root.join(LEASE);
        if !marker.symlink_metadata().is_ok_and(|m| m.is_file()) {
            continue;
        }
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::fs::MetadataExt;
            // SAFETY: geteuid has no preconditions.
            if !item
                .metadata()
                .is_ok_and(|m| m.uid() == unsafe { libc::geteuid() } && m.mode() & 0o077 == 0)
            {
                continue;
            }
        }
        let Ok(lease) = File::options().write(true).open(&marker) else {
            continue;
        };
        if lease.try_lock().is_err() {
            continue;
        }
        let data = root.join("data");
        if data.symlink_metadata().is_ok_and(|m| m.is_dir()) && fs::remove_dir_all(&data).is_ok() {
            drop(lease);
            let _ = fs::remove_file(marker);
            let _ = fs::remove_dir(root);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_unavailable_root_and_reaps_only_abandoned_directories() {
        let base = tempfile::tempdir().unwrap();
        let other = base.path().join("bun-private-unrelated");
        fs::create_dir(&other).unwrap();
        let file = other.join("file");
        fs::write(&file, b"preserve").unwrap();
        assert!(PrivateDir::under(&file).is_err());
        let dir = PrivateDir::under(base.path()).unwrap();
        fs::write(dir.path().join("secret"), b"marker").unwrap();
        reap(base.path());
        assert!(dir.path().join("secret").exists());
        let path = dir.path().to_owned();
        // Simulate process exit without running the directory destructor.
        drop(dir.lease);
        let _ = dir.root.keep();
        reap(base.path());
        assert!(!path.exists());
        assert!(file.exists());
    }
}
