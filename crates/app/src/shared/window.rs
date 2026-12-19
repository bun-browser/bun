//! Win32 main-window backend (M0: standard frame, single client area).
//!
//! Handles are passed around as `isize` (`HWND as isize`) so the rest of the
//! host code does not need to depend on `windows-sys` types. A GTK backend for
//! Linux will implement the same function set behind `#[cfg]`.

#[cfg(target_os = "windows")]
mod imp {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::sync::atomic::{AtomicBool, Ordering};

    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, LoadCursorW,
        PostQuitMessage, RegisterClassExW, SetWindowPos, SetWindowTextW, ShowWindow, CS_HREDRAW,
        CS_VREDRAW, CW_USEDEFAULT, IDC_ARROW, SWP_NOACTIVATE, SWP_NOZORDER, SW_SHOW, WNDCLASSEXW,
        WM_CLOSE, WM_DESTROY, WM_SIZE, WS_OVERLAPPEDWINDOW,
    };

    use kaze_shell::Rect;

    use super::super::host;

    const CLASS_NAME: &str = "KazeMainWindow";

    static REGISTERED: AtomicBool = AtomicBool::new(false);

    fn wide(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_SIZE => {
                let width = (lparam & 0xFFFF) as u16 as i32;
                let height = ((lparam >> 16) & 0xFFFF) as u16 as i32;
                host::on_main_window_resized(width, height);
                0
            }
            WM_CLOSE => {
                host::on_close_requested();
                0
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }

    unsafe fn register_class(instance: *mut core::ffi::c_void) -> Result<(), String> {
        let class_name = wide(CLASS_NAME);
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: instance,
            hIcon: std::ptr::null_mut(),
            hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
            hbrBackground: std::ptr::null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: class_name.as_ptr(),
            hIconSm: std::ptr::null_mut(),
        };
        if RegisterClassExW(&wc) == 0 {
            let err = std::io::Error::last_os_error();
            // ERROR_CLASS_ALREADY_EXISTS
            if err.raw_os_error() != Some(1410) {
                return Err(format!("RegisterClassExW failed: {err}"));
            }
        }
        Ok(())
    }

    pub fn create_main_window(title: &str, width: i32, height: i32) -> Result<isize, String> {
        unsafe {
            let instance = GetModuleHandleW(std::ptr::null());

            if !REGISTERED.swap(true, Ordering::SeqCst) {
                if let Err(err) = register_class(instance) {
                    REGISTERED.store(false, Ordering::SeqCst);
                    return Err(err);
                }
            }

            let class_name = wide(CLASS_NAME);
            let window_title = wide(title);
            let hwnd = CreateWindowExW(
                0,
                class_name.as_ptr(),
                window_title.as_ptr(),
                WS_OVERLAPPEDWINDOW,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                width,
                height,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                instance,
                std::ptr::null(),
            );
            if hwnd.is_null() {
                return Err(format!(
                    "CreateWindowExW failed: {}",
                    std::io::Error::last_os_error()
                ));
            }
            Ok(hwnd as isize)
        }
    }

    pub fn show_main_window(hwnd: isize) {
        unsafe {
            ShowWindow(hwnd as HWND, SW_SHOW);
        }
    }

    pub fn destroy_main_window(hwnd: isize) {
        unsafe {
            DestroyWindow(hwnd as HWND);
        }
    }

    pub fn client_size(hwnd: isize) -> (i32, i32) {
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        unsafe {
            GetClientRect(hwnd as HWND, &mut rect);
        }
        (rect.right - rect.left, rect.bottom - rect.top)
    }

    pub fn set_title(hwnd: isize, title: &str) {
        let wide_title = wide(title);
        unsafe {
            SetWindowTextW(hwnd as HWND, wide_title.as_ptr());
        }
    }

    pub fn move_child(child: isize, rect: &Rect) {
        unsafe {
            SetWindowPos(
                child as HWND,
                std::ptr::null_mut(),
                rect.x,
                rect.y,
                rect.w,
                rect.h,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }

    pub fn quit_main_loop() {
        unsafe {
            PostQuitMessage(0);
        }
    }

    /// DPI scale (1.0 = 96 DPI) of the main window's monitor.
    pub fn dpi_scale() -> f32 {
        let hwnd = super::super::host::main_hwnd();
        if hwnd == 0 {
            return 1.0;
        }
        unsafe {
            let dpi = GetDpiForWindow(hwnd as HWND);
            if dpi == 0 {
                1.0
            } else {
                dpi as f32 / 96.0
            }
        }
    }
}

#[cfg(target_os = "windows")]
pub use imp::*;
