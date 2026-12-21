//! Window layout geometry shared by the browser-process shell and its
//! platform window backends.
//!
//! Geometry is expressed in physical pixels relative to the client area.
//! The UI browser always covers the whole client area; the active tab's
//! content browser is placed on top of it in [`Layout::content`], below the
//! chrome: either a classic horizontal tab strip + toolbar across the top
//! (`Top`), or a toolbar plus a vertical sidebar on the left/right edge.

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

/// Where the tab strip lives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SidebarPlacement {
    /// Classic browsers: a horizontal tab strip across the top, above the
    /// toolbar. This is the default layout.
    #[default]
    Top,
    /// Vertical sidebar attached to the left edge.
    Left,
    /// Vertical sidebar attached to the right edge.
    Right,
}

/// Default width of the vertical tab sidebar, in logical pixels.
pub const SIDEBAR_WIDTH: i32 = 256;

/// Default height of the toolbar strip above the content area, in logical pixels.
pub const TOOLBAR_HEIGHT: i32 = 44;

/// Default height of the classic horizontal tab strip on top, in logical pixels.
pub const TAB_STRIP_HEIGHT: i32 = 36;

/// Minimum width the content area should keep before the sidebar collapses.
pub const MIN_CONTENT_WIDTH: i32 = 320;

/// Gap in logical pixels between the unified chrome panel (sidebar + toolbar)
/// and the page content in sidebar layouts.
pub const CONTENT_GAP: i32 = 8;

/// Corner radius in logical pixels of the page content card in sidebar layouts.
pub const CONTENT_RADIUS: i32 = 16;

/// Rectangles for every CEF browser hosted by the main window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Layout {
    /// Whole client area; the UI browser (sidebar/tab strip, toolbar, backdrop).
    pub ui: Rect,
    /// Area occupied by the tab strip: the horizontal top bar in `Top` mode,
    /// or the full-height sidebar column in `Left`/`Right` mode.
    pub sidebar: Rect,
    /// Area reserved for the active tab's content browser (below the chrome,
    /// beside the sidebar when it is on a side).
    pub content: Rect,
    /// Width actually given to the vertical sidebar after collapsing on narrow
    /// windows (always 0 in `Top` mode).
    pub sidebar_width: i32,
}

