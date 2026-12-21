//! Linux (X11/XWayland) window backend: frameless, resizable, EWMH-managed.
//!
//! The public API mirrors the Win32 backend in `window.rs`; window handles
//! are X11 Window IDs stored in `isize`. CEF child browsers are embedded as
//! child X11 windows. Resize grips are thin override-redirect InputOnly
//! windows along the main window edges that hand `_NET_WM_MOVERESIZE` to the
//! window manager (so resizing works even over the CEF content windows).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use x11rb::connection::Connection;
use x11rb::protocol::xproto::*;
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;
use x11rb::{COPY_DEPTH_FROM_PARENT, COPY_FROM_PARENT};

use bam_shell::Rect;

use super::super::host;

static QUIT: AtomicBool = AtomicBool::new(false);
static FULLSCREEN_HWND: AtomicIsize = AtomicIsize::new(0);
static X: OnceLock<Mutex<XState>> = OnceLock::new();

/// Grip / resize border thickness in physical pixels.
const GRIP: i32 = 6;

struct Cursors {
    h: Cursor,
    v: Cursor,
    tl: Cursor,
    tr: Cursor,
    bl: Cursor,
    br: Cursor,
}

struct Atoms {
    wm_protocols: Atom,
    wm_delete: Atom,
    net_wm_name: Atom,
    utf8_string: Atom,
    net_wm_state: Atom,
    max_vert: Atom,
    max_horz: Atom,
    fullscreen: Atom,
    net_wm_moveresize: Atom,
    net_workarea: Atom,
    net_current_desktop: Atom,
    net_wm_icon: Atom,
    net_wm_window_type: Atom,
    net_wm_window_type_normal: Atom,
    motif_wm_hints: Atom,
    wm_change_state: Atom,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Main,
    Popup,
}

struct WinInfo {
    kind: Kind,
    grips: Vec<Window>,
    normal: (i32, i32, i32, i32),
    last_size: (u16, u16),
}

struct XState {
    conn: RustConnection,
    screen_num: usize,
    root: Window,
    black: u32,
    atoms: Atoms,
    cursors: Cursors,
    windows: HashMap<Window, WinInfo>,
    /// Grip window -> (main window, EWMH resize direction 0..=7).
    grips: HashMap<Window, (Window, u32)>,
}

impl XState {
    fn connect() -> Result<Self, String> {
        let (conn, screen_num) =
            x11rb::connect(None).map_err(|err| format!("cannot connect to X11 display: {err}"))?;
        let screen = conn.setup().roots.get(screen_num).ok_or("no X11 screen")?;
        let root = screen.root;
        let black = screen.black_pixel;
        let atom = |name: &[u8]| -> Result<Atom, String> {
            conn.intern_atom(false, name)
                .map_err(|e| e.to_string())?
                .reply()
                .map(|r| r.atom)
                .map_err(|e| e.to_string())
        };
        let atoms = Atoms {
            wm_protocols: atom(b"WM_PROTOCOLS")?,
            wm_delete: atom(b"WM_DELETE_WINDOW")?,
            net_wm_name: atom(b"_NET_WM_NAME")?,
            utf8_string: atom(b"UTF8_STRING")?,
            net_wm_state: atom(b"_NET_WM_STATE")?,
            max_vert: atom(b"_NET_WM_STATE_MAXIMIZED_VERT")?,
            max_horz: atom(b"_NET_WM_STATE_MAXIMIZED_HORZ")?,
            fullscreen: atom(b"_NET_WM_STATE_FULLSCREEN")?,
            net_wm_moveresize: atom(b"_NET_WM_MOVERESIZE")?,
            net_workarea: atom(b"_NET_WORKAREA")?,
            net_current_desktop: atom(b"_NET_CURRENT_DESKTOP")?,
            net_wm_icon: atom(b"_NET_WM_ICON")?,
            net_wm_window_type: atom(b"_NET_WM_WINDOW_TYPE")?,
            net_wm_window_type_normal: atom(b"_NET_WM_WINDOW_TYPE_NORMAL")?,
            motif_wm_hints: atom(b"_MOTIF_WM_HINTS")?,
            wm_change_state: atom(b"WM_CHANGE_STATE")?,
        };

        // Cursor font glyphs: standard X11 cursorfont.h indices.
        let font = conn.generate_id().map_err(|e| e.to_string())?;
        conn.open_font(font, b"cursor").map_err(|e| e.to_string())?;
        let glyph = |code: u16| -> Result<Cursor, String> {
            let cid = conn.generate_id().map_err(|e| e.to_string())?;
            conn.create_glyph_cursor(
                cid, font, font, code, code, 0, 0, 0, 0xffff, 0xffff, 0xffff,
            )
            .map_err(|e| e.to_string())?;
            Ok(cid)
        };
        let cursors = Cursors {
            h: glyph(108)?,  // XC_sb_h_double_arrow
            v: glyph(116)?,  // XC_sb_v_double_arrow
            tl: glyph(134)?, // XC_top_left_corner
            tr: glyph(136)?, // XC_top_right_corner
            bl: glyph(12)?,  // XC_bottom_left_corner
            br: glyph(14)?,  // XC_bottom_right_corner
        };
        conn.flush().map_err(|e| e.to_string())?;
        Ok(Self {
            conn,
            screen_num,
            root,
            black,
            atoms,
            cursors,
            windows: HashMap::new(),
            grips: HashMap::new(),
        })
    }
}

