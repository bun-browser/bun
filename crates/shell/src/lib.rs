//! Window layout geometry shared by the browser-process shell and its
//! platform window backends.
//!
//! Geometry is expressed in physical pixels relative to the client area.
//! The UI browser always covers the whole client area; the active tab's
//! content browser is placed on top of it in [`Layout::content`].

/// Axis-aligned rectangle in client coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }

    pub const fn is_empty(&self) -> bool {
        self.w <= 0 || self.h <= 0
    }
}

/// Width of the vertical tab sidebar, in logical pixels (scaled by DPI).
pub const SIDEBAR_WIDTH: i32 = 256;

/// Height of the toolbar strip above the content area, in logical pixels.
pub const TOOLBAR_HEIGHT: i32 = 44;

/// Minimum width the content area should keep before the sidebar collapses.
pub const MIN_CONTENT_WIDTH: i32 = 320;

/// Rectangles for every CEF browser hosted by the main window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Layout {
    /// Whole client area; the UI browser (sidebar, toolbar, backdrop).
    pub ui: Rect,
    /// Area reserved for the active tab's content browser.
    pub content: Rect,
    /// Width actually given to the sidebar after collapsing on narrow windows.
    pub sidebar_width: i32,
}

impl Layout {
    /// Computes the layout for a client area of `window_w` x `window_h`.
    ///
    /// * The sidebar collapses completely once the window is too narrow to
    ///   leave [`MIN_CONTENT_WIDTH`] for the page, so content is never squeezed
    ///   to zero by the chrome.
    /// * Negative sizes (minimised windows report 0) collapse everything to
    ///   empty rectangles, which callers use as a signal to skip resizing.
    pub fn compute(window_w: i32, window_h: i32, sidebar_w: i32, toolbar_h: i32) -> Self {
        let w = window_w.max(0);
        let h = window_h.max(0);
        let ui = Rect::new(0, 0, w, h);
        if w == 0 || h == 0 {
            return Self {
                ui,
                content: Rect::default(),
                sidebar_width: 0,
            };
        }

        let requested_sidebar = sidebar_w.clamp(0, w);
        let sidebar_width = if w - requested_sidebar < MIN_CONTENT_WIDTH {
            0
        } else {
            requested_sidebar
        };
        let toolbar_h = toolbar_h.clamp(0, h);

        let content = Rect::new(
            sidebar_width,
            toolbar_h,
            (w - sidebar_width).max(0),
            (h - toolbar_h).max(0),
        );
        Self {
            ui,
            content,
            sidebar_width,
        }
    }

    /// Convenience wrapper using the default sidebar/toolbar sizes, scaled by
    /// a DPI factor (1.0 = 96 DPI).
    pub fn for_window(window_w: i32, window_h: i32, scale: f32) -> Self {
        let scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        };
        let sidebar = (SIDEBAR_WIDTH as f32 * scale).round() as i32;
        let toolbar = (TOOLBAR_HEIGHT as f32 * scale).round() as i32;
        Self::compute(window_w, window_h, sidebar, toolbar)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standard_window() {
        let l = Layout::compute(1280, 800, SIDEBAR_WIDTH, TOOLBAR_HEIGHT);
        assert_eq!(l.ui, Rect::new(0, 0, 1280, 800));
        assert_eq!(l.sidebar_width, SIDEBAR_WIDTH);
        assert_eq!(
            l.content,
            Rect::new(SIDEBAR_WIDTH, TOOLBAR_HEIGHT, 1280 - SIDEBAR_WIDTH, 800 - TOOLBAR_HEIGHT)
        );
        // Content lies inside the client area and does not overlap the sidebar.
        assert!(l.content.x >= l.sidebar_width);
        assert_eq!(l.content.x + l.content.w, 1280);
        assert_eq!(l.content.y + l.content.h, 800);
    }

    #[test]
    fn sidebar_collapses_when_content_would_be_too_narrow() {
        // 256 + 320 = 576 is the minimum width to keep the sidebar.
        let fits = Layout::compute(576, 600, SIDEBAR_WIDTH, TOOLBAR_HEIGHT);
        assert_eq!(fits.sidebar_width, SIDEBAR_WIDTH);
        assert_eq!(fits.content.w, MIN_CONTENT_WIDTH);

        let too_narrow = Layout::compute(575, 600, SIDEBAR_WIDTH, TOOLBAR_HEIGHT);
        assert_eq!(too_narrow.sidebar_width, 0);
        assert_eq!(too_narrow.content, Rect::new(0, TOOLBAR_HEIGHT, 575, 600 - TOOLBAR_HEIGHT));
    }

    #[test]
    fn zero_sized_window_yields_empty_content() {
        let l = Layout::compute(0, 0, SIDEBAR_WIDTH, TOOLBAR_HEIGHT);
        assert_eq!(l.ui, Rect::default());
        assert_eq!(l.content, Rect::default());
        assert!(l.content.is_empty());
    }

    #[test]
    fn tiny_window_is_never_negative() {
        let l = Layout::compute(100, 20, SIDEBAR_WIDTH, TOOLBAR_HEIGHT);
        assert_eq!(l.sidebar_width, 0);
        assert_eq!(l.content, Rect::new(0, 20, 100, 0));
        assert!(l.content.is_empty());
    }

    #[test]
    fn negative_inputs_are_clamped() {
        let l = Layout::compute(-50, -10, SIDEBAR_WIDTH, TOOLBAR_HEIGHT);
        assert_eq!(l.ui, Rect::default());
        assert_eq!(l.content, Rect::default());
    }

    #[test]
    fn dpi_scaling_rounds_dimensions() {
        let l = Layout::for_window(1920, 1080, 1.25);
        assert_eq!(l.sidebar_width, 320); // 256 * 1.25
        assert_eq!(l.content.y, 55); // 44 * 1.25
        assert_eq!(l.content.x, 320);
        assert_eq!(l.content.w, 1920 - 320);
        assert_eq!(l.content.h, 1080 - 55);
    }

    #[test]
    fn invalid_scale_falls_back_to_one() {
        let l = Layout::for_window(1280, 800, f32::NAN);
        assert_eq!(l.sidebar_width, SIDEBAR_WIDTH);
        let l = Layout::for_window(1280, 800, -2.0);
        assert_eq!(l.sidebar_width, SIDEBAR_WIDTH);
    }
}
