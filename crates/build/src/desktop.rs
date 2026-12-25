//! Interact only with the windows of the test process whose handle we own.
use std::{os::windows::io::AsRawHandle, process::Child, time::Duration};
use windows_sys::Win32::{
    Foundation::{HWND, WAIT_OBJECT_0},
    System::Threading::WaitForSingleObject,
    UI::WindowsAndMessaging::*,
};

pub fn window(pid: u32) -> Option<HWND> {
    unsafe extern "system" fn find(hwnd: HWND, data: isize) -> i32 {
        let (pid, found) = &mut *(data as *mut (u32, Option<HWND>));
        let mut owner = 0;
        GetWindowThreadProcessId(hwnd, &mut owner);
        if owner == *pid
            && IsWindowVisible(hwnd) != 0
            && GetWindow(hwnd, GW_OWNER).is_null()
            && GetWindowTextLengthW(hwnd) > 0
        {
            *found = Some(hwnd);
            return 0;
        }
        1
    }
    let mut search: (u32, Option<HWND>) = (pid, None);
    // SAFETY: EnumWindows runs the callback synchronously on this thread.
    unsafe {
        EnumWindows(Some(find), (&raw mut search) as isize);
    }
    search.1
}

pub fn close(pid: u32) -> bool {
    window(pid).is_some_and(|hwnd| {
        // SAFETY: no pointers in WM_CLOSE. Check the owner again before sending.
        let mut owner = 0;
        unsafe {
            GetWindowThreadProcessId(hwnd, &mut owner);
            owner == pid && PostMessageW(hwnd, WM_CLOSE, 0, 0) != 0
        }
    })
}

pub fn set_minimized(child: &Child, minimized: bool) -> anyhow::Result<()> {
    let hwnd = window(child.id()).ok_or_else(|| anyhow::anyhow!("no benchmark window"))?;
    let cmd = if minimized { SC_MINIMIZE } else { SC_RESTORE };
    // SAFETY: the process handle pins the PID. Send only to this child's
    // top-level window and confirm the transition before sampling again.
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);
        anyhow::ensure!(
            pid == child.id() && PostMessageW(hwnd, WM_SYSCOMMAND, cmd as usize, 0) != 0,
            "cannot change benchmark window state"
        );
        for _ in 0..50 {
            if (IsIconic(hwnd) != 0) == minimized && !exited(child, 0) {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    anyhow::bail!("benchmark window did not change state")
}

pub fn exited(child: &Child, sec: u32) -> bool {
    // SAFETY: Child owns the process handle for the duration of this wait.
    unsafe { WaitForSingleObject(child.as_raw_handle(), sec * 1000) == WAIT_OBJECT_0 }
}

pub fn pause(sec: u64) {
    std::thread::sleep(Duration::from_secs(sec));
}