fn with_x<R>(default: R, f: impl FnOnce(&mut XState) -> R) -> R {
    if X.get().is_none() {
        match XState::connect() {
            Ok(state) => {
                let _ = X.set(Mutex::new(state));
            }
            Err(err) => {
                host::host_log(&format!("x11: {err}"));
                return default;
            }
        }
    }
    match X.get().and_then(|m| m.lock().ok()) {
        Some(mut guard) => f(&mut guard),
        None => default,
    }
}

fn try_x<R>(f: impl FnOnce(&mut XState) -> Result<R, String>) -> Result<R, String> {
    if X.get().is_none() {
        let state = XState::connect()?;
        let _ = X.set(Mutex::new(state));
    }
    let mut guard = X
        .get()
        .ok_or("X11 not initialized")?
        .lock()
        .map_err(|_| "X11 state poisoned".to_string())?;
    f(&mut guard)
}

impl XState {
    fn send_root_message(&mut self, window: Window, kind: Atom, data: [u32; 5]) -> Result<(), String> {
        let event = ClientMessageEvent::new(32, window, kind, data);
        self.conn
            .send_event(
                false,
                self.root,
                EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
                event,
            )
            .map_err(|err| err.to_string())?;
        self.conn.flush().map_err(|err| err.to_string())?;
        Ok(())
    }

    fn state_has(&mut self, window: Window, atom: Atom) -> bool {
        match self
            .conn
            .get_property(false, window, self.atoms.net_wm_state, AtomEnum::ATOM, 0, 1024)
            .map_err(|e| e.to_string())
            .and_then(|cookie| cookie.reply().map_err(|e| e.to_string()))
        {
            Ok(reply) => reply
                .value32()
                .map(|mut values| values.any(|value| value == atom))
                .unwrap_or(false),
            Err(_) => false,
        }
    }

    fn is_maximized_raw(&mut self, window: Window) -> bool {
        self.state_has(window, self.atoms.max_vert) || self.state_has(window, self.atoms.max_horz)
    }

    fn outer_rect(&mut self, window: Window) -> (i32, i32, i32, i32) {
        let (w, h) = self
            .conn
            .get_geometry(window)
            .ok()
            .and_then(|c| c.reply().ok())
            .map(|g| (g.width as i32, g.height as i32))
            .unwrap_or((1, 1));
        let (x, y) = self
            .conn
            .translate_coordinates(window, self.root, 0, 0)
            .ok()
            .and_then(|c| c.reply().ok())
            .map(|r| (r.dst_x as i32, r.dst_y as i32))
            .unwrap_or((0, 0));
        (x, y, w, h)
    }

    fn work_area_raw(&mut self) -> (i32, i32, i32, i32) {
        let screen = &self.conn.setup().roots[self.screen_num];
        let fallback = (
            0,
            0,
            screen.width_in_pixels as i32,
            screen.height_in_pixels as i32,
        );
        let desktop = self
            .conn
            .get_property(
                false,
                self.root,
                self.atoms.net_current_desktop,
                AtomEnum::CARDINAL,
                0,
                1,
            )
            .ok()
            .and_then(|c| c.reply().ok())
            .and_then(|r| r.value32().and_then(|mut v| v.next()))
            .unwrap_or(0) as usize;
        let reply = self
            .conn
            .get_property(
                false,
                self.root,
                self.atoms.net_workarea,
                AtomEnum::CARDINAL,
                0,
                1024,
            )
            .ok()
            .and_then(|c| c.reply().ok());
        if let Some(reply) = reply {
            let values: Vec<u32> = reply
                .value32()
                .map(|it| it.collect())
                .unwrap_or_default();
            let base = desktop * 4;
            if values.len() >= base + 4 {
                let (w, h) = (values[base + 2] as i32, values[base + 3] as i32);
                if w > 0 && h > 0 {
                    return (values[base] as i32, values[base + 1] as i32, w, h);
                }
            }
        }
        fallback
    }

    fn dpi_scale_raw(&mut self) -> f32 {
        let reply = self
            .conn
            .get_property(
                false,
                self.root,
                AtomEnum::RESOURCE_MANAGER,
                AtomEnum::STRING,
                0,
                65536,
            )
            .ok()
            .and_then(|c| c.reply().ok());
        if let Some(reply) = reply {
            let text = String::from_utf8_lossy(&reply.value);
            for line in text.lines() {
                let line = line.trim();
                if let Some(rest) = line.strip_prefix("Xft.dpi:") {
                    if let Ok(dpi) = rest.trim().parse::<f32>() {
                        if dpi >= 48.0 && dpi <= 384.0 {
                            return dpi / 96.0;
                        }
                    }
                }
            }
        }
        1.0
    }

