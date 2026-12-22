//! Inno Setup's pre-install check for older copies of Bun that launch the
//! installer without exiting. Cargo builds this helper separately from Bun.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod setup {
    use std::{
        ffi::OsString,
        fs::OpenOptions,
        os::windows::{ffi::OsStringExt, fs::OpenOptionsExt},
        path::PathBuf,
    };
    use windows::{
        core::{Owned, BOOL, PWSTR},
        Win32::{
            Foundation::{HANDLE, HWND, LPARAM, WAIT_OBJECT_0, WPARAM},
            System::Threading::{
                OpenProcess, QueryFullProcessImageNameW, WaitForSingleObject, PROCESS_NAME_WIN32,
                PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
            },
            UI::WindowsAndMessaging::{
                EnumWindows, GetClassNameW, GetWindowThreadProcessId, IsWindowVisible,
                PostMessageW, WM_CLOSE,
            },
        },
    };

    struct Browser {
        window: HWND,
        pid: u32,
        process: Owned<HANDLE>,
    }

    // EnumWindows calls this synchronously with a pointer to our local vector.
    unsafe extern "system" fn collect(window: HWND, data: LPARAM) -> BOOL {
        let mut class = [0; 64];
        let len = GetClassNameW(window, &mut class) as usize;
        // Tao's event target is also visible. Closing it would destroy the
        // event loop while the browser is still saving its session.
        if IsWindowVisible(window).as_bool()
            && matches!(
                String::from_utf16_lossy(&class[..len]).as_str(),
                "Window Class" | "BunMainWindow"
            )
        {
            (*(data.0 as *mut Vec<HWND>)).push(window);
        }
        true.into()
    }

    fn browser(window: HWND, target: &std::path::Path) -> Option<Browser> {
        let mut pid = 0;
        let mut path = vec![0; 32768];
        let mut size = path.len() as u32;
        // Hold the original process handle through the wait. We never request
        // termination rights or send messages based on an executable name.
        unsafe {
            GetWindowThreadProcessId(window, Some(&mut pid));
            let process = Owned::new(
                OpenProcess(
                    PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                    false,
                    pid,
                )
                .ok()?,
            );
            QueryFullProcessImageNameW(
                *process,
                PROCESS_NAME_WIN32,
                PWSTR(path.as_mut_ptr()),
                &mut size,
            )
            .ok()?;
            let exe = PathBuf::from(OsString::from_wide(&path[..size as usize]));
            (exe.canonicalize().ok()? == target).then_some(Browser {
                window,
                pid,
                process,
            })
        }
    }

    pub fn run() -> Result<(), Box<dyn std::error::Error>> {
        let dir = PathBuf::from(
            std::env::args_os()
                .nth(1)
                .ok_or("missing install directory")?,
        );
        let app = dir.join("bun.exe");
        if !dir.is_absolute() || app.is_symlink() {
            return Err("invalid installation path".into());
        }
        if !app.try_exists()? {
            return Ok(());
        }
        let target = app.canonicalize()?;
        if let Some(pid) = std::env::args().nth(2) {
            // Bun 2.0.2+ closes all of its own windows together, including
            // background windows. Never close another profile on its behalf.
            let pid = pid.parse::<u32>()?;
            if let Ok(handle) = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) } {
                let old = unsafe { Owned::new(handle) };
                if unsafe { WaitForSingleObject(*old, 60_000) } != WAIT_OBJECT_0 {
                    return Err("Bun is still running".into());
                }
            }
        } else if dir.join("Bun-Browser-NOTICES.txt").is_file() || dir.join("ui/bun.ico").is_file()
        {
            let mut windows = Vec::<HWND>::new();
            unsafe {
                EnumWindows(
                    Some(collect),
                    LPARAM(std::ptr::addr_of_mut!(windows) as isize),
                )?
            };
            let mut matches = windows.into_iter().filter_map(|w| browser(w, &target));
            if let Some(old) = matches.next() {
                // Closing legacy windows one by one drops all but the last
                // window from the saved session. Require Bun's Exit instead.
                if matches.next().is_some() {
                    return Err("close Bun using Menu > Exit".into());
                }
                let mut pid = 0;
                unsafe {
                    GetWindowThreadProcessId(old.window, Some(&mut pid));
                    if pid != old.pid {
                        return Err("browser window changed".into());
                    }
                    PostMessageW(Some(old.window), WM_CLOSE, WPARAM(0), LPARAM(0))?;
                    if WaitForSingleObject(*old.process, 30_000) != WAIT_OBJECT_0 {
                        return Err("Bun is still running".into());
                    }
                }
            }
        }
        // Also catch a process still starting, closing, or in another session.
        OpenOptions::new().write(true).share_mode(0).open(target)?;
        Ok(())
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(windows)]
    return setup::run();
    #[cfg(not(windows))]
    Err("requires Windows".into())
}
