//! Window layout geometry shared by the browser-process shell and its
//! platform window backends.
//!
//! Geometry is expressed in physical pixels relative to the client area.
//! The UI browser always covers the whole client area; the active tab's
//! content browser is placed on top of it in [`Layout::content`], next to the
//! sidebar (left or right) and below the toolbar.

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

/// Default width of the vertical tab sidebar, in logical pixels.
pub const SIDEBAR_WIDTH: i32 = 256;

/// Default height of the toolbar strip above the content area, in logical pixels.
pub const TOOLBAR_HEIGHT: i32 = 44;

/// Minimum width the content area should keep before the sidebar collapses.
pub const MIN_CONTENT_WIDTH: i32 = 320;

/// Rectangles for every CEF browser hosted by the main window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Layout {
    /// Whole client area; the UI browser (sidebar, toolbar, backdrop).
    pub ui: Rect,
    /// Area occupied by the sidebar column (full height).
    pub sidebar: Rect,
    /// Area reserved for the active tab's content browser (under the toolbar,
    /// beside the sidebar).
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
    /// * `sidebar_on_right` mirrors the sidebar (and the content area) for the
    ///   customisable sidebar position.
    /// * Negative sizes (minimised windows report 0) collapse everything to
    ///   empty rectangles, which callers use as a signal to skip resizing.
    pub fn compute(
        window_w: i32,
        window_h: i32,
        sidebar_w: i32,
        toolbar_h: i32,
        sidebar_on_right: bool,
    ) -> Self {
        let w = window_w.max(0);
        let h = window_h.max(0);
        let ui = Rect::new(0, 0, w, h);
        if w == 0 || h == 0 {
            return Self {
                ui,
                ..Self::default()
            };
        }

        let requested_sidebar = sidebar_w.clamp(0, w);
        let sidebar_width = if w - requested_sidebar < MIN_CONTENT_WIDTH {
            0
        } else {
            requested_sidebar
        };
        let toolbar_h = toolbar_h.clamp(0, h);

        let content_w = (w - sidebar_width).max(0);
        let content_h = (h - toolbar_h).max(0);
        let (sidebar_x, content_x) = if sidebar_on_right {
            (w - sidebar_width, 0)
        } else {
            (0, sidebar_width)
        };

        Self {
            ui,
            sidebar: Rect::new(sidebar_x, 0, sidebar_width, h),
            content: Rect::new(content_x, toolbar_h, content_w, content_h),
            sidebar_width,
        }
    }

    /// Convenience wrapper for customisable chrome sizes in logical pixels,
    /// scaled by the window DPI factor (1.0 = 96 DPI).
    pub fn for_window(
        window_w: i32,
        window_h: i32,
        scale: f32,
        sidebar_logical: i32,
        toolbar_logical: i32,
        sidebar_on_right: bool,
    ) -> Self {
        let scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        };
        let sidebar = (sidebar_logical.max(0) as f32 * scale).round() as i32;
        let toolbar = (toolbar_logical.max(0) as f32 * scale).round() as i32;
        Self::compute(window_w, window_h, sidebar, toolbar, sidebar_on_right)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn default_layout(w: i32, h: i32) -> Layout {
        Layout::compute(w, h, SIDEBAR_WIDTH, TOOLBAR_HEIGHT, false)
    }

    #[test]
    fn standard_window() {
        let l = default_layout(1280, 800);
        assert_eq!(l.ui, Rect::new(0, 0, 1280, 800));
        assert_eq!(l.sidebar_width, SIDEBAR_WIDTH);
        assert_eq!(l.sidebar, Rect::new(0, 0, SIDEBAR_WIDTH, 800));
        assert_eq!(
            l.content,
            Rect::new(SIDEBAR_WIDTH, TOOLBAR_HEIGHT, 1280 - SIDEBAR_WIDTH, 800 - TOOLBAR_HEIGHT)
        );
        assert!(l.content.x >= l.sidebar_width);
        assert_eq!(l.content.x + l.content.w, 1280);
        assert_eq!(l.content.y + l.content.h, 800);
    }

    #[test]
    fn right_sidebar_mirrors_sidebar_and_content() {
        let l = Layout::compute(1280, 800, 300, 52, true);
        assert_eq!(l.sidebar, Rect::new(1280 - 300, 0, 300, 800));
        assert_eq!(l.content, Rect::new(0, 52, 1280 - 300, 800 - 52));
        assert_eq!(l.ui, Rect::new(0, 0, 1280, 800));
        // Content and sidebar never overlap and fill the width together.
        assert_eq!(l.content.x + l.content.w, l.sidebar.x);
        assert_eq!(l.content.w + l.sidebar.w, 1280);
    }

    #[test]
    fn collapsing_works_on_both_sides() {
        let left = Layout::compute(575, 600, SIDEBAR_WIDTH, TOOLBAR_HEIGHT, false);
        assert_eq!(left.sidebar_width, 0);
        assert_eq!(left.content, Rect::new(0, TOOLBAR_HEIGHT, 575, 600 - TOOLBAR_HEIGHT));
        assert_eq!(left.sidebar, Rect::new(0, 0, 0, 600));

        let right = Layout::compute(575, 600, SIDEBAR_WIDTH, TOOLBAR_HEIGHT, true);
        assert_eq!(right.sidebar_width, 0);
        assert_eq!(right.content, Rect::new(0, TOOLBAR_HEIGHT, 575, 600 - TOOLBAR_HEIGHT));
        assert_eq!(right.sidebar, Rect::new(575, 0, 0, 600));
    }

    #[test]
    fn sidebar_collapses_when_content_would_be_too_narrow() {
        let fits = Layout::compute(576, 600, SIDEBAR_WIDTH, TOOLBAR_HEIGHT, false);
        assert_eq!(fits.sidebar_width, SIDEBAR_WIDTH);
        assert_eq!(fits.content.w, MIN_CONTENT_WIDTH);

        let too_narrow = Layout::compute(575, 600, SIDEBAR_WIDTH, TOOLBAR_HEIGHT, false);
        assert_eq!(too_narrow.sidebar_width, 0);
        assert_eq!(too_narrow.content, Rect::new(0, TOOLBAR_HEIGHT, 575, 600 - TOOLBAR_HEIGHT));
    }

    #[test]
    fn zero_sized_window_yields_empty_content() {
        let l = Layout::compute(0, 0, SIDEBAR_WIDTH, TOOLBAR_HEIGHT, false);
        assert_eq!(l.ui, Rect::default());
        assert_eq!(l.content, Rect::default());
        assert_eq!(l.sidebar, Rect::default());
        assert!(l.content.is_empty());
    }

    #[test]
    fn tiny_window_is_never_negative() {
        let l = Layout::compute(100, 20, SIDEBAR_WIDTH, TOOLBAR_HEIGHT, false);
        assert_eq!(l.sidebar_width, 0);
        assert_eq!(l.content, Rect::new(0, 20, 100, 0));
        assert!(l.content.is_empty());
    }

    #[test]
    fn negative_inputs_are_clamped() {
        let l = Layout::compute(-50, -10, SIDEBAR_WIDTH, TOOLBAR_HEIGHT, false);
        assert_eq!(l.ui, Rect::default());
        assert_eq!(l.content, Rect::default());
    }

    #[test]
    fn dpi_scaling_rounds_custom_dimensions() {
        let l = Layout::for_window(1920, 1080, 1.25, 240, 40, false);
        assert_eq!(l.sidebar_width, 300); // 240 * 1.25
        assert_eq!(l.content.y, 50); // 40 * 1.25
        assert_eq!(l.content.x, 300);
        assert_eq!(l.content.w, 1920 - 300);
        assert_eq!(l.content.h, 1080 - 50);
    }

    #[test]
    fn invalid_scale_falls_back_to_one() {
        let l = Layout::for_window(1280, 800, f32::NAN, SIDEBAR_WIDTH, TOOLBAR_HEIGHT, false);
        assert_eq!(l.sidebar_width, SIDEBAR_WIDTH);
        let l = Layout::for_window(1280, 800, -2.0, SIDEBAR_WIDTH, TOOLBAR_HEIGHT, false);
        assert_eq!(l.sidebar_width, SIDEBAR_WIDTH);
    }
}