    fn grips_visible(&mut self, window: Window) -> bool {
        if FULLSCREEN_HWND.load(Ordering::SeqCst) == window as isize {
            return false;
        }
        !self.is_maximized_raw(window)
    }

    fn layout_grips(&mut self, window: Window) {
        let visible = self.grips_visible(window);
        let grips = self
            .windows
            .get(&window)
            .map(|info| info.grips.clone())
            .unwrap_or_default();
        if grips.len() != 8 {
            return;
        }
        if !visible {
            for grip in &grips {
                let _ = self.conn.unmap_window(*grip);
            }
            let _ = self.conn.flush();
            return;
        }
        let (x, y, w, h) = self.outer_rect(window);
        let t = GRIP;
        // TL, T, TR, R, BR, B, BL, L
        let rects: [(i32, i32, i32, i32); 8] = [
            (x, y, t, t),
            (x + t, y, (w - 2 * t).max(1), t),
            (x + w - t, y, t, t),
            (x + w - t, y + t, t, (h - 2 * t).max(1)),
            (x + w - t, y + h - t, t, t),
            (x + t, y + h - t, (w - 2 * t).max(1), t),
            (x, y + h - t, t, t),
            (x, y + t, t, (h - 2 * t).max(1)),
        ];
        for (grip, (gx, gy, gw, gh)) in grips.iter().zip(rects) {
            let _ = self.conn.configure_window(
                *grip,
                &ConfigureWindowAux::new()
                    .x(gx)
                    .y(gy)
                    .width(gw.max(1) as u32)
                    .height(gh.max(1) as u32)
                    .stack_mode(StackMode::ABOVE),
            );
            let _ = self.conn.map_window(*grip);
        }
        let _ = self.conn.flush();
    }

    fn create_grips(&mut self, window: Window) -> Result<Vec<Window>, String> {
        let cursor_ids = [
            self.cursors.tl,
            self.cursors.v,
            self.cursors.tr,
            self.cursors.h,
            self.cursors.br,
            self.cursors.v,
            self.cursors.bl,
            self.cursors.h,
        ];
        let mut grips = Vec::with_capacity(8);
        for (direction, cursor) in cursor_ids.into_iter().enumerate() {
            let grip = self.conn.generate_id().map_err(|e| e.to_string())?;
            let aux = CreateWindowAux::new()
                .override_redirect(1u32)
                .event_mask(
                    EventMask::BUTTON_PRESS
                        | EventMask::BUTTON_RELEASE
                        | EventMask::ENTER_WINDOW
                        | EventMask::LEAVE_WINDOW,
                )
                .cursor(cursor);
            self.conn
                .create_window(
                    COPY_DEPTH_FROM_PARENT,
                    grip,
                    self.root,
                    0,
                    0,
                    1,
                    1,
                    0,
                    WindowClass::INPUT_ONLY,
                    COPY_FROM_PARENT,
                    &aux,
                )
                .map_err(|e| e.to_string())?;
            self.grips.insert(grip, (window, direction as u32));
            grips.push(grip);
        }
        Ok(grips)
    }

    fn destroy_window_state(&mut self, window: Window) {
        if let Some(info) = self.windows.remove(&window) {
            for grip in info.grips {
                self.grips.remove(&grip);
                let _ = self.conn.destroy_window(grip);
            }
        }
    }

    fn create_popup_raw(
        &mut self,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
    ) -> Result<Window, String> {
        let win = self.conn.generate_id().map_err(|e| e.to_string())?;
        let aux = CreateWindowAux::new()
            .background_pixel(self.black)
            .override_redirect(1u32)
            .event_mask(
                EventMask::STRUCTURE_NOTIFY | EventMask::PROPERTY_CHANGE | EventMask::EXPOSURE,
            );
        self.conn
            .create_window(
                COPY_DEPTH_FROM_PARENT,
                win,
                self.root,
                x as i16,
                y as i16,
                w.max(1) as u16,
                h.max(1) as u16,
                0,
                WindowClass::INPUT_OUTPUT,
                COPY_FROM_PARENT,
                &aux,
            )
            .map_err(|e| e.to_string())?;
        let _ = self.conn.change_property32(
            PropMode::REPLACE,
            win,
            self.atoms.wm_protocols,
            AtomEnum::ATOM,
            &[self.atoms.wm_delete],
        );
        let _ = self.conn.change_property8(
            PropMode::REPLACE,
            win,
            AtomEnum::WM_CLASS,
            AtomEnum::STRING,
            b"Bam\0Bam\0",
        );
        self.windows.insert(
            win,
            WinInfo {
                kind: Kind::Popup,
                grips: Vec::new(),
                normal: (x, y, w, h),
                last_size: (w.max(1) as u16, h.max(1) as u16),
            },
        );
        self.conn.flush().map_err(|e| e.to_string())?;
        Ok(win)
    }

