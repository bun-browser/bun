//! A verified portable EXE updates the running copy without invoking Setup.
use anyhow::{ensure, Context, Result};
use std::{
    ffi::OsString,
    fs::{File, Metadata},
    io::{self, Write},
    os::windows::ffi::OsStringExt,
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};
use windows::{
    core::{w, Owned, PCWSTR, PWSTR},
    Win32::{
        Foundation::{
            ERROR_ACCESS_DENIED, ERROR_LOCK_VIOLATION, ERROR_SHARING_VIOLATION, WAIT_OBJECT_0,
            WIN32_ERROR,
        },
        System::{
            LibraryLoader::{FindResourceW, LoadLibraryExW, LOAD_LIBRARY_AS_DATAFILE_EXCLUSIVE},
            Threading::{
                OpenProcess, QueryFullProcessImageNameW, WaitForSingleObject, PROCESS_NAME_WIN32,
                PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
            },
        },
    },
};

pub fn apply() -> Result<()> {
    let mut args = std::env::args_os().skip(2);
    let pid = args
        .next()
        .context("missing PID")?
        .to_string_lossy()
        .parse::<u32>()?;
    let profile = PathBuf::from(args.next().context("missing profile")?);
    ensure!(
        profile.is_absolute() && args.next().is_none(),
        "invalid update arguments"
    );
    let mut path = vec![0; 32768];
    let mut len = path.len() as u32;
    // Derive the target from a live process, never from a supplied path.
    // Keep that handle through the wait so PID reuse cannot redirect it.
    let process = unsafe {
        let process = Owned::new(OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            false,
            pid,
        )?);
        QueryFullProcessImageNameW(
            *process,
            PROCESS_NAME_WIN32,
            PWSTR(path.as_mut_ptr()),
            &mut len,
        )?;
        // Inspect only resources. Do not execute code from the target.
        let module = Owned::new(LoadLibraryExW(
            PCWSTR(path.as_ptr()),
            None,
            LOAD_LIBRARY_AS_DATAFILE_EXCLUSIVE,
        )?);
        let marker = FindResourceW(Some(*module), w!("BUNWEBVIEW"), PCWSTR(10 as *const u16));
        ensure!(!marker.is_invalid(), "target is not portable Bun");
        process
    };
    let target = PathBuf::from(OsString::from_wide(&path[..len as usize]));
    let original = target.symlink_metadata()?;
    ensure!(original.is_file(), "invalid Bun executable");
    let mut source = File::open(std::env::current_exe()?)?;
    // Copy before signalling readiness. A full drive or a read-only folder
    // must not close the current browser. Persist on the destination volume.
    let mut next = tempfile::NamedTempFile::new_in(target.parent().context("missing folder")?)?;
    ensure!(
        io::copy(&mut source, &mut next)? == source.metadata()?.len(),
        "short update copy"
    );
    next.as_file().sync_all()?;
    let next = next.into_temp_path();
    io::stdout().write_all(b"1")?;
    io::stdout().flush()?;
    // SAFETY: the owned process handle is still open and has SYNCHRONIZE access.
    ensure!(
        unsafe { WaitForSingleObject(*process, 60_000) } == WAIT_OBJECT_0,
        "Bun is still running"
    );
    // A second profile can keep the original locked. Starting that version
    // again would immediately retry the same automatic update.
    let restart = replace(next, &target, &original).and_then(|()| {
        Command::new(&target)
            .arg("--profile-dir")
            .arg(profile)
            .spawn()
    });
    if let Err(error) = restart {
        rfd::MessageDialog::new()
            .set_title("Bun Browser")
            .set_description(format!(
                "Закройте остальные окна Bun и откройте файл снова.\nClose other Bun windows and reopen the file.\n他の Bun ウィンドウを閉じ、もう一度起動してください。\n\n{}\n{error}",
                target.display()
            ))
            .set_level(rfd::MessageLevel::Error)
            .show();
        return Err(error.into());
    }
    Ok(())
}

fn replace(mut next: tempfile::TempPath, target: &Path, original: &Metadata) -> io::Result<()> {
    // Windows can keep the image mapped briefly after the process is signalled.
    // Retry just the atomic move, never the download or the relaunch.
    let mut retries = 50;
    loop {
        let current = target.symlink_metadata()?;
        if !current.is_file()
            || current.len() != original.len()
            || current.modified()? != original.modified()?
            || current.created()? != original.created()?
        {
            return Err(io::Error::other("Bun executable changed during update"));
        }
        let Err(e) = next.persist(target) else {
            return Ok(());
        };
        let code = e.error.raw_os_error().map(|n| WIN32_ERROR(n as u32));
        if retries == 0
            || !matches!(
                code,
                Some(ERROR_ACCESS_DENIED | ERROR_SHARING_VIOLATION | ERROR_LOCK_VIOLATION)
            )
        {
            return Err(e.error);
        }
        retries -= 1;
        next = e.path;
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::windows::fs::OpenOptionsExt, thread};

    #[test]
    fn portable_update_survives_a_brief_lock_after_exit() {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().join("My Bun.exe");
        fs::write(&app, b"old").unwrap();
        let next = tempfile::NamedTempFile::new_in(dir.path())
            .unwrap()
            .into_temp_path();
        fs::write(&next, b"new").unwrap();
        let lock = File::options().read(true).share_mode(1).open(&app).unwrap();
        thread::scope(|s| {
            s.spawn(move || {
                thread::sleep(Duration::from_millis(150));
                drop(lock);
            });
            replace(next, &app, &app.metadata().unwrap()).unwrap();
        });
        assert_eq!(fs::read(&app).unwrap(), b"new");
    }

    #[test]
    fn portable_update_keeps_a_file_changed_during_shutdown() {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().join("My Bun.exe");
        fs::write(&app, b"old").unwrap();
        let next = tempfile::NamedTempFile::new_in(dir.path())
            .unwrap()
            .into_temp_path();
        let staged = next.to_path_buf();
        let original = app.metadata().unwrap();
        fs::write(&app, b"old changed").unwrap();
        replace(next, &app, &original).unwrap_err();
        assert_eq!(fs::read(&app).unwrap(), b"old changed");
        assert!(!staged.exists());
    }
}
