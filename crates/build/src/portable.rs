//! Run on an isolated Windows desktop with trusted release artifacts.
use crate::{
    desktop::{close, exited, window},
    pe,
};
use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use std::{
    fs,
    io::Read,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT},
    System::Threading::*,
};
use wmi::{COMLibrary, WMIConnection};

fn completed(mut child: Child, seconds: u32) -> Result<bool> {
    if !exited(&child, seconds) {
        child.kill()?;
        child.wait()?;
        anyhow::bail!("test process timed out");
    }
    Ok(child.wait()?.success())
}

fn check_window(pid: u32, process: &impl AsRawHandle) -> Result<()> {
    // The WebView and its visible window can be ready much later than the
    // message queue, particularly when extracting a runtime on first use.
    let deadline = Instant::now() + Duration::from_secs(120);
    // SAFETY: the caller keeps the process handle open throughout the waits.
    unsafe {
        let process = process.as_raw_handle();
        let status = WaitForInputIdle(process, 120_000);
        ensure!(
            status == WAIT_OBJECT_0,
            "input queue unavailable for PID {pid}: {status}, {}",
            std::io::Error::last_os_error()
        );
        while window(pid).is_none() {
            ensure!(Instant::now() < deadline, "no visible window for PID {pid}");
            ensure!(
                WaitForSingleObject(process, 100) == WAIT_TIMEOUT,
                "PID {pid} exited during startup"
            );
        }
        ensure!(
            WaitForSingleObject(process, 4000) == WAIT_TIMEOUT && window(pid).is_some(),
            "PID {pid} closed during startup"
        );
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Process {
    process_id: u32,
    executable_path: Option<PathBuf>,
    command_line: Option<String>,
}

fn copies(wmi: &WMIConnection, path: &Path) -> Result<Vec<Process>> {
    let rows: Vec<Process> = wmi.raw_query(
        "SELECT ProcessId,ExecutablePath,CommandLine FROM Win32_Process WHERE Name='My Bun.exe'",
    )?;
    Ok(rows
        .into_iter()
        .filter(|row| row.executable_path.as_deref() == Some(path))
        .collect())
}

fn handle(pid: u32) -> Result<OwnedHandle> {
    // SAFETY: OpenProcess transfers a non-null kernel handle to the caller.
    unsafe {
        let handle = OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            0,
            pid,
        );
        ensure!(!handle.is_null(), "test process disappeared");
        Ok(OwnedHandle::from_raw_handle(handle))
    }
}

fn no_uninstaller(dir: &Path) -> Result<bool> {
    for entry in fs::read_dir(dir)? {
        let name = entry?.file_name().to_string_lossy().to_ascii_lowercase();
        if name.starts_with("unins") && name.ends_with(".exe") {
            return Ok(false);
        }
    }
    Ok(true)
}

pub fn test(dir: &Path, previous: Option<&Path>) -> Result<()> {
    let mut files = Vec::new();
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_file()
            && path
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("Bun-")
            && path.extension().is_some_and(|s| s == "exe")
        {
            files.push(path);
        }
    }
    let [browser] = files.as_slice() else {
        anyhow::bail!("expected one portable Windows executable")
    };
    let version = pe::version(browser)?.0;
    let setup = dir.join(format!("BunSetup-{version}.exe"));
    ensure!(setup.is_file(), "missing {}", setup.display());
    let work = tempfile::Builder::new()
        .prefix("Bun test ")
        .tempdir()?
        .keep();
    println!("Test directory: {}", work.display());
    let legacy = work.join("Lightweight setup");
    let install = Command::new(setup)
        .args([
            "/VERYSILENT",
            "/SUPPRESSMSGBOXES",
            "/NORESTART",
            "/NOCLOSEAPPLICATIONS",
            "/PORTABLE=1",
            "/NOICONS",
        ])
        .arg(format!("/DIR={}", legacy.display()))
        .arg(format!("/LOG={}", work.join("setup.log").display()))
        .spawn()?;
    ensure!(
        completed(install, 90)? && legacy.join("bun.exe").is_file() && no_uninstaller(&legacy)?,
        "lightweight setup failed"
    );
    check_upgrade(&work, browser, previous.unwrap_or(browser), &version)
}