    fn destroy_raw(&mut self, window: Window) {
        self.destroy_window_state(window);
        let _ = self.conn.destroy_window(window);
        let _ = self.conn.flush();
    }
}

// ── Public API (mirrors the Win32 backend) ──────────────────────────────

pub fn enable_dpi_awareness() {}

pub fn set_app_user_model_id(_id: &str) {}

pub fn sanitize_bounds(x: i32, y: i32, w: i32, h: i32) -> Option<(i32, i32, i32, i32)> {
    if w < 480 || h < 320 || w > 16384 || h > 16384 {
        return None;
    }
    let (vw, vh) = try_x(|x| {
        let screen = &x.conn.setup().roots[x.screen_num];
        Ok((screen.width_in_pixels as i32, screen.height_in_pixels as i32))
    })
    .unwrap_or((1920, 1080));
    if w > vw || h > vh {
        return None;
    }
    let overlap_w = (x + w).min(vw) - x.max(0);
    let overlap_h = (y + h).min(vh) - y.max(0);
    if overlap_w >= 160 && overlap_h >= 120 {
        Some((x, y, w, h))
    } else {
        None
    }
}

pub fn create_main_window(
    title: &str,
    width: i32,
    height: i32,
    placement: Option<(i32, i32, i32, i32)>,
) -> Result<isize, String> {
    try_x(|x| {
        let (wx, wy, ww, wh) = x.work_area_raw();
        let (px, py, pw, ph) = match placement {
            Some((px, py, pw, ph)) => (px, py, pw, ph),
            None => {
                let w = width.min(ww).max(480);
                let h = height.min(wh).max(320);
                (wx + (ww - w) / 2, wy + (wh - h) / 2, w, h)
            }
        };
        let win = x.conn.generate_id().map_err(|e| e.to_string())?;
        let aux = CreateWindowAux::new()
            .background_pixel(x.black)
            .border_pixel(x.black)
            .event_mask(
                EventMask::STRUCTURE_NOTIFY
                    | EventMask::PROPERTY_CHANGE
                    | EventMask::FOCUS_CHANGE
                    | EventMask::EXPOSURE,
            );
        x.conn
            .create_window(
                COPY_DEPTH_FROM_PARENT,
                win,
                x.root,
                px as i16,
                py as i16,
                pw.max(1) as u16,
                ph.max(1) as u16,
                0,
                WindowClass::INPUT_OUTPUT,
                COPY_FROM_PARENT,
                &aux,
            )
            .map_err(|e| e.to_string())?;
        // Frameless (no WM decorations), normal window type, close protocol.
        let _ = x.conn.change_property32(
            PropMode::REPLACE,
            win,
            x.atoms.motif_wm_hints,
            x.atoms.motif_wm_hints,
            &[2u32, 0, 0, 0, 0],
        );
        let _ = x.conn.change_property32(
            PropMode::REPLACE,
            win,
            x.atoms.net_wm_window_type,
            AtomEnum::ATOM,
            &[x.atoms.net_wm_window_type_normal],
        );
        let _ = x.conn.change_property32(
            PropMode::REPLACE,
            win,
            x.atoms.wm_protocols,
            AtomEnum::ATOM,
            &[x.atoms.wm_delete],
        );
        let _ = x.conn.change_property8(
            PropMode::REPLACE,
            win,
            AtomEnum::WM_CLASS,
            AtomEnum::STRING,
            b"Bam\0Bam\0",
        );
        set_title_raw(x, win, title);
        let grips = x.create_grips(win)?;
        x.windows.insert(
            win,
            WinInfo {
                kind: Kind::Main,
                grips,
                normal: (px, py, pw, ph),
                last_size: (pw.max(1) as u16, ph.max(1) as u16),
            },
        );
        x.conn.flush().map_err(|e| e.to_string())?;
        Ok(win as isize)
    })
}

fn set_title_raw(x: &mut XState, win: Window, title: &str) {
    let _ = x.conn.change_property8(
        PropMode::REPLACE,
        win,
        x.atoms.net_wm_name,
        x.atoms.utf8_string,
        title.as_bytes(),
    );
    let _ = x.conn.change_property8(
        PropMode::REPLACE,
        win,
        AtomEnum::WM_NAME,
        AtomEnum::STRING,
        title.as_bytes(),
    );
}

pub fn show_main_window(hwnd: isize) {
    let win = hwnd as Window;
    with_x((), |x| {
        let _ = x.conn.map_window(win);
        let _ = x
            .conn
            .configure_window(win, &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE));
        let _ = x.conn.flush();
        x.layout_grips(win);
    });
}

pub fn show_main_window_maximized(hwnd: isize) {
    show_main_window(hwnd);
    let win = hwnd as Window;
    with_x((), |x| {
        let _ = x.send_root_message(
            win,
            x.atoms.net_wm_state,
            [
                1,
                x.atoms.max_vert,
                x.atoms.max_horz,
                1,
                0,
            ],
        );
        x.layout_grips(win);
    });
}

