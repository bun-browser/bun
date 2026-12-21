//! Win32 main-window backend: frameless, resizable, DPI aware.
//!
//! Handles are passed around as `isize` (`HWND as isize`) so the rest of the
//! host code does not need to depend on `windows-sys` types. A GTK backend for
//! Linux will implement the same function set behind `#[cfg]`.
//!
//! Frameless design (M1):
//! * window style is `WS_POPUP | WS_THICKFRAME | ...` with no caption;
//! * `WM_NCCALCSIZE` returns 0 so the client area covers the whole window
//!   (shrunk by the frame padding while maximised so nothing is cut off);
//! * `WM_NCHITTEST` reports resize borders manually along the window edges;
//! * dragging is initiated from the UI (`WindowControl::DragStart`), which
//!   enters the native move loop via `WM_NCLBUTTONDOWN` + `HTCAPTION`.

#[cfg(target_os = "windows")]
mod imp {
    use std::ffi::{OsStr, OsString};
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Mutex;

    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
    use windows_sys::Win32::UI::Controls::Dialogs::{
        GetOpenFileNameW, GetSaveFileNameW, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_HIDEREADONLY,
        OFN_NOCHANGEDIR, OFN_OVERWRITEPROMPT, OFN_PATHMUSTEXIST, OPENFILENAMEW,
    };
    use windows_sys::Win32::Graphics::Gdi::{
        ClientToScreen, CreateRoundRectRgn, CreateSolidBrush, GetMonitorInfoW, MonitorFromWindow,
        SetWindowRgn, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Shell::{
        DefSubclassProc, RemoveWindowSubclass, SetCurrentProcessExplicitAppUserModelID,
        SetWindowSubclass, SHAppBarMessage, SHBrowseForFolderW, SHGetPathFromIDListW, ABE_BOTTOM,
        ABE_LEFT, ABE_RIGHT, ABE_TOP, ABM_GETAUTOHIDEBAREX, ABM_GETSTATE, ABS_AUTOHIDE,
        APPBARDATA, BIF_NEWDIALOGSTYLE, BIF_RETURNONLYFSDIRS, BROWSEINFOW,
    };
    use windows_sys::Win32::UI::HiDpi::{GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, EnumChildWindows, GetAncestor,
        GetClientRect, GetSystemMetrics, GetWindowLongW, GetWindowRect, IsZoomed, LoadCursorW,
        LoadImageW, PostMessageW, PostQuitMessage, RegisterClassExW, SendMessageW,
        SetClassLongPtrW, SetForegroundWindow, SetWindowPos, SetWindowTextW, ShowWindow,
        SystemParametersInfoW, CS_HREDRAW, CS_VREDRAW, GA_ROOT, GCL_HICON, GCL_HICONSM,
        GWL_STYLE, HTCAPTION, HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTCLIENT, HTLEFT, HTRIGHT,
        HTTOP, HTTOPLEFT, HTTOPRIGHT, HTTRANSPARENT, HWND_NOTOPMOST, HWND_TOP, ICON_BIG,
        ICON_SMALL, ICON_SMALL2, IDC_ARROW, IMAGE_ICON, LR_DEFAULTSIZE, LR_LOADFROMFILE,
        MINMAXINFO, NCCALCSIZE_PARAMS, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN,
        SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SPI_GETWORKAREA, SPI_SETWORKAREA,
        SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SW_HIDE,
        SW_MAXIMIZE, SW_MINIMIZE, SW_RESTORE, SW_SHOW, SW_SHOWMAXIMIZED, SW_SHOWNA,
        WNDCLASSEXW, WM_ACTIVATE, WM_CLOSE, WM_CREATE, WM_DISPLAYCHANGE, WM_GETMINMAXINFO,
        WM_NCCALCSIZE, WM_NCHITTEST, WM_NCLBUTTONDOWN, WM_NCDESTROY, WM_PARENTNOTIFY, WM_SETICON,
        WM_SETTINGCHANGE, WM_SIZE, WS_CLIPCHILDREN, WS_CLIPSIBLINGS, WS_EX_TOOLWINDOW,
        WS_MAXIMIZE, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_POPUP, WS_SYSMENU, WS_THICKFRAME,
    };

    use bun_shell::Rect;

    use super::super::host;

    const CLASS_NAME: &str = "BunMainWindow";

    /// Resize grip in logical pixels (scaled by the window DPI).
    const RESIZE_GRIP: i32 = 6;

    static REGISTERED: AtomicBool = AtomicBool::new(false);

    /// Last known normal (not maximised / minimised) placement per window. A
    /// maximised window's rectangle is inflated beyond the monitor by the
    /// invisible resize frame, so it must not be persisted as the restored
    /// geometry.
    static LAST_NORMAL: Mutex<Vec<(isize, (i32, i32, i32, i32))>> = Mutex::new(Vec::new());

    fn last_normal(hwnd: isize) -> Option<(i32, i32, i32, i32)> {
        LAST_NORMAL.lock().ok().and_then(|guard| {
            guard
                .iter()
                .find(|(key, _)| *key == hwnd)
                .map(|(_, rect)| *rect)
        })
    }

    /// F11 fullscreen: the window currently covering a whole monitor, plus the
    /// normal placement to restore when leaving fullscreen.
    static FULLSCREEN_HWND: std::sync::atomic::AtomicIsize =
        std::sync::atomic::AtomicIsize::new(0);
    static FULLSCREEN_SAVED: Mutex<Option<(i32, i32, i32, i32, bool)>> = Mutex::new(None);

    fn remember_normal_placement(hwnd: HWND) {
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        unsafe {
            GetWindowRect(hwnd, &mut rect);
        }
        let w = rect.right - rect.left;
        let h = rect.bottom - rect.top;
        // Skip the iconic (-32000, -32000) coordinates of a minimised window.
        if w > 0 && h > 0 && rect.left > -10000 && rect.top > -10000 {
            if let Ok(mut guard) = LAST_NORMAL.lock() {
                let key = hwnd as isize;
                let placement = (rect.left, rect.top, w, h);
                match guard.iter_mut().find(|(existing, _)| *existing == key) {
                    Some(entry) => entry.1 = placement,
                    None => guard.push((key, placement)),
                }
            }
        }
    }

    fn wide(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
    }

    fn grip_for_dpi(dpi: u32) -> i32 {
        if dpi == 0 {
            return RESIZE_GRIP;
        }
        ((RESIZE_GRIP * dpi as i32 + 48) / 96).max(4)
    }

    /// Thickness (physical px) a maximized window leaves free along an
    /// auto-hide taskbar edge. An auto-hide taskbar reserves no work area
    /// (`rcWork == rcMonitor`), so a frameless window clamped to the work area
    /// covers the whole monitor; the shell then treats it as a fullscreen app
    /// and suppresses auto-hide reveal-on-hover, making the taskbar
    /// unreachable by mouse. Leaving a thin sliver keeps the reveal alive —
    /// the same workaround Chromium uses (`kAutoHideTaskbarThicknessPx`).
    const AUTO_HIDE_TASKBAR_INSET: i32 = 2;

    const EDGE_LEFT: u32 = 1;
    const EDGE_TOP: u32 = 2;
    const EDGE_RIGHT: u32 = 4;
    const EDGE_BOTTOM: u32 = 8;

    /// Insets `rect` by `thickness` on every edge marked in `edges`.
    fn inset_autohide_edges(rect: &mut RECT, edges: u32, thickness: i32) {
        if edges & EDGE_LEFT != 0 {
            rect.left += thickness;
        }
        if edges & EDGE_TOP != 0 {
            rect.top += thickness;
        }
        if edges & EDGE_RIGHT != 0 {
            rect.right -= thickness;
        }
        if edges & EDGE_BOTTOM != 0 {
            rect.bottom -= thickness;
        }
    }

    /// Cached `(monitor rect, edges)` result of the shell query: `WM_GETMINMAXINFO`
    /// fires continuously while dragging/resizing, and each `SHAppBarMessage`
    /// round-trips to the taskbar. Invalidated on work-area/display changes.
    static AUTOHIDE_CACHE: Mutex<Option<((i32, i32, i32, i32), u32)>> = Mutex::new(None);

    /// Bitmask of monitor edges that currently host an auto-hide appbar (the
    /// Windows taskbar). Returns 0 when auto-hide is off anywhere, so the
    /// common case stays a no-op.
    fn autohide_edges(monitor_rect: &RECT) -> u32 {
        let key = (
            monitor_rect.left,
            monitor_rect.top,
            monitor_rect.right,
            monitor_rect.bottom,
        );
        if let Ok(guard) = AUTOHIDE_CACHE.lock() {
            if let Some((cached_key, edges)) = *guard {
                if cached_key == key {
                    return edges;
                }
            }
        }
        let edges = unsafe { query_autohide_edges(monitor_rect) };
        if let Ok(mut guard) = AUTOHIDE_CACHE.lock() {
            *guard = Some((key, edges));
        }
        edges
    }

    unsafe fn query_autohide_edges(monitor_rect: &RECT) -> u32 {
        let mut abd: APPBARDATA = std::mem::zeroed();
        abd.cbSize = std::mem::size_of::<APPBARDATA>() as u32;
        if (SHAppBarMessage(ABM_GETSTATE, &mut abd) as u32) & ABS_AUTOHIDE == 0 {
            return 0;
        }
        let mut edges = 0;
        for (edge, bit) in [
            (ABE_LEFT, EDGE_LEFT),
            (ABE_TOP, EDGE_TOP),
            (ABE_RIGHT, EDGE_RIGHT),
            (ABE_BOTTOM, EDGE_BOTTOM),
        ] {
            let mut query: APPBARDATA = std::mem::zeroed();
            query.cbSize = std::mem::size_of::<APPBARDATA>() as u32;
            query.uEdge = edge;
            query.rc = *monitor_rect;
            if SHAppBarMessage(ABM_GETAUTOHIDEBAREX, &mut query) != 0 {
                edges |= bit;
            }
        }
        edges
    }

    /// The rectangle a maximized (non-fullscreen) window should occupy on the
    /// given monitor: the work area, minus a sliver on auto-hide taskbar edges.
    fn maximized_work_area(info: &MONITORINFO) -> RECT {
        let mut work = info.rcWork;
        let edges = autohide_edges(&info.rcMonitor);
        inset_autohide_edges(&mut work, edges, AUTO_HIDE_TASKBAR_INSET);
        work
    }

    /// Re-applies the maximized rectangle after the work area, taskbar state
    /// or monitor layout changed (e.g. auto-hide toggled while maximized).
    fn refresh_maximized_bounds(hwnd: HWND) {
        unsafe {
            if IsZoomed(hwnd) == 0 || FULLSCREEN_HWND.load(Ordering::SeqCst) == hwnd as isize {
                return;
            }
            let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            let mut info: MONITORINFO = std::mem::zeroed();
            info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
            if GetMonitorInfoW(monitor, &mut info) == 0 {
                return;
            }
            let r = maximized_work_area(&info);
            SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
        }
    }

    /// Resize-border hit code for screen point encoded in a `WM_NCHITTEST`
    /// lparam, or 0 when the point is not on a resizable border (or the
    /// window is maximized / fullscreen).
    unsafe fn resize_hit_code(hwnd: HWND, lparam: LPARAM) -> u32 {
        if IsZoomed(hwnd) != 0 || FULLSCREEN_HWND.load(Ordering::SeqCst) == hwnd as isize {
            return 0;
        }

        let mut rect = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        GetWindowRect(hwnd, &mut rect);

        let x = (lparam & 0xFFFF) as u16 as i16 as i32;
        let y = ((lparam >> 16) & 0xFFFF) as u16 as i16 as i32;
        let grip = grip_for_dpi(GetDpiForWindow(hwnd));

        let left = x < rect.left + grip;
        let right = x >= rect.right - grip;
        let top = y < rect.top + grip;
        let bottom = y >= rect.bottom - grip;

        match (left, right, top, bottom) {
            (true, _, true, _) => HTTOPLEFT,
            (_, true, true, _) => HTTOPRIGHT,
            (true, _, _, true) => HTBOTTOMLEFT,
            (_, true, _, true) => HTBOTTOMRIGHT,
            (true, _, _, _) => HTLEFT,
            (_, true, _, _) => HTRIGHT,
            (_, _, true, _) => HTTOP,
            (_, _, _, true) => HTBOTTOM,
            _ => 0,
        }
    }

    /// `WM_NCHITTEST` for the frameless window: the client area covers the
    /// whole window, so resize borders are detected here by cursor position.
    unsafe fn hit_test(hwnd: HWND, lparam: LPARAM) -> LRESULT {
        let default = DefWindowProcW(hwnd, WM_NCHITTEST, 0, lparam);
        if default != HTCLIENT as LRESULT {
            return default;
        }
        let hit = resize_hit_code(hwnd, lparam);
        if hit != 0 {
            hit as LRESULT
        } else {
            default
        }
    }

    /// Subclass id for CEF child windows forwarding border hit-tests.
    const RESIZE_SUBCLASS_ID: usize = 0x4241_4D01;

    /// CEF renders into child HWNDs that cover the whole client area, so the
    /// parent window's `WM_NCHITTEST` never sees the cursor near the edges.
    /// Returning `HTTRANSPARENT` in the resize-border zone makes Windows
    /// re-run hit-testing on the top-level window, whose `hit_test` returns
    /// the resize code and starts the native resize loop.
    unsafe extern "system" fn child_resize_subclass(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        _id: usize,
        _data: usize,
    ) -> LRESULT {
        match msg {
            WM_NCHITTEST => {
                let root = GetAncestor(hwnd, GA_ROOT);
                if !root.is_null() && resize_hit_code(root, lparam) != 0 {
                    return HTTRANSPARENT as LRESULT;
                }
                DefSubclassProc(hwnd, msg, wparam, lparam)
            }
            WM_PARENTNOTIFY => {
                let result = DefSubclassProc(hwnd, msg, wparam, lparam);
                if (wparam & 0xFFFF) as u32 == WM_CREATE {
                    let root = GetAncestor(hwnd, GA_ROOT);
                    if !root.is_null() {
                        forward_resize_hit_tests(root as isize);
                    }
                }
                result
            }
            WM_NCDESTROY => {
                RemoveWindowSubclass(hwnd, Some(child_resize_subclass), RESIZE_SUBCLASS_ID);
                DefSubclassProc(hwnd, msg, wparam, lparam)
            }
            _ => DefSubclassProc(hwnd, msg, wparam, lparam),
        }
    }

    unsafe extern "system" fn subclass_child_proc(child: HWND, _lparam: LPARAM) -> i32 {
        RemoveWindowSubclass(child, Some(child_resize_subclass), RESIZE_SUBCLASS_ID);
        SetWindowSubclass(child, Some(child_resize_subclass), RESIZE_SUBCLASS_ID, 0);
        1
    }

    /// Installs the resize hit-test forwarder on every descendant window of
    /// `main` (called when CEF browsers are created or laid out; idempotent).
    pub fn forward_resize_hit_tests(main: isize) {
        let raw = main as HWND;
        if raw.is_null() {
            return;
        }
        unsafe {
            EnumChildWindows(raw, Some(subclass_child_proc), 0);
        }
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_NCCALCSIZE => {
                // Client area == whole window, for both wParam variants: with
                // TRUE (resize) the proposed rect is already the window rect;
                // with FALSE (initial creation) leaving the RECT untouched
                // means "no non-client area". Letting DefWindowProc handle
                // wParam == FALSE would subtract the WS_THICKFRAME border.
                //
                // While maximised the window is inflated beyond its monitor by
                // the (invisible) resize frame; make the client area exactly
                // the monitor's work area so nothing is cut off or covered.
                let fullscreen = FULLSCREEN_HWND.load(Ordering::SeqCst) == hwnd as isize;
                // During the maximize transition Windows may send WM_NCCALCSIZE
                // before IsZoomed() flips to true; also check WS_MAXIMIZE so a
                // maximized window always gets the work area (taskbar stays
                // visible) instead of spilling over the monitor/taskbar.
                let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
                let maximized = IsZoomed(hwnd) != 0 || (style & WS_MAXIMIZE) != 0;
                if wparam != 0 && (fullscreen || maximized) {
                    let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
                    let mut info: MONITORINFO = std::mem::zeroed();
                    info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
                    if GetMonitorInfoW(monitor, &mut info) != 0 {
                        let params = &mut *(lparam as *mut NCCALCSIZE_PARAMS);
                        params.rgrc[0] = if fullscreen {
                            info.rcMonitor
                        } else {
                            maximized_work_area(&info)
                        };
                    }
                }
                0
            }
            WM_GETMINMAXINFO => {
                // Maximising must stay inside the monitor work area (the
                // taskbar stays visible): plain WS_POPUP windows otherwise
                // maximise over the whole monitor like a fullscreen window.
                if FULLSCREEN_HWND.load(Ordering::SeqCst) != hwnd as isize {
                    let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
                    let mut info: MONITORINFO = std::mem::zeroed();
                    info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
                    if GetMonitorInfoW(monitor, &mut info) != 0 {
                        let work = maximized_work_area(&info);
                        let mmi = &mut *(lparam as *mut MINMAXINFO);
                        mmi.ptMaxPosition.x = work.left - info.rcMonitor.left;
                        mmi.ptMaxPosition.y = work.top - info.rcMonitor.top;
                        mmi.ptMaxSize.x = work.right - work.left;
                        mmi.ptMaxSize.y = work.bottom - work.top;
                    }
                    let mmi = &mut *(lparam as *mut MINMAXINFO);
                    mmi.ptMinTrackSize.x = 420;
                    mmi.ptMinTrackSize.y = 280;
                }
                0
            }
            WM_NCHITTEST => hit_test(hwnd, lparam),
            WM_PARENTNOTIFY => {
                let result = DefWindowProcW(hwnd, msg, wparam, lparam);
                if (wparam & 0xFFFF) as u32 == WM_CREATE {
                    forward_resize_hit_tests(hwnd as isize);
                }
                result
            }
            WM_SIZE => {
                let width = (lparam & 0xFFFF) as u16 as i32;
                let height = ((lparam >> 16) & 0xFFFF) as u16 as i32;
                let fullscreen = FULLSCREEN_HWND.load(Ordering::SeqCst) == hwnd as isize;
                if !fullscreen && IsZoomed(hwnd) == 0 && width > 0 && height > 0 {
                    remember_normal_placement(hwnd);
                }
                host::on_window_resized(hwnd as isize, width, height);
                0
            }
            WM_SETTINGCHANGE | WM_DISPLAYCHANGE => {
                let result = DefWindowProcW(hwnd, msg, wparam, lparam);
                if let Ok(mut guard) = AUTOHIDE_CACHE.lock() {
                    *guard = None;
                }
                if msg == WM_DISPLAYCHANGE || wparam == SPI_SETWORKAREA as WPARAM {
                    refresh_maximized_bounds(hwnd);
                }
                result
            }
            WM_CLOSE => {
                host::on_close_requested(hwnd as isize);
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

    /// Opts the process into Per-Monitor-V2 DPI awareness so the UI and CEF
    /// render crisply on scaled displays and coordinates are physical pixels.
    /// Must run before any window is created.
    pub fn enable_dpi_awareness() {
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
    }

    /// Explicit AppUserModelID: groups the taskbar button, jump list and
    /// notifications under Bun's own identity instead of the CEF bootstrap
    /// launcher's. Must be called before the first window is created.
    pub fn set_app_user_model_id(id: &str) {
        unsafe {
            let wide_id = wide(id);
            let _ = SetCurrentProcessExplicitAppUserModelID(wide_id.as_ptr());
        }
    }

    /// Returns `(x, y, w, h)` if a saved placement is sane and still touches
    /// the current virtual screen (a monitor may have been unplugged since),
    /// otherwise `None` (the window is then centred on the primary work area).
    pub fn sanitize_bounds(x: i32, y: i32, w: i32, h: i32) -> Option<(i32, i32, i32, i32)> {
        if w < 480 || h < 320 || w > 16384 || h > 16384 {
            return None;
        }
        unsafe {
            let vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
            let vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
            let vw = GetSystemMetrics(SM_CXVIRTUALSCREEN);
            let vh = GetSystemMetrics(SM_CYVIRTUALSCREEN);
            // A normal window is never larger than the whole virtual screen
            // (inflated maximised rectangles are rejected here).
            if w > vw || h > vh {
                return None;
            }
            // Require a meaningful overlap so the window cannot end up lost
            // off-screen: at least 160x120 px of it visible on some monitor.
            let overlap_w = (x + w).min(vx + vw) - x.max(vx);
            let overlap_h = (y + h).min(vy + vh) - y.max(vy);
            if overlap_w >= 160 && overlap_h >= 120 {
                Some((x, y, w, h))
            } else {
                None
            }
        }
    }

    /// Creates the frameless main window. `placement` (from a saved session)
    /// is honoured when valid; otherwise the window is centred on the work
    /// area of the primary monitor.
    pub fn create_main_window(
        title: &str,
        width: i32,
        height: i32,
        placement: Option<(i32, i32, i32, i32)>,
    ) -> Result<isize, String> {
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
            let style = WS_POPUP
                | WS_THICKFRAME
                | WS_MINIMIZEBOX
                | WS_MAXIMIZEBOX
                | WS_SYSMENU
                | WS_CLIPCHILDREN
                | WS_CLIPSIBLINGS;

            // Centre inside the work area (which excludes taskbars, wherever
            // the user keeps them) and never exceed it.
            let mut work = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            SystemParametersInfoW(
                SPI_GETWORKAREA,
                0,
                &mut work as *mut RECT as *mut core::ffi::c_void,
                0,
            );
            let work_w = (work.right - work.left).max(1);
            let work_h = (work.bottom - work.top).max(1);
            let (x, y, w, h) = match placement {
                Some((x, y, w, h)) => (x, y, w, h),
                None => {
                    let w = width.min(work_w);
                    let h = height.min(work_h);
                    (work.left + (work_w - w) / 2, work.top + (work_h - h) / 2, w, h)
                }
            };

            let hwnd = CreateWindowExW(
                0,
                class_name.as_ptr(),
                window_title.as_ptr(),
                style,
                x,
                y,
                w,
                h,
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

    pub fn show_main_window_maximized(hwnd: isize) {
        unsafe {
            ShowWindow(hwnd as HWND, SW_SHOWMAXIMIZED);
        }
    }

    /// Loads the application icon from an `.ico` file and assigns it to the
    /// window and its class: `WM_SETICON` drives the taskbar button, Alt+Tab
    /// and Task Manager, while the class icons cover queries that read the
    /// window class directly.
    pub fn set_window_icon(hwnd: isize, ico_path: &std::path::Path) {
        let Some(path) = ico_path.to_str() else {
            return;
        };
        let wide_path = wide(path);
        unsafe {
            let big = LoadImageW(
                std::ptr::null_mut(),
                wide_path.as_ptr(),
                IMAGE_ICON,
                0,
                0,
                LR_LOADFROMFILE | LR_DEFAULTSIZE,
            );
            let small = LoadImageW(
                std::ptr::null_mut(),
                wide_path.as_ptr(),
                IMAGE_ICON,
                16,
                16,
                LR_LOADFROMFILE,
            );
            if !big.is_null() {
                SendMessageW(hwnd as HWND, WM_SETICON, ICON_BIG as WPARAM, big as LPARAM);
                SetClassLongPtrW(hwnd as HWND, GCL_HICON, big as isize);
            }
            if !small.is_null() {
                SendMessageW(hwnd as HWND, WM_SETICON, ICON_SMALL as WPARAM, small as LPARAM);
                SendMessageW(hwnd as HWND, WM_SETICON, ICON_SMALL2 as WPARAM, small as LPARAM);
                SetClassLongPtrW(hwnd as HWND, GCL_HICONSM, small as isize);
            }
        }
    }

    /// Current outer window rectangle: `(x, y, w, h)`.
    pub fn window_rect(hwnd: isize) -> (i32, i32, i32, i32) {
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        unsafe {
            GetWindowRect(hwnd as HWND, &mut rect);
        }
        (rect.left, rect.top, rect.right - rect.left, rect.bottom - rect.top)
    }

    pub fn is_maximized(hwnd: isize) -> bool {
        unsafe { IsZoomed(hwnd as HWND) != 0 }
    }

    /// Placement to persist: the remembered normal rectangle plus the
    /// maximised flag (a maximised window reports its normal, restored
    /// geometry so un-maximising after a restart gives the expected size).
    pub fn window_state(hwnd: isize) -> (i32, i32, i32, i32, bool) {
        // While in F11 fullscreen persist the placement to restore on exit.
        if is_fullscreen(hwnd) {
            if let Some((x, y, w, h, maximized)) =
                FULLSCREEN_SAVED.lock().ok().and_then(|guard| *guard)
            {
                return (x, y, w, h, maximized);
            }
        }
        if unsafe { IsZoomed(hwnd as HWND) } != 0 {
            let normal = last_normal(hwnd).unwrap_or_else(|| window_rect(hwnd));
            (normal.0, normal.1, normal.2, normal.3, true)
        } else {
            remember_normal_placement(hwnd as HWND);
            let (x, y, w, h) = window_rect(hwnd);
            (x, y, w, h, false)
        }
    }

    pub fn destroy_main_window(hwnd: isize) {
        unsafe {
            DestroyWindow(hwnd as HWND);
        }
    }

    /// Destroys a single child window (used to close one tab's content
    /// browser without touching the rest of the window).
    pub fn destroy_child(child: isize) {
        unsafe {
            DestroyWindow(child as HWND);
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

    pub fn set_child_visible(child: isize, visible: bool) {
        unsafe {
            ShowWindow(child as HWND, if visible { SW_SHOWNA } else { SW_HIDE });
        }
    }

    /// Rounds the corners of a child window (e.g. a content browser in the
    /// Zen-style page card). `radius <= 0` removes the region again.
    pub fn set_child_round_region(child: isize, w: i32, h: i32, radius: i32) {
        unsafe {
            let raw = child as HWND;
            if radius <= 0 || w <= 0 || h <= 0 {
                SetWindowRgn(raw, std::ptr::null_mut(), 1);
                return;
            }
            let diameter = (radius * 2).max(2);
            let rgn = CreateRoundRectRgn(0, 0, w + 1, h + 1, diameter, diameter);
            if !rgn.is_null() {
                // On success the system owns the region.
                SetWindowRgn(raw, rgn, 1);
            }
        }
    }

    /// Moves a child window to the top of the sibling z-order (above the UI
    /// browser) without activating it.
    pub fn raise_child(child: isize) {
        unsafe {
            SetWindowPos(
                child as HWND,
                std::ptr::null_mut(), // HWND_TOP
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }

    /// Hands the current mouse drag over to the native window-move loop.
    /// Blocks until the user releases the mouse button; call on the UI thread.
    pub fn drag_window(hwnd: isize) {
        unsafe {
            ReleaseCapture();
            SendMessageW(hwnd as HWND, WM_NCLBUTTONDOWN, HTCAPTION as WPARAM, 0);
        }
    }

    pub fn minimize(hwnd: isize) {
        unsafe {
            ShowWindow(hwnd as HWND, SW_MINIMIZE);
        }
    }

    /// Maximize/restore inside the monitor work area. Never enters F11
    /// fullscreen (that is exclusively `toggle_fullscreen`).
    pub fn toggle_maximize(hwnd: isize) {
        if hwnd == 0 || is_fullscreen(hwnd) {
            return;
        }
        unsafe {
            if IsZoomed(hwnd as HWND) != 0 {
                ShowWindow(hwnd as HWND, SW_RESTORE);
            } else {
                ShowWindow(hwnd as HWND, SW_MAXIMIZE);
            }
        }
    }

    /// Whether F11 fullscreen is active for `hwnd`.
    /// The window currently in F11 fullscreen, 0 when none.
    pub fn fullscreen_hwnd() -> isize {
        FULLSCREEN_HWND.load(Ordering::SeqCst)
    }

    pub fn is_fullscreen(hwnd: isize) -> bool {
        hwnd != 0 && FULLSCREEN_HWND.load(Ordering::SeqCst) == hwnd
    }

    /// Toggles F11 fullscreen: the window covers the whole monitor (above
    /// the taskbar) and returns to the previous normal/maximised placement on
    /// exit. Returns whether fullscreen is now active.
    pub fn toggle_fullscreen(hwnd: isize) -> bool {
        if hwnd == 0 {
            return false;
        }
        unsafe {
            let raw = hwnd as HWND;
            if is_fullscreen(hwnd) {
                FULLSCREEN_HWND.store(0, Ordering::SeqCst);
                let saved = FULLSCREEN_SAVED.lock().ok().and_then(|mut guard| guard.take());
                if let Some((x, y, w, h, maximized)) = saved {
                    SetWindowPos(raw, HWND_NOTOPMOST, x, y, w, h, 0);
                    if maximized {
                        ShowWindow(raw, SW_MAXIMIZE);
                    }
                }
                false
            } else {
                let maximized = IsZoomed(raw) != 0;
                let normal = if maximized {
                    last_normal(hwnd).unwrap_or_else(|| window_rect(hwnd))
                } else {
                    remember_normal_placement(raw);
                    window_rect(hwnd)
                };
                if let Ok(mut guard) = FULLSCREEN_SAVED.lock() {
                    *guard = Some((normal.0, normal.1, normal.2, normal.3, maximized));
                }
                let monitor = MonitorFromWindow(raw, MONITOR_DEFAULTTONEAREST);
                let mut info: MONITORINFO = std::mem::zeroed();
                info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
                if GetMonitorInfoW(monitor, &mut info) == 0 {
                    return false;
                }
                let m = info.rcMonitor;
                FULLSCREEN_HWND.store(hwnd, Ordering::SeqCst);
                // Cover the whole monitor but stay out of the topmost band:
                // the Windows taskbar can then rise/appear above fullscreen
                // instead of being permanently hidden behind it.
                SetWindowPos(
                    raw,
                    HWND_TOP,
                    m.left,
                    m.top,
                    m.right - m.left,
                    m.bottom - m.top,
                    0,
                );
                SetForegroundWindow(raw);
                true
            }
        }
    }

    pub fn quit_main_loop() {
        unsafe {
            PostQuitMessage(0);
        }
    }

    // ── Native file dialogs (transfer .bun files) ───────────────────────

    fn dialog_filter(label: &str, pattern: &str) -> Vec<u16> {
        // "Label (*.bun)\0*.bun\0All files (*.*)\0*.*\0\0"
        let mut out = Vec::new();
        for part in [
            format!("{label} ({pattern})"),
            pattern.to_string(),
            "All files (*.*)".to_string(),
            "*.*".to_string(),
        ] {
            out.extend(part.encode_utf16());
            out.push(0);
        }
        out.push(0);
        out
    }

    fn buffer_to_path(buffer: &[u16]) -> Option<PathBuf> {
        let len = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
        if len == 0 {
            None
        } else {
            Some(PathBuf::from(OsString::from_wide(&buffer[..len])))
        }
    }

    /// Dev/test hook: `BUN_DIALOG_PATH=<file>` makes both transfer dialogs
    /// return that path without showing the native common dialog.
    fn dialog_override() -> Option<PathBuf> {
        if !super::super::dev_hooks_enabled() {
            return None;
        }
        std::env::var_os("BUN_DIALOG_PATH")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    }

    /// Native "Open" dialog for `.bun` transfer files. Modal to `owner`.
    pub fn open_file_dialog(owner: isize, title: &str, label: &str, pattern: &str) -> Option<PathBuf> {
        if let Some(path) = dialog_override() {
            return Some(path);
        }
        let mut buffer = vec![0u16; 1024];
        let filter = dialog_filter(label, pattern);
        let title_w = wide(title);
        let ext_w = wide("bun");
        let mut ofn: OPENFILENAMEW = unsafe { std::mem::zeroed() };
        ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
        ofn.hwndOwner = owner as HWND;
        ofn.lpstrFilter = filter.as_ptr();
        ofn.nFilterIndex = 1;
        ofn.lpstrFile = buffer.as_mut_ptr();
        ofn.nMaxFile = buffer.len() as u32;
        ofn.lpstrTitle = title_w.as_ptr();
        ofn.lpstrDefExt = ext_w.as_ptr();
        ofn.Flags = OFN_EXPLORER
            | OFN_FILEMUSTEXIST
            | OFN_PATHMUSTEXIST
            | OFN_NOCHANGEDIR
            | OFN_HIDEREADONLY;
        let ok = unsafe { GetOpenFileNameW(&mut ofn) };
        if ok == 0 {
            return None;
        }
        buffer_to_path(&buffer)
    }

    /// Native "Save" dialog for `.bun` transfer files. Modal to `owner`.
    pub fn save_file_dialog(
        owner: isize,
        title: &str,
        default_name: &str,
        label: &str,
        pattern: &str,
    ) -> Option<PathBuf> {
        if let Some(path) = dialog_override() {
            return Some(path);
        }
        let mut buffer = vec![0u16; 1024];
        let name: Vec<u16> = default_name.encode_utf16().collect();
        let copy_len = name.len().min(buffer.len() - 1);
        buffer[..copy_len].copy_from_slice(&name[..copy_len]);
        let filter = dialog_filter(label, pattern);
        let title_w = wide(title);
        // Default extension: taken from the suggested file name when it has
        // one (e.g. `.pdf` for downloads, `.bun` for transfer files).
        let derived_ext = default_name
            .rsplit('.')
            .next()
            .filter(|ext| {
                !ext.is_empty()
                    && ext.len() <= 10
                    && ext.chars().all(|c| c.is_ascii_alphanumeric())
            })
            .unwrap_or("bun")
            .to_string();
        let ext_w = wide(&derived_ext);
        let mut ofn: OPENFILENAMEW = unsafe { std::mem::zeroed() };
        ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
        ofn.hwndOwner = owner as HWND;
        ofn.lpstrFilter = filter.as_ptr();
        ofn.nFilterIndex = 1;
        ofn.lpstrFile = buffer.as_mut_ptr();
        ofn.nMaxFile = buffer.len() as u32;
        ofn.lpstrTitle = title_w.as_ptr();
        ofn.lpstrDefExt = ext_w.as_ptr();
        ofn.Flags = OFN_EXPLORER
            | OFN_PATHMUSTEXIST
            | OFN_OVERWRITEPROMPT
            | OFN_NOCHANGEDIR
            | OFN_HIDEREADONLY;
        let ok = unsafe { GetSaveFileNameW(&mut ofn) };
        if ok == 0 {
            return None;
        }
        buffer_to_path(&buffer)
    }

    // ── "⋮" menu popup window ───────────────────────────────────────────

    const MENU_CLASS_NAME: &str = "BunMenuWindow";
    static MENU_REGISTERED: AtomicBool = AtomicBool::new(false);

    /// Popup background before its page paints: RGB(18, 20, 29).
    const MENU_BG_COLOR: u32 = 0x001D_1412;

    /// WndProc of the frameless menu popup. The popup is a real top-level
    /// window (WS_POPUP, owned by the main window) so it can float above the
    /// content browser. It closes itself as soon as it loses activation —
    /// exactly like a native popup menu — or on WM_CLOSE (Esc / action click).
    unsafe extern "system" fn menu_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_ACTIVATE => {
                if (wparam & 0xFFFF) == 0 {
                    // WA_INACTIVE: focus moved elsewhere -> close via a posted
                    // message so we never destroy the window inside its own
                    // activation callback.
                    PostMessageW(hwnd, WM_CLOSE, 0, 0);
                    return 0;
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            WM_CLOSE => {
                host::close_menu_by_popup_hwnd(hwnd as isize);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }

    unsafe fn apply_popup_region(hwnd: HWND, w: i32, h: i32, scale: f32) {
        let scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        };
        // Matches the 18px CSS radius of .menu / .findbar / .bm-panel.
        let radius = ((18.0 * scale).round() as i32).max(6);
        let rgn = CreateRoundRectRgn(0, 0, w + 1, h + 1, radius * 2, radius * 2);
        if !rgn.is_null() {
            // On success the system owns the region.
            SetWindowRgn(hwnd, rgn, 1);
        }
    }

    unsafe fn register_menu_class(instance: *mut core::ffi::c_void) -> Result<(), String> {
        let class_name = wide(MENU_CLASS_NAME);
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(menu_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: instance,
            hIcon: std::ptr::null_mut(),
            hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
            hbrBackground: CreateSolidBrush(MENU_BG_COLOR),
            lpszMenuName: std::ptr::null(),
            lpszClassName: class_name.as_ptr(),
            hIconSm: std::ptr::null_mut(),
        };
        if RegisterClassExW(&wc) == 0 {
            let err = std::io::Error::last_os_error();
            // ERROR_CLASS_ALREADY_EXISTS
            if err.raw_os_error() != Some(1410) {
                return Err(format!("RegisterClassExW (menu) failed: {err}"));
            }
        }
        Ok(())
    }

    /// Creates the frameless popup window that hosts the "⋮" menu. `owner` is
    /// the main window (keeps the popup above it and tied to its lifetime).
    pub fn create_popup_window(
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        owner: isize,
        scale: f32,
    ) -> Result<isize, String> {
        unsafe {
            let instance = GetModuleHandleW(std::ptr::null());
            if !MENU_REGISTERED.swap(true, Ordering::SeqCst) {
                if let Err(err) = register_menu_class(instance) {
                    MENU_REGISTERED.store(false, Ordering::SeqCst);
                    return Err(err);
                }
            }
            let class_name = wide(MENU_CLASS_NAME);
            let title = wide("Bun menu");
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                class_name.as_ptr(),
                title.as_ptr(),
                WS_POPUP | WS_CLIPCHILDREN,
                x,
                y,
                w,
                h,
                owner as HWND,
                std::ptr::null_mut(),
                instance,
                std::ptr::null(),
            );
            if hwnd.is_null() {
                return Err(format!(
                    "CreateWindowExW (menu) failed: {}",
                    std::io::Error::last_os_error()
                ));
            }
            apply_popup_region(hwnd, w, h, scale);
            Ok(hwnd as isize)
        }
    }

    /// Shows and activates the menu popup (activation is what lets it close
    /// itself when the user clicks anywhere else).
    pub fn show_popup_window(hwnd: isize) {
        unsafe {
            ShowWindow(hwnd as HWND, SW_SHOW);
            SetForegroundWindow(hwnd as HWND);
        }
    }

    pub fn destroy_popup_window(hwnd: isize) {
        unsafe {
            DestroyWindow(hwnd as HWND);
        }
    }

    pub fn resize_popup_window(hwnd: isize, x: i32, y: i32, w: i32, h: i32, scale: f32) {
        unsafe {
            let raw = hwnd as HWND;
            SetWindowPos(raw, std::ptr::null_mut(), x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
            apply_popup_region(raw, w, h, scale);
        }
    }

    // ── Find-in-page bar popup window ────────────────────────────────────

    const FINDBAR_CLASS_NAME: &str = "BunFindBarWindow";
    static FINDBAR_REGISTERED: AtomicBool = AtomicBool::new(false);

    /// WndProc of the frameless find bar popup. Unlike the menu it does NOT
    /// close when it loses activation: the user keeps clicking/typing in the
    /// page while the bar stays open. WM_CLOSE (Esc from the bar) closes it.
    unsafe extern "system" fn findbar_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_CLOSE => {
                host::close_findbar_by_popup_hwnd(hwnd as isize);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }

    unsafe fn register_findbar_class(instance: *mut core::ffi::c_void) -> Result<(), String> {
        let class_name = wide(FINDBAR_CLASS_NAME);
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(findbar_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: instance,
            hIcon: std::ptr::null_mut(),
            hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
            hbrBackground: CreateSolidBrush(MENU_BG_COLOR),
            lpszMenuName: std::ptr::null(),
            lpszClassName: class_name.as_ptr(),
            hIconSm: std::ptr::null_mut(),
        };
        if RegisterClassExW(&wc) == 0 {
            let err = std::io::Error::last_os_error();
            if err.raw_os_error() != Some(1410) {
                return Err(format!("RegisterClassExW (findbar) failed: {err}"));
            }
        }
        Ok(())
    }

    /// Creates the frameless popup window that hosts the find bar.
    pub fn create_findbar_window(
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        owner: isize,
        scale: f32,
    ) -> Result<isize, String> {
        unsafe {
            let instance = GetModuleHandleW(std::ptr::null());
            if !FINDBAR_REGISTERED.swap(true, Ordering::SeqCst) {
                if let Err(err) = register_findbar_class(instance) {
                    FINDBAR_REGISTERED.store(false, Ordering::SeqCst);
                    return Err(err);
                }
            }
            let class_name = wide(FINDBAR_CLASS_NAME);
            let title = wide("Bun find bar");
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                class_name.as_ptr(),
                title.as_ptr(),
                WS_POPUP | WS_CLIPCHILDREN,
                x,
                y,
                w,
                h,
                owner as HWND,
                std::ptr::null_mut(),
                instance,
                std::ptr::null(),
            );
            if hwnd.is_null() {
                return Err(format!(
                    "CreateWindowExW (findbar) failed: {}",
                    std::io::Error::last_os_error()
                ));
            }
            apply_popup_region(hwnd, w, h, scale);
            Ok(hwnd as isize)
        }
    }

    /// Shows and activates the find bar so the user can type right away.
    pub fn show_findbar_window(hwnd: isize) {
        unsafe {
            ShowWindow(hwnd as HWND, SW_SHOW);
            SetForegroundWindow(hwnd as HWND);
        }
    }

    pub fn destroy_findbar_window(hwnd: isize) {
        unsafe {
            DestroyWindow(hwnd as HWND);
        }
    }

    pub fn move_findbar_window(hwnd: isize, x: i32, y: i32, w: i32, h: i32, scale: f32) {
        unsafe {
            let raw = hwnd as HWND;
            SetWindowPos(raw, std::ptr::null_mut(), x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
            apply_popup_region(raw, w, h, scale);
        }
    }

    // ── Bookmarks popup window ────────────────────────────────────────────

    const BOOKMARKS_POPUP_CLASS_NAME: &str = "BunBookmarksWindow";
    static BOOKMARKS_POPUP_REGISTERED: AtomicBool = AtomicBool::new(false);

    /// WndProc of the frameless bookmarks popup: closes on loss of activation
    /// (click outside) or WM_CLOSE (Esc / action).
    unsafe extern "system" fn bookmarks_popup_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_ACTIVATE => {
                if (wparam & 0xFFFF) == 0 {
                    PostMessageW(hwnd, WM_CLOSE, 0, 0);
                    return 0;
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            WM_CLOSE => {
                host::close_bookmarks_by_popup_hwnd(hwnd as isize);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }

    unsafe fn register_bookmarks_popup_class(instance: *mut core::ffi::c_void) -> Result<(), String> {
        let class_name = wide(BOOKMARKS_POPUP_CLASS_NAME);
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(bookmarks_popup_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: instance,
            hIcon: std::ptr::null_mut(),
            hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
            hbrBackground: CreateSolidBrush(MENU_BG_COLOR),
            lpszMenuName: std::ptr::null(),
            lpszClassName: class_name.as_ptr(),
            hIconSm: std::ptr::null_mut(),
        };
        if RegisterClassExW(&wc) == 0 {
            let err = std::io::Error::last_os_error();
            if err.raw_os_error() != Some(1410) {
                return Err(format!("RegisterClassExW (bookmarks) failed: {err}"));
            }
        }
        Ok(())
    }

    pub fn create_bookmarks_popup_window(
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        owner: isize,
        scale: f32,
    ) -> Result<isize, String> {
        unsafe {
            let instance = GetModuleHandleW(std::ptr::null());
            if !BOOKMARKS_POPUP_REGISTERED.swap(true, Ordering::SeqCst) {
                if let Err(err) = register_bookmarks_popup_class(instance) {
                    BOOKMARKS_POPUP_REGISTERED.store(false, Ordering::SeqCst);
                    return Err(err);
                }
            }
            let class_name = wide(BOOKMARKS_POPUP_CLASS_NAME);
            let title = wide("Bun bookmarks");
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                class_name.as_ptr(),
                title.as_ptr(),
                WS_POPUP | WS_CLIPCHILDREN,
                x,
                y,
                w,
                h,
                owner as HWND,
                std::ptr::null_mut(),
                instance,
                std::ptr::null(),
            );
            if hwnd.is_null() {
                return Err(format!(
                    "CreateWindowExW (bookmarks) failed: {}",
                    std::io::Error::last_os_error()
                ));
            }
            apply_popup_region(hwnd, w, h, scale);
            Ok(hwnd as isize)
        }
    }

    pub fn show_bookmarks_popup_window(hwnd: isize) {
        unsafe {
            ShowWindow(hwnd as HWND, SW_SHOW);
            SetForegroundWindow(hwnd as HWND);
        }
    }

    pub fn destroy_bookmarks_popup_window(hwnd: isize) {
        unsafe {
            DestroyWindow(hwnd as HWND);
        }
    }

    pub fn resize_bookmarks_popup_window(
        hwnd: isize,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        scale: f32,
    ) {
        unsafe {
            let raw = hwnd as HWND;
            SetWindowPos(raw, std::ptr::null_mut(), x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
            apply_popup_region(raw, w, h, scale);
        }
    }

    /// Converts a point in `owner`'s client coordinates to screen coordinates.
    pub fn client_to_screen(owner: isize, x: i32, y: i32) -> (i32, i32) {
        unsafe {
            let mut point = POINT { x, y };
            ClientToScreen(owner as HWND, &mut point);
            (point.x, point.y)
        }
    }

    // ── Extension popup window ───────────────────────────────────────────

    const EXT_POPUP_CLASS_NAME: &str = "BunExtPopupWindow";
    static EXT_POPUP_REGISTERED: AtomicBool = AtomicBool::new(false);

    /// WndProc of the frameless extension popup: closes when it loses
    /// activation (like the "⋮" menu) or on WM_CLOSE.
    unsafe extern "system" fn ext_popup_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_ACTIVATE => {
                if (wparam & 0xFFFF) == 0 {
                    PostMessageW(hwnd, WM_CLOSE, 0, 0);
                    return 0;
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            WM_CLOSE => {
                host::close_ext_popup_by_hwnd(hwnd as isize);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }

    unsafe fn register_ext_popup_class(instance: *mut core::ffi::c_void) -> Result<(), String> {
        let class_name = wide(EXT_POPUP_CLASS_NAME);
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(ext_popup_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: instance,
            hIcon: std::ptr::null_mut(),
            hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
            hbrBackground: CreateSolidBrush(MENU_BG_COLOR),
            lpszMenuName: std::ptr::null(),
            lpszClassName: class_name.as_ptr(),
            hIconSm: std::ptr::null_mut(),
        };
        if RegisterClassExW(&wc) == 0 {
            let err = std::io::Error::last_os_error();
            if err.raw_os_error() != Some(1410) {
                return Err(format!("RegisterClassExW (ext popup) failed: {err}"));
            }
        }
        Ok(())
    }

    pub fn create_ext_popup_window(
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        owner: isize,
        scale: f32,
    ) -> Result<isize, String> {
        unsafe {
            let instance = GetModuleHandleW(std::ptr::null());
            if !EXT_POPUP_REGISTERED.swap(true, Ordering::SeqCst) {
                if let Err(err) = register_ext_popup_class(instance) {
                    EXT_POPUP_REGISTERED.store(false, Ordering::SeqCst);
                    return Err(err);
                }
            }
            let class_name = wide(EXT_POPUP_CLASS_NAME);
            let title = wide("Bun extension");
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                class_name.as_ptr(),
                title.as_ptr(),
                WS_POPUP | WS_CLIPCHILDREN,
                x,
                y,
                w,
                h,
                owner as HWND,
                std::ptr::null_mut(),
                instance,
                std::ptr::null(),
            );
            if hwnd.is_null() {
                return Err(format!(
                    "CreateWindowExW (ext popup) failed: {}",
                    std::io::Error::last_os_error()
                ));
            }
            apply_popup_region(hwnd, w, h, scale);
            Ok(hwnd as isize)
        }
    }

    pub fn show_ext_popup_window(hwnd: isize) {
        unsafe {
            ShowWindow(hwnd as HWND, SW_SHOW);
            SetForegroundWindow(hwnd as HWND);
        }
    }

    pub fn destroy_ext_popup_window(hwnd: isize) {
        unsafe {
            DestroyWindow(hwnd as HWND);
        }
    }

    pub fn resize_ext_popup_window(hwnd: isize, x: i32, y: i32, w: i32, h: i32, scale: f32) {
        unsafe {
            let raw = hwnd as HWND;
            SetWindowPos(raw, std::ptr::null_mut(), x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
            apply_popup_region(raw, w, h, scale);
        }
    }

    /// Native folder picker (used for "Load unpacked extension"). Honours the
    /// `BUN_DIALOG_PATH` dev/test hook.
    pub fn open_folder_dialog(owner: isize, title: &str) -> Option<PathBuf> {
        if let Some(path) = dialog_override() {
            return Some(path);
        }
        unsafe {
            let title_w = wide(title);
            let mut display = vec![0u16; 260];
            let bi = BROWSEINFOW {
                hwndOwner: owner as HWND,
                pidlRoot: std::ptr::null_mut(),
                pszDisplayName: display.as_mut_ptr(),
                lpszTitle: title_w.as_ptr(),
                ulFlags: BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE,
                lpfn: None,
                lParam: 0,
                iImage: 0,
            };
            let pidl = SHBrowseForFolderW(&bi);
            if pidl.is_null() {
                return None;
            }
            let mut path = vec![0u16; 1024];
            let ok = SHGetPathFromIDListW(pidl, path.as_mut_ptr());
            CoTaskMemFree(pidl as *const core::ffi::c_void);
            if ok == 0 {
                return None;
            }
            let len = path.iter().position(|&c| c == 0).unwrap_or(0);
            if len == 0 {
                return None;
            }
            Some(PathBuf::from(OsString::from_wide(&path[..len])))
        }
    }

    /// Work area `(x, y, w, h)` of the monitor that contains `owner`.
    pub fn work_area(owner: isize) -> (i32, i32, i32, i32) {
        unsafe {
            let monitor = MonitorFromWindow(owner as HWND, MONITOR_DEFAULTTONEAREST);
            let mut info: MONITORINFO = std::mem::zeroed();
            info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
            if GetMonitorInfoW(monitor, &mut info) != 0 {
                let r = info.rcWork;
                (r.left, r.top, r.right - r.left, r.bottom - r.top)
            } else {
                let vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
                let vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
                let vw = GetSystemMetrics(SM_CXVIRTUALSCREEN);
                let vh = GetSystemMetrics(SM_CYVIRTUALSCREEN);
                (vx, vy, vw, vh)
            }
        }
    }

    /// DPI scale (1.0 = 96 DPI) of the monitor of `hwnd`'s window.
    pub fn dpi_scale(hwnd: isize) -> f32 {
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

    #[cfg(test)]
    mod tests {
        use super::*;

        fn reframe(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
            RECT {
                left,
                top,
                right,
                bottom,
            }
        }

        #[test]
        fn no_autohide_edges_leaves_rect_untouched() {
            let mut r = reframe(0, 0, 1920, 1080);
            inset_autohide_edges(&mut r, 0, AUTO_HIDE_TASKBAR_INSET);
            assert_eq!((r.left, r.top, r.right, r.bottom), (0, 0, 1920, 1080));
        }

        #[test]
        fn autohide_edge_insets_only_matching_side() {
            let mut bottom = reframe(0, 0, 1920, 1080);
            inset_autohide_edges(&mut bottom, EDGE_BOTTOM, AUTO_HIDE_TASKBAR_INSET);
            assert_eq!(
                (bottom.left, bottom.top, bottom.right, bottom.bottom),
                (0, 0, 1920, 1080 - AUTO_HIDE_TASKBAR_INSET)
            );

            let mut top_left = reframe(0, 0, 1920, 1080);
            inset_autohide_edges(&mut top_left, EDGE_TOP | EDGE_LEFT, AUTO_HIDE_TASKBAR_INSET);
            assert_eq!(
                (top_left.left, top_left.top, top_left.right, top_left.bottom),
                (AUTO_HIDE_TASKBAR_INSET, AUTO_HIDE_TASKBAR_INSET, 1920, 1080)
            );

            let mut right = reframe(0, 0, 1920, 1080);
            inset_autohide_edges(&mut right, EDGE_RIGHT, AUTO_HIDE_TASKBAR_INSET);
            assert_eq!(
                (right.left, right.top, right.right, right.bottom),
                (0, 0, 1920 - AUTO_HIDE_TASKBAR_INSET, 1080)
            );
        }
    }
}

#[cfg(target_os = "windows")]
pub use imp::*;

#[cfg(target_os = "linux")]
#[path = "window_linux.rs"]
mod imp;
#[cfg(target_os = "linux")]
pub use imp::*;