fn check_upgrade(work: &Path, browser: &Path, previous: &Path, version: &str) -> Result<()> {
    let expected = pe::sha256(browser)?;
    let stage = work.join("bun-update-test");
    let dest = work.join("Portable copy");
    let profile = work.join("My profile");
    fs::create_dir(&stage)?;
    fs::create_dir(&dest)?;
    let app = dest.join("My Bun.exe");
    let payload = stage.join(format!("Bun-{version}.exe"));
    fs::copy(previous, &app)?;
    let before = pe::sha256(&app)?;
    fs::copy(browser, &payload)?;
    let updater = |pid: u32| {
        let mut cmd = Command::new(&payload);
        cmd.arg("--apply-portable-update")
            .arg(pid.to_string())
            .arg(&profile);
        cmd
    };
    ensure!(
        !completed(updater(0).spawn()?, 30)? && pe::sha256(&app)? == before,
        "invalid PID was not rejected safely"
    );
    let wmi = WMIConnection::new(COMLibrary::new()?)?;
    let old = Command::new(&app)
        .arg("--profile-dir")
        .arg(&profile)
        .args(["--", "http://127.0.0.1:1/"])
        .spawn()?;
    let result = (|| -> Result<()> {
        check_window(old.id(), &old).context("starting original portable browser")?;
        let mut update = updater(old.id()).stdout(Stdio::piped()).spawn()?;
        let mut pipe = update.stdout.take().unwrap();
        let (send, recv) = mpsc::channel();
        std::thread::spawn(move || {
            let mut byte = [0];
            let _ = send.send(pipe.read_exact(&mut byte).is_ok() && byte == *b"1");
        });
        ensure!(
            recv.recv_timeout(Duration::from_secs(60))?,
            "no readiness signal"
        );
        ensure!(
            !exited(&update, 2) && !exited(&old, 0) && pe::sha256(&app)? == before,
            "updater did not wait for the caller"
        );
        ensure!(
            close(old.id()) && exited(&old, 30),
            "original window failed to close"
        );
        ensure!(completed(update, 90)?, "update failed");
        let copies = copies(&wmi, &app)?;
        let [new] = copies.as_slice() else {
            anyhow::bail!("expected one relaunched portable copy")
        };
        let pid = new.process_id;
        ensure!(
            pid != old.id()
                && new
                    .command_line
                    .as_ref()
                    .is_some_and(|s| s.contains(profile.to_string_lossy().as_ref())),
            "wrong process or profile"
        );
        check_window(pid, &handle(pid)?).context("relaunching updated portable browser")?;
        let engines: Vec<Process> = wmi.raw_query(format!(
            "SELECT ProcessId,ExecutablePath,CommandLine FROM Win32_Process \
             WHERE Name='msedgewebview2.exe' AND ParentProcessId={pid}"
        ))?;
        let fixed =
            PathBuf::from(std::env::var_os("LOCALAPPDATA").context("missing LocalAppData")?)
                .join("Bun/Fixed");
        ensure!(
            !engines.is_empty()
                && engines.iter().all(|p| p
                    .executable_path
                    .as_ref()
                    .is_some_and(|path| path.starts_with(&fixed))),
            "wrong engine"
        );
        ensure!(
            pe::sha256(&app)? == expected && no_uninstaller(&dest)?,
            "wrong portable installation"
        );
        println!(
            "OK: {version}, PID {} -> {pid}, same profile, Fixed Version, SHA-256 verified",
            old.id()
        );
        Ok(())
    })();
    for process in copies(&wmi, &app)? {
        let pid = process.process_id;
        if let Ok(handle) = handle(pid) {
            if close(pid) {
                // SAFETY: we still own the process handle.
                unsafe {
                    WaitForSingleObject(handle.as_raw_handle(), 30_000);
                }
            }
        }
    }
    result
}

#[test]
#[ignore = "requires two portable Windows builds and an interactive desktop"]
fn upgrade_between_local_builds() -> Result<()> {
    let old = PathBuf::from(std::env::var("BUN_TEST_PREVIOUS")?);
    let new = PathBuf::from(std::env::var("BUN_TEST_BINARY")?);
    let work = tempfile::Builder::new().prefix("Bun upgrade ").tempdir()?;
    check_upgrade(work.path(), &new, &old, &pe::version(&new)?.0)
}