pub fn set_window_icon(hwnd: isize, ico_path: &Path) {
    // The bundled UI directory ships bam-icon-256.png next to bam.ico.
    let png_path = ico_path.with_file_name("bam-icon-256.png");
    let path = if png_path.is_file() {
        png_path
    } else {
        ico_path.to_path_buf()
    };
    let Ok(bytes) = std::fs::read(&path) else {
        return;
    };
    let decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    let mut reader = match decoder.read_info() {
        Ok(reader) => reader,
        Err(_) => return,
    };
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let Ok(info) = reader.next_frame(&mut buf) else {
        return;
    };
    let (w, h) = (info.width, info.height);
    if w == 0 || h == 0 {
        return;
    }
    let channels = match info.color_type {
        png::ColorType::Rgba => 4,
        png::ColorType::Rgb => 3,
        png::ColorType::GrayscaleAlpha => 2,
        png::ColorType::Grayscale => 1,
        png::ColorType::Indexed => return,
    };
    let data = &buf[..info.buffer_size()];
    let mut icon: Vec<u32> = Vec::with_capacity(2 + (w * h) as usize);
    icon.push(w);
    icon.push(h);
    for chunk in data.chunks_exact(channels) {
        let (r, g, b, a) = match channels {
            4 => (chunk[0], chunk[1], chunk[2], chunk[3]),
            3 => (chunk[0], chunk[1], chunk[2], 255),
            2 => (chunk[0], chunk[0], chunk[0], chunk[1]),
            _ => (chunk[0], chunk[0], chunk[0], 255),
        };
        icon.push(((a as u32) << 24) | ((r as u32) << 16) | ((g as u32) << 8) | b as u32);
    }
    let win = hwnd as Window;
    with_x((), |x| {
        let _ = x.conn.change_property32(
            PropMode::REPLACE,
            win,
            x.atoms.net_wm_icon,
            AtomEnum::CARDINAL,
            &icon,
        );
        let _ = x.conn.flush();
    });
}

pub fn window_rect(hwnd: isize) -> (i32, i32, i32, i32) {
    with_x((0, 0, 1, 1), |x| x.outer_rect(hwnd as Window))
}

pub fn is_maximized(hwnd: isize) -> bool {
    with_x(false, |x| x.is_maximized_raw(hwnd as Window))
}

pub fn window_state(hwnd: isize) -> (i32, i32, i32, i32, bool) {
    let win = hwnd as Window;
    with_x((0, 0, 1, 1, false), |x| {
        let maximized = x.is_maximized_raw(win);
        if maximized {
            let normal = x
                .windows
                .get(&win)
                .map(|info| info.normal)
                .unwrap_or_else(|| x.outer_rect(win));
            (normal.0, normal.1, normal.2, normal.3, true)
        } else {
            let rect = x.outer_rect(win);
            if let Some(info) = x.windows.get_mut(&win) {
                if FULLSCREEN_HWND.load(Ordering::SeqCst) != hwnd {
                    info.normal = rect;
                }
            }
            (rect.0, rect.1, rect.2, rect.3, false)
        }
    })
}

pub fn destroy_main_window(hwnd: isize) {
    let win = hwnd as Window;
    with_x((), |x| x.destroy_raw(win));
    if FULLSCREEN_HWND.load(Ordering::SeqCst) == hwnd {
        FULLSCREEN_HWND.store(0, Ordering::SeqCst);
    }
}

pub fn destroy_child(child: isize) {
    let win = child as Window;
    if win == 0 {
        return;
    }
    with_x((), |x| {
        let _ = x.conn.destroy_window(win);
        let _ = x.conn.flush();
    });
}

pub fn client_size(hwnd: isize) -> (i32, i32) {
    let win = hwnd as Window;
    with_x((1, 1), |x| {
        x.conn
            .get_geometry(win)
            .ok()
            .and_then(|c| c.reply().ok())
            .map(|g| (g.width as i32, g.height as i32))
            .unwrap_or((1, 1))
    })
}

pub fn set_title(hwnd: isize, title: &str) {
    let win = hwnd as Window;
    with_x((), |x| {
        set_title_raw(x, win, title);
        let _ = x.conn.flush();
    });
}

pub fn move_child(child: isize, rect: &Rect) {
    let win = child as Window;
    if win == 0 {
        return;
    }
    with_x((), |x| {
        let _ = x.conn.configure_window(
            win,
            &ConfigureWindowAux::new()
                .x(rect.x)
                .y(rect.y)
                .width(rect.w.max(1) as u32)
                .height(rect.h.max(1) as u32),
        );
        let _ = x.conn.flush();
    });
}

pub fn set_child_visible(child: isize, visible: bool) {
    let win = child as Window;
    if win == 0 {
        return;
    }
    with_x((), |x| {
        if visible {
            let _ = x.conn.map_window(win);
        } else {
            let _ = x.conn.unmap_window(win);
        }
        let _ = x.conn.flush();
    });
}

