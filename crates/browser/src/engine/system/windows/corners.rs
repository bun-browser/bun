//! Wry places the live page above the CSS viewport. GDI regions only have
//! binary coverage, so blend the edge with small, click-through child layers.
use super::{Rect, Viewport, WebView, WebViewExtWindows};
use crate::engine::RoundedFrame;
use std::cell::RefCell;
use windows::{
    core::{w, Error, Result},
    Win32::{
        Foundation::{HWND, POINT, SIZE},
        Graphics::Gdi::{
            CreateCompatibleDC, CreateDIBSection, CreateRoundRectRgn, DeleteDC, DeleteObject,
            SelectObject, SetWindowRgn, AC_SRC_ALPHA, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
            DIB_RGB_COLORS,
        },
        UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, SetWindowPos, UpdateLayeredWindow, HWND_TOP,
            SWP_NOACTIVATE, SWP_NOSIZE, SWP_SHOWWINDOW, ULW_ALPHA, WS_CHILD, WS_DISABLED,
            WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_NOPARENTNOTIFY, WS_EX_TRANSPARENT,
        },
    },
};

#[derive(Default)]
pub(in crate::engine::system) struct Corners(RefCell<[Option<Corner>; 4]>);

impl Corners {
    pub(in crate::engine::system) fn clear(&self) {
        self.0.replace(Default::default());
    }

    pub(in crate::engine::system) fn place(&self, web: &WebView, viewport: Viewport) {
        let mut hwnd = HWND::default();
        // SAFETY: Wry owns the container on this UI thread for the life of the page.
        unsafe {
            if web.controller().ParentWindow(&mut hwnd).is_err() || hwnd.is_invalid() {
                return;
            }
            let region = if let Some(frame) = viewport.clip.filter(|f| f.radius > 0) {
                let mut r = frame.radius;
                if self.blend(hwnd, viewport.bounds, frame).is_ok() {
                    // Leave the entire first row of partially covered pixels
                    // inside the hit-test region. The layers paint the arc.
                    r = (r - (2. * r as f32).sqrt().ceil() as i32).max(1);
                } else {
                    self.clear();
                }
                let x = frame.bounds.x - viewport.bounds.x;
                let y = frame.bounds.y - viewport.bounds.y;
                let right = x + frame.bounds.w + 1;
                let bottom = y + frame.bounds.h + 1;
                let region = CreateRoundRectRgn(x, y, right, bottom, 2 * r, 2 * r);
                (!region.is_invalid()).then_some(region)
            } else {
                self.clear();
                None
            };
            // Windows takes ownership on success. Discard stale clips on failure.
            if SetWindowRgn(hwnd, region, true) == 0 {
                if let Some(region) = region {
                    let _ = DeleteObject(region.into());
                    SetWindowRgn(hwnd, None, true);
                }
            }
        }
    }

    fn blend(&self, parent: HWND, page: Rect, frame: RoundedFrame) -> Result<()> {
        let r = frame.radius;
        let outer = frame.bounds;
        // The split divider and the edge below the find bar stay straight.
        let sides = [page.x == outer.x, page.x + page.w == outer.x + outer.w];
        let ends = [page.y == outer.y, page.y + page.h == outer.y + outer.h];
        for (index, slot) in self.0.borrow_mut().iter_mut().enumerate() {
            let (col, row) = (index % 2, index / 2);
            if !sides[col] || !ends[row] {
                *slot = None;
                continue;
            }
            let color = frame.colors[row];
            let corner = match slot {
                Some(c) if c.radius == r && c.color == color => c,
                _ => slot.insert(Corner::new(parent, r, color, col == 1, row == 1)?),
            };
            // SAFETY: this child belongs to the page and never receives focus.
            unsafe {
                SetWindowPos(
                    corner.hwnd,
                    Some(HWND_TOP),
                    [0, page.w - r][col],
                    [0, page.h - r][row],
                    0,
                    0,
                    SWP_NOACTIVATE | SWP_NOSIZE | SWP_SHOWWINDOW,
                )?;
            }
        }
        Ok(())
    }
}

struct Corner {
    hwnd: HWND,
    radius: i32,
    color: [u8; 3],
}