impl Layout {
    /// Computes the layout for a client area of `window_w` x `window_h`.
    ///
    /// * `placement` selects the classic top tab strip or a vertical sidebar
    ///   on the left/right edge.
    /// * In side modes the sidebar collapses completely once the window is too
    ///   narrow to leave [`MIN_CONTENT_WIDTH`] for the page, so content is
    ///   never squeezed to zero by the chrome.
    /// * In `Top` mode `tab_h` is the height of the tab strip and the toolbar
    ///   sits directly below it; `sidebar_w` is ignored.
    /// * Negative sizes (minimised windows report 0) collapse everything to
    ///   empty rectangles, which callers use as a signal to skip resizing.
    pub fn compute(
        window_w: i32,
        window_h: i32,
        sidebar_w: i32,
        toolbar_h: i32,
        tab_h: i32,
        placement: SidebarPlacement,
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

        match placement {
            SidebarPlacement::Top => {
                // Classic layout: tab strip on top, toolbar below it, content
                // fills the rest of the window.
                let tab_h = tab_h.clamp(0, h);
                let toolbar_h = toolbar_h.clamp(0, h - tab_h);
                let top = (tab_h + toolbar_h).min(h);
                Self {
                    ui,
                    sidebar: Rect::new(0, 0, w, tab_h),
                    content: Rect::new(0, top, w, (h - top).max(0)),
                    sidebar_width: 0,
                }
            }
            SidebarPlacement::Left | SidebarPlacement::Right => {
                let requested_sidebar = sidebar_w.clamp(0, w);
                // Collapse the sidebar once the content would be too narrow.
                let sidebar_width = if w - requested_sidebar < MIN_CONTENT_WIDTH {
                    0
                } else {
                    requested_sidebar
                };
                let toolbar_h = toolbar_h.clamp(0, h);
                let content_w = (w - sidebar_width).max(0);
                let content_h = (h - toolbar_h).max(0);
                let on_right = placement == SidebarPlacement::Right;
                let (sidebar_x, content_x) = if on_right {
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
        }
    }

    /// Insets the content rectangle by `gap` physical pixels on all sides, so
    /// the unified chrome panel shows through around a rounded page card in
    /// sidebar layouts. The gap is clamped so content never becomes negative.
    pub fn inset_content(mut self, gap: i32) -> Self {
        let gap = gap.max(0);
        let dx = gap.min(self.content.w / 2);
        let dy = gap.min(self.content.h / 2);
        self.content = Rect::new(
            self.content.x + dx,
            self.content.y + dy,
            self.content.w - 2 * dx,
            self.content.h - 2 * dy,
        );
        self
    }

    /// Convenience wrapper for customisable chrome sizes in logical pixels,
    /// scaled by the window DPI factor (1.0 = 96 DPI).
    pub fn for_window(
        window_w: i32,
        window_h: i32,
        scale: f32,
        sidebar_logical: i32,
        toolbar_logical: i32,
        tab_logical: i32,
        placement: SidebarPlacement,
    ) -> Self {
        let scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        };
        let scale_px = |value: i32| (value.max(0) as f32 * scale).round() as i32;
        Self::compute(
            window_w,
            window_h,
            scale_px(sidebar_logical),
            scale_px(toolbar_logical),
            scale_px(tab_logical),
            placement,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn left_layout(w: i32, h: i32) -> Layout {
        Layout::compute(
            w,
            h,
            SIDEBAR_WIDTH,
            TOOLBAR_HEIGHT,
            TAB_STRIP_HEIGHT,
            SidebarPlacement::Left,
        )
    }

    #[test]
    fn standard_left_sidebar() {
        let l = left_layout(1280, 800);
        assert_eq!(l.ui, Rect::new(0, 0, 1280, 800));
        assert_eq!(l.sidebar_width, SIDEBAR_WIDTH);
        assert_eq!(l.sidebar, Rect::new(0, 0, SIDEBAR_WIDTH, 800));
        assert_eq!(
            l.content,
            Rect::new(
                SIDEBAR_WIDTH,
                TOOLBAR_HEIGHT,
                1280 - SIDEBAR_WIDTH,
                800 - TOOLBAR_HEIGHT
            )
        );
        assert_eq!(l.content.x + l.content.w, 1280);
        assert_eq!(l.content.y + l.content.h, 800);
    }

    #[test]
    fn classic_top_layout_puts_tab_strip_above_toolbar() {
        let l = Layout::compute(
            1280,
            800,
            SIDEBAR_WIDTH,
            TOOLBAR_HEIGHT,
            TAB_STRIP_HEIGHT,
            SidebarPlacement::Top,
        );
        assert_eq!(l.ui, Rect::new(0, 0, 1280, 800));
        // The tab strip spans the full width at the very top.
        assert_eq!(l.sidebar, Rect::new(0, 0, 1280, TAB_STRIP_HEIGHT));
        // No vertical sidebar in top mode.
        assert_eq!(l.sidebar_width, 0);
        // Content starts below tab strip + toolbar and spans the full width.
        let top = TAB_STRIP_HEIGHT + TOOLBAR_HEIGHT;
        assert_eq!(l.content, Rect::new(0, top, 1280, 800 - top));
        assert_eq!(l.content.y + l.content.h, 800);
    }

    #[test]
    fn top_layout_scales_all_strips_with_dpi() {
        let l = Layout::for_window(1920, 1080, 1.25, 240, 40, 36, SidebarPlacement::Top);
        assert_eq!(l.sidebar, Rect::new(0, 0, 1920, 45)); // 36 * 1.25
        assert_eq!(l.content.y, 95); // 45 + 50
        assert_eq!(l.content.x, 0);
        assert_eq!(l.content.w, 1920);
        assert_eq!(l.content.h, 1080 - 95);
        assert_eq!(l.sidebar_width, 0);
    }

    #[test]
    fn top_layout_clamps_on_short_windows() {
        let l = Layout::compute(800, 60, 0, 44, 36, SidebarPlacement::Top);
        assert_eq!(l.sidebar, Rect::new(0, 0, 800, 36));
        assert_eq!(l.content, Rect::new(0, 60, 800, 0));
        assert!(l.content.is_empty());
    }

    #[test]
    fn right_sidebar_mirrors_sidebar_and_content() {
        let l = Layout::compute(1280, 800, 300, 52, 0, SidebarPlacement::Right);
        assert_eq!(l.sidebar, Rect::new(1280 - 300, 0, 300, 800));
        assert_eq!(l.content, Rect::new(0, 52, 1280 - 300, 800 - 52));
        assert_eq!(l.ui, Rect::new(0, 0, 1280, 800));
        // Content and sidebar never overlap and fill the width together.
        assert_eq!(l.content.x + l.content.w, l.sidebar.x);
        assert_eq!(l.content.w + l.sidebar.w, 1280);
    }

    #[test]
    fn collapsing_works_on_both_sides() {
        let left = Layout::compute(
            575,
            600,
            SIDEBAR_WIDTH,
            TOOLBAR_HEIGHT,
            0,
            SidebarPlacement::Left,
        );
        assert_eq!(left.sidebar_width, 0);
        assert_eq!(
            left.content,
            Rect::new(0, TOOLBAR_HEIGHT, 575, 600 - TOOLBAR_HEIGHT)
        );
        assert_eq!(left.sidebar, Rect::new(0, 0, 0, 600));

        let right = Layout::compute(
            575,
            600,
            SIDEBAR_WIDTH,
            TOOLBAR_HEIGHT,
            0,
            SidebarPlacement::Right,
        );
        assert_eq!(right.sidebar_width, 0);
        assert_eq!(
            right.content,
            Rect::new(0, TOOLBAR_HEIGHT, 575, 600 - TOOLBAR_HEIGHT)
        );
        assert_eq!(right.sidebar, Rect::new(575, 0, 0, 600));
    }

    #[test]
    fn sidebar_collapses_when_content_would_be_too_narrow() {
        let fits = Layout::compute(
            576,
            600,
            SIDEBAR_WIDTH,
            TOOLBAR_HEIGHT,
            0,
            SidebarPlacement::Left,
        );
        assert_eq!(fits.sidebar_width, SIDEBAR_WIDTH);
        assert_eq!(fits.content.w, MIN_CONTENT_WIDTH);

        let too_narrow = Layout::compute(
            575,
            600,
            SIDEBAR_WIDTH,
            TOOLBAR_HEIGHT,
            0,
            SidebarPlacement::Left,
        );
        assert_eq!(too_narrow.sidebar_width, 0);
        assert_eq!(
            too_narrow.content,
            Rect::new(0, TOOLBAR_HEIGHT, 575, 600 - TOOLBAR_HEIGHT)
        );
    }

    #[test]
    fn inset_content_leaves_a_uniform_gap_around_the_page_card() {
        let l = left_layout(1280, 800).inset_content(8);
        assert_eq!(
            l.content,
            Rect::new(
                SIDEBAR_WIDTH + 8,
                TOOLBAR_HEIGHT + 8,
                1280 - SIDEBAR_WIDTH - 16,
                800 - TOOLBAR_HEIGHT - 16
            )
        );
        // The sidebar itself is still full height and unchanged.
        assert_eq!(l.sidebar, Rect::new(0, 0, SIDEBAR_WIDTH, 800));
        // Huge gaps collapse content to zero instead of going negative.
        let tiny = left_layout(400, 200).inset_content(1000);
        assert_eq!(tiny.content.w, 0);
        assert_eq!(tiny.content.h, 0);
        // Zero/negative gap is a no-op.
        assert_eq!(
            left_layout(1000, 600).inset_content(0).content,
            left_layout(1000, 600).content
        );
        assert_eq!(
            left_layout(1000, 600).inset_content(-5).content,
            left_layout(1000, 600).content
        );
        // Right sidebar: the gap sits on both sides of the page card too.
        let r = Layout::compute(1280, 800, 256, 44, 0, SidebarPlacement::Right).inset_content(8);
        assert_eq!(r.content, Rect::new(8, 52, 1280 - 256 - 16, 800 - 44 - 16));
    }

    #[test]
    fn zero_sized_window_yields_empty_content() {
        let l = Layout::compute(
            0,
            0,
            SIDEBAR_WIDTH,
            TOOLBAR_HEIGHT,
            TAB_STRIP_HEIGHT,
            SidebarPlacement::Top,
        );
        assert_eq!(l.ui, Rect::default());
        assert_eq!(l.content, Rect::default());
        assert_eq!(l.sidebar, Rect::default());
        assert!(l.content.is_empty());
    }

    #[test]
    fn tiny_window_is_never_negative() {
        let l = Layout::compute(
            100,
            20,
            SIDEBAR_WIDTH,
            TOOLBAR_HEIGHT,
            0,
            SidebarPlacement::Left,
        );
        assert_eq!(l.sidebar_width, 0);
        assert_eq!(l.content, Rect::new(0, 20, 100, 0));
        assert!(l.content.is_empty());
    }

    #[test]
    fn negative_inputs_are_clamped() {
        let l = Layout::compute(
            -50,
            -10,
            SIDEBAR_WIDTH,
            TOOLBAR_HEIGHT,
            TAB_STRIP_HEIGHT,
            SidebarPlacement::Left,
        );
        assert_eq!(l.ui, Rect::default());
        assert_eq!(l.content, Rect::default());
    }

    #[test]
    fn dpi_scaling_rounds_custom_dimensions() {
        let l = Layout::for_window(1920, 1080, 1.25, 240, 40, 30, SidebarPlacement::Left);
        assert_eq!(l.sidebar_width, 300); // 240 * 1.25
        assert_eq!(l.content.y, 50); // 40 * 1.25
        assert_eq!(l.content.x, 300);
        assert_eq!(l.content.w, 1920 - 300);
        assert_eq!(l.content.h, 1080 - 50);
    }

    #[test]
    fn invalid_scale_falls_back_to_one() {
        let l = Layout::for_window(
            1280,
            800,
            f32::NAN,
            SIDEBAR_WIDTH,
            TOOLBAR_HEIGHT,
            TAB_STRIP_HEIGHT,
            SidebarPlacement::Left,
        );
        assert_eq!(l.sidebar_width, SIDEBAR_WIDTH);
        let l = Layout::for_window(
            1280,
            800,
            -2.0,
            SIDEBAR_WIDTH,
            TOOLBAR_HEIGHT,
            TAB_STRIP_HEIGHT,
            SidebarPlacement::Left,
        );
        assert_eq!(l.sidebar_width, SIDEBAR_WIDTH);
    }
}