pub fn set_child_round_region(_child: isize, _w: i32, _h: i32, _radius: i32) {
    // Rounded XShape regions are not applied on X11 (content cards stay square).
}

pub fn raise_child(child: isize) {
    let win = child as Window;
    if win == 0 {
        return;
    }
    with_x((), |x| {
        let _ = x
            .conn
            .configure_window(win, &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE));
        let _ = x.conn.flush();
    });
}

pub fn drag_window(hwnd: isize) {
    let win = hwnd as Window;
    with_x((), |x| {
        let Ok(cookie) = x.conn.query_pointer(x.root) else {
            return;
        };
        let Ok(pointer) = cookie.reply() else {
            return;
        };
        let mask = u16::from(pointer.mask);
        let button = if mask & u16::from(KeyButMask::BUTTON1) != 0 {
            1u32
        } else if mask & u16::from(KeyButMask::BUTTON2) != 0 {
            2
        } else if mask & u16::from(KeyButMask::BUTTON3) != 0 {
            3
        } else {
            1
        };
        let _ = x.send_root_message(
            win,
            x.atoms.net_wm_moveresize,
            [
                pointer.root_x as u32,
                pointer.root_y as u32,
                8, // move
                button,
                1,
            ],
        );
    });
}

pub fn minimize(hwnd: isize) {
    let win = hwnd as Window;
    with_x((), |x| {
        let _ = x.send_root_message(win, x.atoms.wm_change_state, [3, 0, 0, 0, 0]);
    });
}

pub fn toggle_maximize(hwnd: isize) {
    let win = hwnd as Window;
    with_x((), |x| {
        let _ = x.send_root_message(
            win,
            x.atoms.net_wm_state,
            [2, x.atoms.max_vert, x.atoms.max_horz, 1, 0],
        );
    });
}

pub fn fullscreen_hwnd() -> isize {
    FULLSCREEN_HWND.load(Ordering::SeqCst)
}

pub fn is_fullscreen(hwnd: isize) -> bool {
    hwnd != 0 && FULLSCREEN_HWND.load(Ordering::SeqCst) == hwnd
}

pub fn toggle_fullscreen(hwnd: isize) -> bool {
    let win = hwnd as Window;
    if hwnd == 0 {
        return false;
    }
    if is_fullscreen(hwnd) {
        FULLSCREEN_HWND.store(0, Ordering::SeqCst);
        with_x((), |x| {
            let _ = x.send_root_message(win, x.atoms.net_wm_state, [0, x.atoms.fullscreen, 0, 1, 0]);
        });
        false
    } else {
        FULLSCREEN_HWND.store(hwnd, Ordering::SeqCst);
        with_x((), |x| {
            let _ = x.send_root_message(win, x.atoms.net_wm_state, [1, x.atoms.fullscreen, 0, 1, 0]);
        });
        true
    }
}

pub fn quit_main_loop() {
    QUIT.store(true, Ordering::SeqCst);
    cef::quit_message_loop();
}

pub fn run_event_loop() {
    QUIT.store(false, Ordering::SeqCst);
    loop {
        if QUIT.load(Ordering::SeqCst) {
            break;
        }
        let events: Vec<Event> = with_x(Vec::new(), |x| {
            let mut events = Vec::new();
            loop {
                match x.conn.poll_for_event() {
                    Ok(Some(event)) => events.push(event),
                    Ok(None) => break,
                    Err(_) => break,
                }
            }
            events
        });
        for event in events {
            handle_event(event);
        }
        cef::do_message_loop_work();
        std::thread::sleep(Duration::from_millis(4));
    }
}