impl Drop for Corner {
    fn drop(&mut self) {
        // SAFETY: corners are dropped on the UI thread before their Wry parent.
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

impl Corner {
    fn new(parent: HWND, radius: i32, color: [u8; 3], right: bool, bottom: bool) -> Result<Self> {
        // SAFETY: the top-down BGRA bitmap is owned here, selected into a
        // temporary DC only while Windows copies the premultiplied pixels.
        unsafe {
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_NOPARENTNOTIFY,
                w!("STATIC"),
                None,
                WS_CHILD | WS_DISABLED,
                0,
                0,
                radius,
                radius,
                Some(parent),
                None,
                None,
                None,
            )?;
            let corner = Self {
                hwnd,
                radius,
                color,
            };
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: radius,
                    biHeight: -radius,
                    biPlanes: 1,
                    biBitCount: 32,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let bitmap = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
            let count = radius as usize * radius as usize;
            let pixels = std::slice::from_raw_parts_mut(bits.cast::<[u8; 4]>(), count);
            corner.paint(pixels, right, bottom);
            let dc = CreateCompatibleDC(None);
            if dc.is_invalid() {
                let error = Error::from_win32();
                let _ = DeleteObject(bitmap.into());
                return Err(error);
            }
            let previous = SelectObject(dc, bitmap.into());
            let blend = BLENDFUNCTION {
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
                ..Default::default()
            };
            let size = SIZE {
                cx: radius,
                cy: radius,
            };
            let result = if previous.is_invalid() {
                Err(Error::from_win32())
            } else {
                let result = UpdateLayeredWindow(
                    hwnd,
                    None,
                    None,
                    Some(&size),
                    Some(dc),
                    Some(&POINT::default()),
                    Default::default(),
                    Some(&blend),
                    ULW_ALPHA,
                );
                SelectObject(dc, previous);
                result
            };
            let _ = DeleteDC(dc);
            let _ = DeleteObject(bitmap.into());
            result?;
            Ok(corner)
        }
    }

    fn paint(&self, pixels: &mut [[u8; 4]], right: bool, bottom: bool) {
        let r = self.radius;
        for y in 0..r {
            for x in 0..r {
                let a = corner_alpha(r, x, y);
                let [red, green, blue] = self
                    .color
                    .map(|v| ((v as u16 * a as u16 + 127) / 255) as u8);
                let x = if right { r - 1 - x } else { x };
                let y = if bottom { r - 1 - y } else { y };
                pixels[(y * r + x) as usize] = [blue, green, red, a];
            }
        }
    }
}

// Measure coverage on an 8x8 grid, only for pixels crossed by the circle.
// The bitmap is reused across resizes until the DPI or theme changes.
fn corner_alpha(radius: i32, x: i32, y: i32) -> u8 {
    let (x, y) = (radius - x, radius - y);
    let rr = radius * radius;
    if x * x + y * y <= rr {
        return 0;
    }
    if (x - 1).pow(2) + (y - 1).pow(2) >= rr {
        return 255;
    }
    let mut outside = 0;
    for i in (1..16).step_by(2) {
        for j in (1..16).step_by(2) {
            if (16 * x - i).pow(2) + (16 * y - j).pow(2) >= 256 * rr {
                outside += 1;
            }
        }
    }
    ((outside * 255 + 32) / 64) as u8
}

#[cfg(test)]
mod tests {
    #[test]
    fn antialias_each_arc_in_physical_pixels() {
        for r in [16, 20, 24, 32] {
            let alpha = |x, y| super::corner_alpha(r, x, y);
            assert_eq!(alpha(0, 0), 255);
            assert_eq!(alpha(r - 1, r - 1), 0);
            let mut shades = std::collections::BTreeSet::new();
            for y in 0..r {
                for x in 0..r {
                    let a = alpha(x, y);
                    assert_eq!(a, alpha(y, x));
                    if x > 0 {
                        assert!(a <= alpha(x - 1, y));
                    }
                    if a > 0 && a < 255 {
                        shades.insert(a);
                    }
                }
            }
            assert!(shades.len() >= 8, "hard edge at radius {r}");
        }
    }
}
