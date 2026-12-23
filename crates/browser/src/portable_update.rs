//! A verified portable EXE updates the running copy without invoking Setup.
use anyhow::{ensure, Context, Result};
use std::{
    ffi::OsString,
    fs::File,
    io::{self, Write},
    os::windows::ffi::OsStringExt,
    path::PathBuf,
    process::Command,
};
use windows::{
    core::{w, Owned, PCWSTR, PWSTR},
    Win32::{
        Foundation::WAIT_OBJECT_0,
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
    ensure!(
        !target.is_symlink() && target.is_file(),
        "invalid Bun executable"
    );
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
    let restart = next.persist(&target).map_err(|e| e.error).and_then(|()| {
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