fn handle_event(event: Event) {
    match event {
        Event::ConfigureNotify(ev) => {
            let win = ev.window;
            let size_changed = with_x(false, |x| {
                let mut changed = false;
                let fullscreen = FULLSCREEN_HWND.load(Ordering::SeqCst) == win as isize;
                let maximized = x.is_maximized_raw(win);
                if let Some(info) = x.windows.get_mut(&win) {
                    let size = (ev.width, ev.height);
                    if info.last_size != size {
                        info.last_size = size;
                        changed = true;
                    }
                    if info.kind == Kind::Main && !maximized && !fullscreen {
                        // Track the restored geometry (the WM may move it).
                        if let Ok(cookie) = x.conn.translate_coordinates(win, x.root, 0, 0) {
                            if let Ok(reply) = cookie.reply() {
                                info.normal = (
                                    reply.dst_x as i32,
                                    reply.dst_y as i32,
                                    ev.width as i32,
                                    ev.height as i32,
                                );
                            }
                        }
                    }
                }
                if matches!(x.windows.get(&win), Some(info) if info.kind == Kind::Main) {
                    x.layout_grips(win);
                }
                changed
            });
            if size_changed {
                host::on_window_resized(win as isize, ev.width as i32, ev.height as i32);
            }
        }
        Event::PropertyNotify(ev) => {
            let win = ev.window;
            if ev.atom == with_x(0, |x| x.atoms.net_wm_state) {
                with_x((), |x| {
                    let is_main = matches!(x.windows.get(&win), Some(info) if info.kind == Kind::Main);
                    if is_main {
                        x.layout_grips(win);
                    }
                });
            }
        }
        Event::ClientMessage(ev) => {
            let win = ev.window;
            let data = ev.data.as_data32();
            let (wm_protocols, wm_delete) = with_x((0, 0), |x| (x.atoms.wm_protocols, x.atoms.wm_delete));
            if ev.type_ == wm_protocols && data[0] == wm_delete {
                let is_main = with_x(false, |x| {
                    matches!(x.windows.get(&win), Some(info) if info.kind == Kind::Main)
                });
                if is_main {
                    host::on_close_requested(win as isize);
                } else {
                    host::close_menu_by_popup_hwnd(win as isize);
                    host::close_findbar_by_popup_hwnd(win as isize);
                    host::close_bookmarks_by_popup_hwnd(win as isize);
                    host::close_ext_popup_by_hwnd(win as isize);
                }
            }
        }
        Event::ButtonPress(ev) => {
            let grip = with_x(None, |x| x.grips.get(&ev.event).copied());
            if let Some((main, direction)) = grip {
                with_x((), |x| {
                    let _ = x.send_root_message(
                        main,
                        x.atoms.net_wm_moveresize,
                        [
                            ev.root_x as u32,
                            ev.root_y as u32,
                            direction,
                            ev.detail as u32,
                            1,
                        ],
                    );
                });
            }
        }
        Event::MapNotify(ev) => {
            with_x((), |x| {
                let is_main = matches!(x.windows.get(&ev.window), Some(info) if info.kind == Kind::Main);
                if is_main {
                    x.layout_grips(ev.window);
                }
            });
        }
        Event::UnmapNotify(ev) => {
            with_x((), |x| {
                let is_main = matches!(x.windows.get(&ev.window), Some(info) if info.kind == Kind::Main);
                if is_main {
                    if let Some(info) = x.windows.get(&ev.window) {
                        for grip in &info.grips {
                            let _ = x.conn.unmap_window(*grip);
                        }
                        let _ = x.conn.flush();
                    }
                }
            });
        }
        Event::DestroyNotify(ev) => {
            with_x((), |x| {
                x.destroy_window_state(ev.window);
            });
        }
        _ => {}
    }
}

// ── Popup windows ───────────────────────────────────────────────────────

fn create_popup(x: i32, y: i32, w: i32, h: i32) -> Result<isize, String> {
    try_x(|state| state.create_popup_raw(x, y, w, h).map(|win| win as isize))
}

pub fn create_popup_window(
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    _owner: isize,
    _scale: f32,
) -> Result<isize, String> {
    create_popup(x, y, w, h)
}

pub fn show_popup_window(hwnd: isize) {
    let win = hwnd as Window;
    with_x((), |x| {
        let _ = x.conn.map_window(win);
        let _ = x
            .conn
            .configure_window(win, &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE));
        let _ = x.conn.set_input_focus(InputFocus::POINTER_ROOT, win, x11rb::CURRENT_TIME);
        let _ = x.conn.flush();
    });
}

pub fn destroy_popup_window(hwnd: isize) {
    let win = hwnd as Window;
    with_x((), |x| x.destroy_raw(win));
}

pub fn resize_popup_window(hwnd: isize, x: i32, y: i32, w: i32, h: i32, _scale: f32) {
    let win = hwnd as Window;
    with_x((), |s| {
        let _ = s.conn.configure_window(
            win,
            &ConfigureWindowAux::new()
                .x(x)
                .y(y)
                .width(w.max(1) as u32)
                .height(h.max(1) as u32),
        );
        let _ = s.conn.flush();
    });
}

pub fn create_findbar_window(
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    _owner: isize,
    _scale: f32,
) -> Result<isize, String> {
    create_popup(x, y, w, h)
}

pub fn show_findbar_window(hwnd: isize) {
    let win = hwnd as Window;
    with_x((), |x| {
        let _ = x.conn.map_window(win);
        let _ = x
            .conn
            .configure_window(win, &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE));
        let _ = x.conn.flush();
    });
}

pub fn destroy_findbar_window(hwnd: isize) {
    let win = hwnd as Window;
    with_x((), |x| x.destroy_raw(win));
}

pub fn move_findbar_window(hwnd: isize, x: i32, y: i32, w: i32, h: i32, scale: f32) {
    resize_popup_window(hwnd, x, y, w, h, scale);
}

pub fn create_bookmarks_popup_window(
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    _owner: isize,
    _scale: f32,
) -> Result<isize, String> {
    create_popup(x, y, w, h)
}

pub fn show_bookmarks_popup_window(hwnd: isize) {
    show_popup_window(hwnd);
}

pub fn destroy_bookmarks_popup_window(hwnd: isize) {
    destroy_popup_window(hwnd);
}

pub fn resize_bookmarks_popup_window(hwnd: isize, x: i32, y: i32, w: i32, h: i32, scale: f32) {
    resize_popup_window(hwnd, x, y, w, h, scale);
}

pub fn create_ext_popup_window(
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    _owner: isize,
    _scale: f32,
) -> Result<isize, String> {
    create_popup(x, y, w, h)
}

pub fn show_ext_popup_window(hwnd: isize) {
    show_popup_window(hwnd);
}

pub fn destroy_ext_popup_window(hwnd: isize) {
    destroy_popup_window(hwnd);
}

pub fn resize_ext_popup_window(hwnd: isize, x: i32, y: i32, w: i32, h: i32, scale: f32) {
    resize_popup_window(hwnd, x, y, w, h, scale);
}

pub fn client_to_screen(owner: isize, x: i32, y: i32) -> (i32, i32) {
    let win = owner as Window;
    with_x((x, y), |s| {
        s.conn
            .translate_coordinates(win, s.root, x as i16, y as i16)
            .ok()
            .and_then(|c| c.reply().ok())
            .map(|r| (r.dst_x as i32, r.dst_y as i32))
            .unwrap_or((x, y))
    })
}

pub fn open_folder_dialog(_owner: isize, title: &str) -> Option<PathBuf> {
    if let Some(path) = dialog_override() {
        return Some(path);
    }
    run_dialog(&[
        "--file-selection",
        "--directory",
        "--title",
        title,
    ])
}

pub fn open_file_dialog(
    _owner: isize,
    title: &str,
    label: &str,
    pattern: &str,
) -> Option<PathBuf> {
    if let Some(path) = dialog_override() {
        return Some(path);
    }
    let filter = format!("{label} | {pattern}");
    run_dialog(&[
        "--file-selection",
        "--title",
        title,
        "--file-filter",
        &filter,
    ])
}

pub fn save_file_dialog(
    _owner: isize,
    title: &str,
    default_name: &str,
    label: &str,
    pattern: &str,
) -> Option<PathBuf> {
    if let Some(path) = dialog_override() {
        return Some(path);
    }
    let filter = format!("{label} | {pattern}");
    let default = default_dir().join(default_name);
    let default_text = default.to_string_lossy().to_string();
    run_dialog(&[
        "--file-selection",
        "--save",
        "--confirm-overwrite",
        "--title",
        title,
        "--filename",
        &default_text,
        "--file-filter",
        &filter,
    ])
}

fn dialog_override() -> Option<PathBuf> {
    if !super::super::dev_hooks_enabled() {
        return None;
    }
    std::env::var_os("BAM_DIALOG_PATH")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

fn default_dir() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

fn run_dialog(args: &[&str]) -> Option<PathBuf> {
    // Prefer zenity (GNOME), then kdialog (KDE).
    if let Ok(output) = Command::new("zenity").args(args).output() {
        if output.status.success() {
            let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
            if !text.is_empty() {
                let path = text.strip_prefix("file://").unwrap_or(&text).to_string();
                return Some(PathBuf::from(path));
            }
        }
        return None;
    }
    // kdialog fallback: map zenity-style args minimally.
    let mut title: Option<&str> = None;
    let mut directory = false;
    let mut save = false;
    let mut filter: Option<&str> = None;
    let mut filename: Option<&str> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i] {
            "--directory" => directory = true,
            "--save" => save = true,
            "--title" if i + 1 < args.len() => {
                title = Some(args[i + 1]);
                i += 1;
            }
            "--filename" if i + 1 < args.len() => {
                filename = Some(args[i + 1]);
                i += 1;
            }
            "--file-filter" if i + 1 < args.len() => {
                filter = Some(args[i + 1]);
                i += 1;
            }
            _ => {}
        }
        i += 1;
    }
    let mut cmd = Command::new("kdialog");
    if let Some(title) = title {
        cmd.arg("--title").arg(title);
    }
    if save {
        cmd.arg("--getsavefilename");
        cmd.arg(filename.unwrap_or_default());
    } else if directory {
        cmd.arg("--getexistingdirectory");
        cmd.arg(default_dir());
    } else {
        cmd.arg("--getopenfilename");
        cmd.arg(default_dir());
    }
    if let Some(f) = filter {
        cmd.arg(f);
    }
    let output = cmd.output().ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if text.is_empty() {
        None
    } else {
        Some(PathBuf::from(text.strip_prefix("file://").unwrap_or(&text)))
    }
}

pub fn work_area(owner: isize) -> (i32, i32, i32, i32) {
    let _ = owner;
    with_x((0, 0, 1920, 1080), |x| x.work_area_raw())
}

pub fn dpi_scale(hwnd: isize) -> f32 {
    let _ = hwnd;
    with_x(1.0, |x| x.dpi_scale_raw())
}

pub fn forward_resize_hit_tests(_main: isize) {
    // On X11 resizing is handled by override-redirect grip windows.
}
