//! Original Bun theme tokens and component declarations. The macros emit a
//! single static stylesheet at compile time. Dynamic properties come from
//! `theme` and the window's geometry.
macro_rules! block {
    ($name:literal, { $($property:literal: $value:literal,)* }) => {
        concat!($name, "{", $($property, ":", $value, ";",)* "}")
    };
    ($name:literal, [ $($child:literal => $rules:tt)* ]) => {
        concat!($name, "{", $(block!($child, $rules),)* "}")
    };
}

macro_rules! sheet {
    ($($name:literal => $rules:tt)*) => { concat!($(block!($name, $rules),)*) };
}

pub(super) const STYLE: &str = sheet! {
    // Theme
    ".bun" => {
        "color": "var(--text)",
        "color-scheme": "dark",
        "font-family": "'Rubik', 'Segoe UI Variable Text', 'Segoe UI', 'Microsoft YaHei UI', 'Yu Gothic UI', 'Malgun Gothic', 'Nirmala UI', 'Leelawadee UI', Tahoma, system-ui, -apple-system, sans-serif",
        "font-synthesis": "none",
        "text-rendering": "optimizeLegibility",
        "-webkit-font-smoothing": "antialiased",
        "--bg": "#12131a",
        "--sidebar": "#171923",
        "--surface": "#1d2030",
        "--surface-hover": "#252a3d",
        "--surface-active": "#2b3148",
        "--border": "rgba(255, 255, 255, 0.075)",
        "--border-strong": "rgba(255, 255, 255, 0.13)",
        "--text": "#e8eaf2",
        "--text-soft": "#b9bfd2",
        "--muted": "#858ca3",
        "--accent": "#9db8ff",
        "--accent-soft": "color-mix(in srgb, var(--accent) 15%, transparent)",
        "--accent-hover": "color-mix(in srgb, var(--accent) 80%, #ffffff)",
        "--accent-text": "#9db8ff",
        "--accent-ink": "#10121a",
        "--danger": "#ff8a8a",
        "--success": "#7fe0a5",
        "--support-heart": "#ff8c9c",
        "--support-heart-strong": "#ff6f84",
        "--window-border": "rgba(255, 255, 255, 0.09)",
        "--shadow-strong": "0 30px 90px rgba(0, 0, 0, 0.58), 0 0 0 1px rgba(0, 0, 0, 0.42)",
        "--panel-grad": "radial-gradient(1200px 640px at 50% -10%, color-mix(in srgb, var(--accent) 10%, transparent) 0%, transparent 74%), linear-gradient(180deg, #131622 0%, #11131c 55%, #10121a 100%)",
        "--sidebar-grad": "linear-gradient(180deg, #1a1d2b 0%, #181b28 42%, var(--sidebar) 70%, #141621 100%)",
        "--backdrop-grad": "radial-gradient(460px 320px at 0% 0%, color-mix(in srgb, var(--accent) 12.6%, transparent) 0%, color-mix(in srgb, var(--accent) 5.6%, transparent) 38%, transparent 72%), radial-gradient(460px 320px at 100% 0%, color-mix(in srgb, var(--accent) 11.2%, transparent) 0%, color-mix(in srgb, var(--accent) 4.9%, transparent) 38%, transparent 72%), radial-gradient(460px 320px at 0% 100%, color-mix(in srgb, var(--accent) 9.8%, transparent) 0%, color-mix(in srgb, var(--accent) 4.2%, transparent) 38%, transparent 72%), radial-gradient(460px 320px at 100% 100%, color-mix(in srgb, var(--accent) 11.2%, transparent) 0%, color-mix(in srgb, var(--accent) 4.9%, transparent) 38%, transparent 72%), radial-gradient(1100px 600px at 50% 20%, color-mix(in srgb, var(--accent) 11%, transparent) 0%, color-mix(in srgb, var(--accent) 5%, transparent) 44%, transparent 78%), linear-gradient(180deg, #121521 0%, #10121a 60%, #0e1017 100%)",
        "--chrome-blur": "none",
        "--ribs": "none",
        "--grain": "none",
        "--chrome-panel": "var(--grain), var(--ribs), linear-gradient(180deg, color-mix(in srgb, var(--accent) 8%, #181b27) 0%, color-mix(in srgb, var(--accent) 6%, #151825) 48%, color-mix(in srgb, var(--accent) 3%, #11131c) 100%)",
        "--content-gap": "8px",
        "--content-radius": "16px",
        "--content-ring": "inset 0 0 0 1px var(--border)",
    }
    ".bun[data-surface='matte']" => {
        "--sidebar": "color-mix(in srgb, var(--accent) 8%, #171923)",
        "--panel-grad": "#10121a",
        "--sidebar-grad": "var(--sidebar)",
        "--backdrop-grad": "radial-gradient(460px 320px at 0% 0%, color-mix(in srgb, var(--accent) 9.8%, transparent) 0%, color-mix(in srgb, var(--accent) 4.2%, transparent) 38%, transparent 72%), radial-gradient(460px 320px at 100% 0%, color-mix(in srgb, var(--accent) 8.4%, transparent) 0%, color-mix(in srgb, var(--accent) 3.5%, transparent) 38%, transparent 72%), radial-gradient(460px 320px at 0% 100%, color-mix(in srgb, var(--accent) 8.4%, transparent) 0%, color-mix(in srgb, var(--accent) 3.5%, transparent) 38%, transparent 72%), radial-gradient(460px 320px at 100% 100%, color-mix(in srgb, var(--accent) 9.8%, transparent) 0%, color-mix(in srgb, var(--accent) 4.2%, transparent) 38%, transparent 72%), radial-gradient(760px 400px at 50% 26%, color-mix(in srgb, var(--accent) 9%, transparent) 0%, color-mix(in srgb, var(--accent) 4%, transparent) 44%, transparent 78%), #10121a",
        "--shadow-strong": "0 18px 54px rgba(0, 0, 0, 0.48), 0 0 0 1px rgba(0, 0, 0, 0.40)",
        "--chrome-panel": "var(--grain), var(--ribs), linear-gradient(180deg, color-mix(in srgb, var(--accent) 8%, #181b27) 0%, color-mix(in srgb, var(--accent) 5%, #151824) 50%, color-mix(in srgb, var(--accent) 3%, #12141d) 100%)",
    }
    ".bun[data-surface='glass']" => {
        "--bg": "#0d0f17",
        "--sidebar": "color-mix(in srgb, var(--accent) 8%, rgba(22, 26, 39, 0.62))",
        "--surface": "rgba(255, 255, 255, 0.065)",
        "--surface-hover": "rgba(255, 255, 255, 0.11)",
        "--surface-active": "rgba(255, 255, 255, 0.15)",
        "--border": "rgba(255, 255, 255, 0.13)",
        "--border-strong": "rgba(255, 255, 255, 0.22)",
        "--window-border": "rgba(255, 255, 255, 0.18)",
        "--panel-grad": "radial-gradient(1200px 680px at 50% -8%, color-mix(in srgb, var(--accent) 20%, transparent) 0%, transparent 76%), radial-gradient(900px 560px at 84% 100%, color-mix(in srgb, #b99cff 12%, transparent) 0%, transparent 74%), linear-gradient(180deg, rgba(25, 30, 47, 0.70) 0%, rgba(19, 23, 37, 0.68) 52%, rgba(14, 17, 28, 0.66) 100%)",
        "--sidebar-grad": "linear-gradient(180deg, rgba(35, 41, 62, 0.60) 0%, rgba(25, 30, 46, 0.58) 48%, rgba(18, 22, 35, 0.56) 100%)",
        "--backdrop-grad": "radial-gradient(460px 320px at 0% 0%, color-mix(in srgb, var(--accent) 19.6%, transparent) 0%, color-mix(in srgb, var(--accent) 8.4%, transparent) 38%, transparent 72%), radial-gradient(460px 320px at 100% 0%, color-mix(in srgb, #b99cff 16.8%, transparent) 0%, color-mix(in srgb, #b99cff 7%, transparent) 38%, transparent 72%), radial-gradient(460px 320px at 0% 100%, color-mix(in srgb, #b99cff 15.4%, transparent) 0%, color-mix(in srgb, #b99cff 6.3%, transparent) 38%, transparent 72%), radial-gradient(460px 320px at 100% 100%, color-mix(in srgb, var(--accent) 18.2%, transparent) 0%, color-mix(in srgb, var(--accent) 7.7%, transparent) 38%, transparent 72%), radial-gradient(1100px 620px at 50% 22%, color-mix(in srgb, var(--accent) 22%, transparent) 0%, color-mix(in srgb, var(--accent) 10%, transparent) 44%, transparent 78%), linear-gradient(180deg, rgba(17, 20, 33, 0.88) 0%, rgba(13, 16, 25, 0.84) 56%, rgba(10, 12, 20, 0.82) 100%)",
        "--shadow-strong": "0 30px 90px rgba(0, 0, 0, 0.52), inset 0 1px 0 rgba(255, 255, 255, 0.12)",
        "--chrome-blur": "blur(18px) saturate(1.25)",
        "--chrome-panel": "var(--grain), var(--ribs), radial-gradient(900px 440px at 50% 0%, color-mix(in srgb, var(--accent) 22%, transparent) 0%, transparent 76%), linear-gradient(180deg, color-mix(in srgb, var(--accent) 9%, rgba(27, 33, 51, 0.72)) 0%, color-mix(in srgb, var(--accent) 6%, rgba(20, 25, 40, 0.69)) 50%, color-mix(in srgb, var(--accent) 4%, rgba(14, 17, 28, 0.66)) 100%)",
    }
    ".bun[data-surface='pastel'][data-pastel='dark']" => {
        "color-scheme": "dark",
        "--bg": "#231d2e",
        "--sidebar": "#2b2439",
        "--surface": "#352d45",
        "--surface-hover": "#403653",
        "--surface-active": "#4a3f60",
        "--border": "rgba(255, 255, 255, 0.085)",
        "--border-strong": "rgba(255, 255, 255, 0.16)",
        "--text": "#f6f0fb",
        "--text-soft": "#d3c7e4",
        "--muted": "#a99ec0",
        "--panel-grad": "radial-gradient(1200px 640px at 50% -8%, color-mix(in srgb, var(--accent) 14%, transparent) 0%, transparent 74%), radial-gradient(900px 520px at 86% 100%, color-mix(in srgb, #ffb7d5 13%, transparent) 0%, transparent 72%), linear-gradient(180deg, #272033 0%, #231d2e 55%, #201a29 100%)",
        "--sidebar-grad": "linear-gradient(180deg, color-mix(in srgb, var(--accent) 8%, #30283f) 0%, color-mix(in srgb, #ffb7d5 5%, #2a2337) 48%, #241e2f 100%)",
        "--backdrop-grad": "radial-gradient(460px 320px at 0% 0%, color-mix(in srgb, var(--accent) 16.8%, transparent) 0%, color-mix(in srgb, var(--accent) 7%, transparent) 38%, transparent 72%), radial-gradient(460px 320px at 100% 0%, color-mix(in srgb, #ffb7d5 14%, transparent) 0%, color-mix(in srgb, #ffb7d5 5.6%, transparent) 38%, transparent 72%), radial-gradient(460px 320px at 0% 100%, color-mix(in srgb, #ffb7d5 12.6%, transparent) 0%, color-mix(in srgb, #ffb7d5 4.9%, transparent) 38%, transparent 72%), radial-gradient(460px 320px at 100% 100%, color-mix(in srgb, var(--accent) 15.4%, transparent) 0%, color-mix(in srgb, var(--accent) 6.3%, transparent) 38%, transparent 72%), radial-gradient(1000px 560px at 50% 24%, color-mix(in srgb, var(--accent) 17%, transparent) 0%, color-mix(in srgb, var(--accent) 8%, transparent) 44%, transparent 78%), linear-gradient(180deg, #2a2337 0%, #231d2e 58%, #1f1a28 100%)",
        "--shadow-strong": "0 30px 90px rgba(20, 12, 30, 0.42), 0 0 0 1px rgba(255, 255, 255, 0.04)",
        "--sidebar": "color-mix(in srgb, var(--accent) 11%, #2b2439)",
        "--chrome-panel": "var(--grain), var(--ribs), linear-gradient(180deg, color-mix(in srgb, var(--accent) 10%, #322a40) 0%, color-mix(in srgb, #ffb7d5 4%, #2a2337) 50%, color-mix(in srgb, var(--accent) 5%, #221c2c) 100%)",
    }
    ".bun[data-surface='pastel'][data-pastel='light']" => {
        "color-scheme": "light",
        "--bg": "#fbf5f1",
        "--sidebar": "#f6ece8",
        "--surface": "#fffdfb",
        "--surface-hover": "#fbf1ed",
        "--surface-active": "#f4e4e6",
        "--border": "rgba(90, 62, 86, 0.12)",
        "--border-strong": "rgba(90, 62, 86, 0.24)",
        "--text": "#3b2f42",
        "--text-soft": "#66566d",
        "--muted": "#6f6078",
        "--danger": "#b32636",
        "--success": "#1c7246",
        "--support-heart": "#e25f79",
        "--support-heart-strong": "#cf4a66",
        "--window-border": "rgba(90, 62, 86, 0.16)",
        "--panel-grad": "radial-gradient(1200px 640px at 50% -8%, color-mix(in srgb, var(--accent) 18%, transparent) 0%, transparent 76%), radial-gradient(900px 520px at 86% 100%, color-mix(in srgb, #ffd3c2 22%, transparent) 0%, transparent 74%), linear-gradient(180deg, #fffaf7 0%, #fbf2ee 52%, #f7ecea 100%)",
        "--sidebar-grad": "linear-gradient(180deg, color-mix(in srgb, var(--accent) 10%, #fbf1ed) 0%, color-mix(in srgb, #ffd3c2 10%, #f6eae7) 48%, #f3e5e6 100%)",
        "--backdrop-grad": "radial-gradient(460px 320px at 0% 0%, color-mix(in srgb, var(--accent) 22.4%, transparent) 0%, color-mix(in srgb, var(--accent) 9.8%, transparent) 38%, transparent 72%), radial-gradient(460px 320px at 100% 0%, color-mix(in srgb, #ffd3c2 28%, transparent) 0%, color-mix(in srgb, #ffd3c2 11.2%, transparent) 38%, transparent 72%), radial-gradient(460px 320px at 0% 100%, color-mix(in srgb, #ffd3c2 25.2%, transparent) 0%, color-mix(in srgb, #ffd3c2 9.8%, transparent) 38%, transparent 72%), radial-gradient(460px 320px at 100% 100%, color-mix(in srgb, var(--accent) 21%, transparent) 0%, color-mix(in srgb, var(--accent) 9.1%, transparent) 38%, transparent 72%), radial-gradient(1000px 560px at 50% 22%, color-mix(in srgb, var(--accent) 26%, transparent) 0%, color-mix(in srgb, var(--accent) 12%, transparent) 44%, transparent 78%), linear-gradient(180deg, #fdf7f4 0%, #f8efeb 55%, #f3e7e6 100%)",
        "--shadow-strong": "0 30px 90px rgba(90, 60, 86, 0.20), 0 0 0 1px rgba(90, 60, 86, 0.07)",
        "--sidebar": "color-mix(in srgb, var(--accent) 10%, #f6ebe7)",
        "--chrome-panel": "var(--grain), var(--ribs), linear-gradient(180deg, color-mix(in srgb, var(--accent) 14%, #fbf3ef) 0%, color-mix(in srgb, #ffd3c2 8%, #f7ece9) 50%, color-mix(in srgb, var(--accent) 7%, #f2e4e4) 100%)",
    }
    ".bun[data-surface='ribbed']" => {
        "--sidebar": "color-mix(in srgb, var(--accent) 9%, #1c1e2a)",
        "--panel-grad": "#14151d",
        "--sidebar-grad": "linear-gradient(180deg, #1d202c 0%, #1a1c27 52%, #161821 100%)",
        "--backdrop-grad": "radial-gradient(460px 320px at 0% 0%, color-mix(in srgb, var(--accent) 11.2%, transparent) 0%, color-mix(in srgb, var(--accent) 4.9%, transparent) 38%, transparent 72%), radial-gradient(460px 320px at 100% 0%, color-mix(in srgb, var(--accent) 9.8%, transparent) 0%, color-mix(in srgb, var(--accent) 4.2%, transparent) 38%, transparent 72%), radial-gradient(460px 320px at 0% 100%, color-mix(in srgb, var(--accent) 9.8%, transparent) 0%, color-mix(in srgb, var(--accent) 4.2%, transparent) 38%, transparent 72%), radial-gradient(460px 320px at 100% 100%, color-mix(in srgb, var(--accent) 11.2%, transparent) 0%, color-mix(in srgb, var(--accent) 4.9%, transparent) 38%, transparent 72%), radial-gradient(760px 400px at 50% 26%, color-mix(in srgb, var(--accent) 9%, transparent) 0%, color-mix(in srgb, var(--accent) 4%, transparent) 44%, transparent 78%), #101119",
        "--chrome-panel": "var(--grain), var(--ribs), linear-gradient(180deg, color-mix(in srgb, var(--accent) 8%, #1d1f2b) 0%, color-mix(in srgb, var(--accent) 5%, #181a25) 50%, color-mix(in srgb, var(--accent) 3%, #12141c) 100%)",
        "--ribs": "repeating-linear-gradient( 0deg, color-mix(in srgb, var(--text) 3.5%, transparent) 0px, transparent 1px, transparent 4px )",
        "--grain": "url(\"data:image/svg+xml;utf8,<svg xmlns='http://www.w3.org/2000/svg' width='140' height='140'><filter id='n'><feTurbulence type='fractalNoise' baseFrequency='0.85' numOctaves='2' stitchTiles='stitch'/><feColorMatrix values='0 0 0 0 1 0 0 0 0 1 0 0 0 0 1 0 0 0 0.048 0'/></filter><rect width='140' height='140' filter='url(%23n)'/></svg>\")",
    }
    ".bun[data-surface='glass'] .shell.side-left, .bun[data-surface='glass'] .shell.side-right, .bun[data-surface='glass'] .settings-window, .bun[data-surface='glass'] .menu" => {
        "backdrop-filter": "var(--chrome-blur)",
        "-webkit-backdrop-filter": "var(--chrome-blur)",
    }
    ".bun[data-surface='ribbed'] .shell.top .sidebar, .bun[data-surface='ribbed'] .shell.top .toolbar, .bun[data-surface='ribbed'] .settings-window, .bun[data-surface='ribbed'] .set-card, .bun[data-surface='ribbed'] .menu" => {
        "background-image": "var(--grain), var(--ribs)",
    }
    "*" => {
        "box-sizing": "border-box",
    }
    "[dir='rtl'] .library-search, [dir='rtl'] .transfer-input, [dir='rtl'] .shield-textarea, [dir='rtl'] .omni-input, [dir='rtl'] .find-input, [dir='rtl'] .set-search-input" => {
        "text-align": "right",
    }
    "[dir='rtl'] .bm-context-item, [dir='rtl'] .menu-item" => {
        "text-align": "right",
    }
    "html, body, #main, .bun" => {
        "height": "100%",
        "margin": "0",
        "overflow": "hidden",
        "background": "var(--bg)",
    }
    "body" => {
        "color": "var(--text)",
        "font-family": "inherit",
        "user-select": "none",
        "-webkit-user-select": "none",
        "cursor": "default",
    }
    "button, input, select, textarea" => {
        "font": "inherit",
        "font-family": "inherit",
    }
    "button" => {
        "color": "inherit",
        "background": "none",
        "border": "0",
        "padding": "0",
        "cursor": "default",
    }
    "button:focus-visible, [role='tab']:focus-visible, .sidebar-resizer:focus-visible" => {
        "outline":"2px solid var(--accent-text)",
        "outline-offset":"-2px",
    }
    ".popup-layer" => {
        "position":"fixed",
        "inset":"0",
        "z-index":"50",
    }
    ".popup-wrap" => {
        "position":"absolute",
        "border-radius":"18px",
        "box-shadow":"var(--shadow-strong)",
        "max-height":"calc(100vh - var(--toolbar-h) - var(--tab-h) - 12px)",
        "overflow":"auto",
    }
    ".find-wrap" => {
        "position":"absolute",
        "inset-inline-end":"6px",
        "top":"2px",
        "width":"min(356px, 98%)",
        "height":"46px",
        "z-index":"25",
    }
    // The captured frame can outlive a resize or a change of tab layout.
    // Let its intrinsic aspect ratio determine how it fits inside the pane.
    ".page-preview" => {
        "position":"absolute",
        "inset":"0",
        "max-width":"100%",
        "max-height":"100%",
        "pointer-events":"none",
    }
    ".alert" => {
        "position":"fixed",
        "top":"4px",
        "left":"50%",
        "transform":"translateX(-50%)",
        "max-width":"min(60%, 640px)",
        "border-radius":"14px",
        "padding":"6px 12px",
        "text-overflow":"ellipsis",
        "overflow":"hidden",
        "white-space":"nowrap",
        "background":"var(--surface-active)",
        "color":"var(--danger)",
        "font-size":"13px",
        "box-shadow":"var(--shadow-strong)",
        "z-index":"1000",
    }
    ".shell.resizing, .shell.resizing *" => {
        "cursor":"col-resize",
        "user-select":"none",
    }
    ".tab > .tab-title, .tab > .tab-glyph" => {
        "pointer-events":"none",
    }
    // Browser
    ".shell" => {
        "position": "relative",
        "display": "grid",
        "grid-template-columns": "var(--sidebar-w) 1fr",
        "grid-template-rows": "minmax(0, 1fr)",
        "height": "100%",
        "background": "var(--bg)",
    }
    ".shell.side-right" => {
        "grid-template-columns": "1fr var(--sidebar-w)",
    }
    ".shell.side-right .sidebar" => {
        "order": "2",
        "border-right": "none",
        "border-left": "1px solid var(--border)",
    }
    ".shell.side-right .main" => {
        "order": "1",
    }
    ".shell.side-left, .shell.side-right" => {
        "background": "var(--chrome-panel)",
    }
    ".shell.side-left .sidebar, .shell.side-right .sidebar" => {
        "background": "transparent",
        "border-right": "none",
        "border-left": "none",
    }
    ".shell.side-left .toolbar, .shell.side-right .toolbar" => {
        "background": "transparent",
        "border-bottom": "none",
    }
    ".shell.side-left .bm-bar, .shell.side-right .bm-bar" => {
        "background": "transparent",
        "border-bottom": "none",
    }
    ".shell.side-left .viewport, .shell.side-right .viewport" => {
        "margin": "var(--content-gap)",
        "border-radius": "var(--content-radius)",
        "background": "var(--bg)",
        "box-shadow": "var(--content-ring)",
    }
    ".shell.side-left .sidebar-resizer:not(:hover):not(.active):not(:focus-visible)::after, .shell.side-right .sidebar-resizer:not(:hover):not(.active):not(:focus-visible)::after" => {
        "background": "transparent",
        "box-shadow": "none",
    }
    ".shell.fullscreen" => {
        "display": "block",
        "background": "var(--bg)",
    }
    ".shell.fullscreen .viewport" => {
        "margin": "0",
        "border-radius": "0",
        "box-shadow": "none",
    }
    ".shell.fullscreen .sidebar, .shell.fullscreen .toolbar, .shell.fullscreen .window-controls, .shell.fullscreen .sidebar-resizer" => {
        "display": "none",
    }
    ".shell.fullscreen .main" => {
        "height": "100%",
    }
    ".shell.top" => {
        "display": "flex",
        "flex-direction": "column",
    }
    ".shell.top .sidebar" => {
        "flex-direction": "row",
        "align-items": "center",
        "gap": "6px",
        "flex": "none",
        "width": "100%",
        "height": "var(--tab-h)",
        "padding": "0 142px 0 4px",
        "border-right": "none",
        "border-bottom": "1px solid var(--border)",
        "background": "var(--sidebar-grad)",
        "overflow": "hidden",
    }
    ".shell.top .main" => {
        "flex": "1",
        "min-height": "0",
    }
    ".shell.top .window-controls" => {
        "height": "var(--tab-h)",
    }
    ".shell.top .brand-row" => {
        "flex": "none",
        "height": "auto",
        "padding": "0 2px 0 8px",
    }
    ".shell.top .brand-name" => {
        "display": "none",
    }
    ".shell.top .brand-icon" => {
        "width": "23px",
        "height": "23px",
    }
    ".shell.top .new-tab" => {
        "flex": "none",
        "justify-content": "center",
        "width": "calc(var(--tab-h) - 10px)",
        "height": "calc(var(--tab-h) - 10px)",
        "margin": "0",
        "padding": "0",
        "border-radius": "11px",
    }
    ".shell.top .new-tab span, .shell.top .new-tab kbd, .shell.top .section-label, .shell.top .sidebar-spacer" => {
        "display": "none",
    }
    ".shell.top .tab-strip" => {
        "flex": "1",
        // Showing the scroll buttons must not resize the strip and undo a scroll.
        "height": "100%",
        "min-width": "0",
        "min-height": "0",
        "flex-direction": "row",
        "align-items": "center",
    }
    ".tab-strip > .nav-btn" => {
        "display": "none",
        "flex": "none",
        "width": "26px",
        "height": "calc(var(--tab-h) - 6px)",
    }
    ".shell.top .tab-strip[data-overflow] > .nav-btn" => {
        "display": "grid",
    }
    ".shell.top .tabs" => {
        "flex-direction": "row",
        "align-items": "center",
        "gap": "3px",
        "flex": "1",
        "min-width": "0",
        "min-height": "0",
        "padding": "0 2px",
        "scroll-padding-inline": "2px",
        "overflow-x": "auto",
        "overflow-y": "hidden",
        "scrollbar-width": "none",
    }
    ".shell.top .tabs::-webkit-scrollbar" => {
        "display": "none",
    }
    ".shell.top .tab" => {
        "flex": "0 1 190px",
        "min-width": "92px",
        "height": "calc(var(--tab-h) - 10px)",
        "padding": "0 6px 0 9px",
        "gap": "7px",
        "border-radius": "11px",
        "font-size": "12.5px",
    }
    ".shell.top .tab.active::before" => {
        "top": "5px",
        "bottom": "5px",
    }
    ".shell.top .tab-glyph" => {
        "width": "16px",
        "height": "16px",
        "border-radius": "8px",
        "font-size": "10px",
    }
    ".shell.top .tab-close" => {
        "width": "20px",
        "height": "20px",
    }
    ".shell.top .sidebar-resizer" => {
        "display": "none",
    }
    ".shell.top .sidebar-footer" => {
        "flex-direction": "row",
        "align-items": "center",
        "flex": "none",
        "gap": "4px",
        "padding": "0",
    }
    ".shell.top .shield-card" => {
        "width": "auto",
        "height": "28px",
        "padding": "0 6px",
        "gap": "6px",
        "border-radius": "11px",
        "background": "transparent",
        "border-color": "transparent",
    }
    ".shell.top .shield-card:hover:not(:disabled)" => {
        "background": "var(--surface-hover)",
        "border-color": "var(--border)",
    }
    ".shell.top .shield-text" => {
        "display": "none",
    }
    ".shell.top .shield-icon" => {
        "width": "22px",
        "height": "22px",
        "border-radius": "10px",
    }
    ".sidebar-resizer" => {
        "position": "absolute",
        "top": "0",
        "bottom": "0",
        "width": "8px",
        "z-index": "18",
        "margin": "0",
        "padding": "0",
        "border": "0",
        "background": "transparent",
        "cursor": "col-resize",
        "touch-action": "none",
        "outline": "none",
    }
    ".shell:not(.side-right) .sidebar-resizer" => {
        "left": "calc(var(--sidebar-w) - 8px)",
    }
    ".shell.side-right .sidebar-resizer" => {
        "right": "calc(var(--sidebar-w) - 8px)",
    }
    ".sidebar-resizer::after" => {
        "content": "''",
        "position": "absolute",
        "top": "0",
        "bottom": "0",
        "width": "1px",
        "background": "var(--border)",
        "transition": "background 120ms ease, box-shadow 120ms ease",
    }
    ".shell:not(.side-right) .sidebar-resizer::after" => {
        "right": "0",
    }
    ".shell.side-right .sidebar-resizer::after" => {
        "left": "0",
    }
    ".sidebar-resizer:hover::after, .sidebar-resizer:focus-visible::after, .sidebar-resizer.active::after" => {
        "background": "var(--accent)",
        "box-shadow": "0 0 8px color-mix(in srgb, var(--accent) 55%, transparent)",
    }
    ".sidebar-resizer:focus-visible" => {
        "background": "color-mix(in srgb, var(--accent) 8%, transparent)",
    }
    ".shell.resizing" => {
        "cursor": "col-resize",
    }
    ".sidebar" => {
        "display": "flex",
        "flex-direction": "column",
        "min-width": "0",
        "min-height": "0",
        "background": "var(--sidebar-grad)",
        "border-right": "1px solid var(--border)",
    }
    ".brand-row" => {
        "display": "flex",
        "align-items": "center",
        "justify-content": "space-between",
        "flex": "none",
        "height": "var(--toolbar-h)",
        "padding": "0 14px",
    }
    ".shell.side-right .brand-row" => {
        "padding-right": "142px",
    }
    ".shell.side-right.narrow .brand-row" => {
        "padding": "0 142px 0 10px",
    }
    ".shell.side-right.narrow .brand-name" => {
        "display": "none",
    }
    ".shell.narrow .new-tab kbd" => {
        "display": "none",
    }
    ".brand" => {
        "display": "flex",
        "align-items": "center",
        "gap": "9px",
        "min-width": "0",
    }
    ".brand-icon" => {
        "width": "26px",
        "height": "26px",
        "object-fit": "contain",
        "filter": "drop-shadow(0 2px 6px rgba(0, 0, 0, 0.45))",
        "pointer-events": "none",
    }
    ".brand-name" => {
        "font-size": "15px",
        "font-weight": "700",
        "letter-spacing": "0.01em",
        "color": "var(--text)",
    }
    ".new-tab" => {
        "display": "flex",
        "align-items": "center",
        "gap": "9px",
        "flex": "none",
        "margin": "4px 10px 2px",
        "padding": "8px 10px",
        "border-radius": "13px",
        "border": "1px dashed var(--border-strong)",
        "color": "var(--text-soft)",
        "font-size": "12.5px",
        "transition": "background 120ms ease, border-color 120ms ease, color 120ms ease",
    }
    ".new-tab:hover" => {
        "background": "var(--surface)",
        "border-color": "color-mix(in srgb, var(--accent) 35%, transparent)",
        "color": "var(--text)",
    }
    ".new-tab-bottom" => {
        "margin": "2px 10px 0",
    }
    ".new-tab kbd" => {
        "margin-left": "auto",
        "font-family": "inherit",
        "font-size": "10.5px",
        "color": "var(--muted)",
        "letter-spacing": "0.02em",
    }
    ".section-label" => {
        "padding": "14px 18px 6px",
        "font-size": "10.5px",
        "font-weight": "600",
        "letter-spacing": "0.12em",
        "text-transform": "uppercase",
        "color": "var(--muted)",
    }
    ".tab-strip" => {
        "display": "flex",
        "flex-direction": "column",
        "min-height": "60px",
    }
    // Keep the entire scrollbar clear of the 8px sidebar resize handle.
    ".shell.side-left .tab-strip" => {
        "padding-inline-end": "8px",
    }
    ".shell.side-left .tabs" => {
        "padding-inline-end": "0",
    }
    ".tabs" => {
        "display": "flex",
        "flex-direction": "column",
        "gap": "2px",
        "padding": "0 8px",
        "min-height": "60px",
        "overflow-y": "auto",
        "scrollbar-width": "thin",
        "scrollbar-color": "color-mix(in srgb, var(--text) 28%, transparent) transparent",
    }
    ".tab" => {
        "position": "relative",
        "display": "flex",
        "align-items": "center",
        "gap": "10px",
        "flex": "none",
        "height": "var(--tab-h)",
        "padding": "0 8px 0 9px",
        "border-radius": "13px",
        "color": "var(--text-soft)",
        "font-size": "13px",
        "outline": "none",
        "transition": "background 120ms ease, color 120ms ease",
    }
    ".tab:hover" => {
        "background": "color-mix(in srgb, var(--text) 4%, transparent)",
        "color": "var(--text)",
    }
    ".tab.active" => {
        "background": "var(--surface-active)",
        "color": "var(--text)",
        "box-shadow": "inset 0 0 0 1px color-mix(in srgb, var(--accent) 16%, transparent)",
    }
    ".tab.active::before" => {
        "content": "''",
        "position": "absolute",
        "left": "0",
        "top": "max(4px, calc((var(--tab-h) - 18px) / 2))",
        "bottom": "max(4px, calc((var(--tab-h) - 18px) / 2))",
        "width": "2.5px",
        "border-radius": "4px",
        "background": "var(--accent)",
    }
    ".tab-glyph" => {
        "display": "grid",
        "place-items": "center",
        "flex": "none",
        "width": "18px",
        "height": "18px",
        "border-radius": "9px",
        "background": "color-mix(in srgb, var(--text) 6%, transparent)",
        "color": "var(--muted)",
        "font-size": "10.5px",
        "font-weight": "600",
    }
    ".tab.active .tab-glyph" => {
        "background": "var(--accent-soft)",
        "color": "var(--accent-text)",
    }
    ".tab-glyph.spinning" => {
        "animation": "glyph-pulse 1.2s ease-in-out infinite",
    }
    "@keyframes glyph-pulse" => [
        "0%, 100%" => {
            "opacity": "1",
        }
        "50%" => {
            "opacity": "0.45",
        }
    ]
    ".tab-title" => {
        "flex": "1",
        "min-width": "0",
        "overflow": "hidden",
        "white-space": "nowrap",
        "text-overflow": "ellipsis",
    }
    ".tab.suspended .tab-glyph" => {
        "opacity": "0.5",
    }
    ".tab.suspended:not(.active) .tab-title" => {
        "color": "var(--muted)",
    }
    ".tab-close" => {
        "display": "grid",
        "place-items": "center",
        "flex": "none",
        "width": "22px",
        "height": "22px",
        "border-radius": "9px",
        "color": "var(--muted)",
        "opacity": "0",
        "transition": "opacity 120ms ease, background 120ms ease, color 120ms ease",
    }
    ".tab:hover .tab-close, .tab.active .tab-close, .shell.always-close .tab-close" => {
        "opacity": "1",
    }
    ".tab-close:hover" => {
        "background": "color-mix(in srgb, var(--text) 8%, transparent)",
        "color": "var(--text)",
    }
    ".sidebar-spacer" => {
        "flex": "1",
        "min-height": "16px",
    }
    ".sidebar-footer" => {
        "display": "flex",
        "flex-direction": "column",
        "gap": "8px",
        "padding": "8px 10px 10px",
    }
    ".shield-card" => {
        "display": "flex",
        "align-items": "center",
        "gap": "10px",
        "width": "100%",
        "padding": "9px 10px",
        "border-radius": "15px",
        "background": "color-mix(in srgb, var(--text) 3%, transparent)",
        "border": "1px solid var(--border)",
        "text-align": "left",
        "transition": "background 120ms ease, border-color 120ms ease",
    }
    ".shield-card:hover:not(:disabled)" => {
        "background": "color-mix(in srgb, var(--text) 5.5%, transparent)",
        "border-color": "var(--border-strong)",
    }
    ".shield-card:disabled" => {
        "opacity": "0.85",
    }
    ".shield-card.off .shield-icon" => {
        "background": "color-mix(in srgb, var(--text) 6%, transparent)",
        "color": "var(--muted)",
    }
    ".shield-icon" => {
        "display": "grid",
        "place-items": "center",
        "flex": "none",
        "width": "28px",
        "height": "28px",
        "border-radius": "12px",
        "background": "var(--accent-soft)",
        "color": "var(--accent-text)",
    }
    ".shield-text" => {
        "display": "flex",
        "flex-direction": "column",
        "gap": "1px",
        "min-width": "0",
    }
    ".shield-title" => {
        "font-size": "12px",
        "font-weight": "600",
        "color": "var(--text)",
    }
    ".shield-sub" => {
        "font-size": "11px",
        "color": "var(--muted)",
        "white-space": "nowrap",
    }
    ".switch" => {
        "position": "relative",
        "flex": "none",
        "width": "26px",
        "height": "15px",
        "margin-left": "auto",
        "border-radius": "999px",
        "background": "var(--accent)",
        "opacity": "0.9",
        "transition": "background 120ms ease",
    }
    ".switch-knob" => {
        "position": "absolute",
        "top": "2px",
        "left": "13px",
        "width": "11px",
        "height": "11px",
        "border-radius": "50%",
        "background": "#0f1220",
        "transition": "left 120ms ease, background 120ms ease",
    }
    ".shield-card.off .switch" => {
        "background": "color-mix(in srgb, var(--text) 14%, transparent)",
    }
    ".shield-card.off .switch-knob" => {
        "left": "2px",
        "background": "var(--muted)",
    }
    ".main" => {
        "display": "flex",
        "flex-direction": "column",
        "min-width": "0",
        "min-height": "0",
    }
    ".toolbar" => {
        "display": "flex",
        "align-items": "center",
        "gap": "8px",
        "height": "var(--toolbar-h)",
        "flex": "none",
        "padding": "0 8px",
        "background": "var(--bg)",
        "border-bottom": "1px solid var(--border)",
    }
    ".shell.side-left .toolbar" => {
        "padding-right": "142px",
    }
    ".nav-group, .tool-group" => {
        "display": "flex",
        "align-items": "center",
        "gap": "2px",
    }
    ".nav-btn, .tool-btn" => {
        "position": "relative",
        "display": "grid",
        "place-items": "center",
        "width": "30px",
        "height": "30px",
        "border-radius": "12px",
        "color": "var(--text-soft)",
        "transition": "background 120ms ease, color 120ms ease",
    }
    ".nav-btn:hover:not(:disabled), .tool-btn:hover" => {
        "background": "var(--surface-hover)",
        "color": "var(--text)",
    }
    ".nav-btn:disabled" => {
        "color": "color-mix(in srgb, var(--muted) 42%, transparent)",
    }
    ".tool-btn.on" => {
        "color": "var(--accent-text)",
    }
    ".tool-btn.off" => {
        "color": "var(--muted)",
    }
    ".tool-btn.active" => {
        "background": "var(--surface-active)",
        "color": "var(--accent-text)",
        "box-shadow": "inset 0 0 0 1px color-mix(in srgb, var(--accent) 16%, transparent)",
    }
    ".tool-badge" => {
        "position": "absolute",
        "top": "-1px",
        "right": "-2px",
        "display": "grid",
        "place-items": "center",
        "min-width": "14px",
        "height": "14px",
        "padding": "0 3px",
        "border-radius": "10px",
        "background": "var(--accent)",
        "color": "var(--accent-ink, #0f1220)",
        "font-size": "9px",
        "font-weight": "700",
        "line-height": "1",
        "pointer-events": "none",
    }
    ".omnibox" => {
        "display": "flex",
        "align-items": "center",
        "gap": "9px",
        "flex": "1",
        "min-width": "0",
        "height": "min(30px, calc(var(--toolbar-h) - 8px))",
        "padding": "0 8px 0 11px",
        "border-radius": "13px",
        "background": "var(--surface)",
        "border": "1px solid var(--border)",
        "transition": "border-color 120ms ease, background 120ms ease",
    }
    ".omnibox:hover" => {
        "background": "var(--surface-hover)",
        "border-color": "var(--border-strong)",
    }
    ".omnibox:focus-within" => {
        "background": "var(--surface-hover)",
        "border-color": "color-mix(in srgb, var(--accent) 45%, transparent)",
    }
    ".omni-dot" => {
        "flex": "none",
        "width": "6px",
        "height": "6px",
        "border-radius": "50%",
        "background": "var(--accent)",
        "box-shadow": "0 0 0 3px var(--accent-soft)",
    }
    ".omni-input" => {
        "flex": "1",
        "min-width": "0",
        "height": "100%",
        "padding": "0",
        "border": "0",
        "outline": "none",
        "background": "transparent",
        "color": "var(--text-soft)",
        "font": "inherit",
        "font-size": "13px",
        "letter-spacing": "0.005em",
        "user-select": "text",
        "-webkit-user-select": "text",
        "cursor": "text",
    }
    ".omni-input::placeholder" => {
        "color": "color-mix(in srgb, var(--muted) 80%, transparent)",
    }
    ".omni-input:focus" => {
        "color": "var(--text)",
    }
    ".omni-key" => {
        "flex": "none",
        "padding": "2px 6px",
        "border-radius": "8px",
        "background": "color-mix(in srgb, var(--text) 4%, transparent)",
        "font-size": "10.5px",
        "color": "var(--muted)",
    }
    ".window-controls" => {
        "position": "absolute",
        "top": "0",
        "right": "0",
        "z-index": "20",
        "display": "flex",
        "height": "var(--toolbar-h)",
    }
    ".win-btn" => {
        "display": "grid",
        "place-items": "center",
        "width": "46px",
        "height": "100%",
        "border-radius": "0",
        "color": "var(--text-soft)",
        "transition": "background 100ms ease, color 100ms ease",
    }
    ".win-btn:hover" => {
        "background": "color-mix(in srgb, var(--text) 8%, transparent)",
        "color": "var(--text)",
    }
    ".win-btn.close:hover" => {
        "background": "#e81123",
        "color": "#ffffff",
    }
    ".viewport" => {
        "position": "relative",
        "flex": "1",
        "min-height": "0",
        "overflow": "hidden",
    }
    ".backdrop" => {
        "position": "absolute",
        "inset": "0",
        "display": "grid",
        "place-items": "center",
        "background": "var(--bg)",
    }
    ".backdrop-inner" => {
        "position": "relative",
        "display": "flex",
        "flex-direction": "column",
        "align-items": "center",
        "gap": "4px",
    }
    ".backdrop-halo" => {
        "position": "absolute",
        "top": "60px",
        "left": "50%",
        "width": "340px",
        "height": "340px",
        "transform": "translate(-50%, -50%)",
        "border-radius": "50%",
        "background": "radial-gradient( circle, color-mix(in srgb, var(--accent) 30%, transparent) 0%, color-mix(in srgb, var(--accent) 11%, transparent) 36%, transparent 68% )",
        "filter": "blur(12px)",
        "pointer-events": "none",
    }
    ".backdrop-icon" => {
        "position": "relative",
        "z-index": "1",
        "width": "118px",
        "height": "118px",
        "margin-bottom": "4px",
        "object-fit": "contain",
        "pointer-events": "none",
    }
    ".backdrop-title" => {
        "position": "relative",
        "z-index": "1",
        "margin": "0",
        "font-size": "38px",
        "font-weight": "600",
        "letter-spacing": "0.04em",
        "color": "var(--text)",
    }
    ".backdrop-tagline" => {
        "position": "relative",
        "z-index": "1",
        "margin": "6px 0 0",
        "font-size": "13px",
        "letter-spacing": "0.08em",
        "color": "var(--muted)",
    }
    ".bun[data-surface='pastel'][data-pastel='light'] .backdrop-icon, .bun[data-surface='pastel'][data-pastel='light'] .brand-icon" => {
        "filter": "brightness(0) saturate(100%) opacity(0.82)",
    }
    ".backdrop-foot" => {
        "position": "absolute",
        "bottom": "18px",
        "left": "0",
        "right": "0",
        "text-align": "center",
        "font-size": "11px",
        "letter-spacing": "0.06em",
        "color": "var(--muted)",
    }
    ".donate-page" => {
        "position": "absolute",
        "inset": "0",
        "overflow-y": "auto",
        "background": "var(--backdrop-grad)",
        "scrollbar-gutter": "stable",
    }
    ".donate-inner" => {
        "box-sizing": "border-box",
        "width": "min(950px, 100%)",
        "margin": "0 auto",
        "padding": "44px clamp(12px, 3vw, 28px) 48px",
        "display": "flex",
        "flex-direction": "column",
        "color": "var(--text)",
    }
    ".donate-page .support-head" => {
        "padding": "0",
        "margin-bottom": "8px",
        "justify-content": "center",
    }
    ".donate-page .support-title" => {
        "flex": "none",
    }
    ".donate-page .support-lead" => {
        "max-width": "560px",
        "margin": "0 auto 22px",
        "text-align": "center",
    }
    ".settings-overlay" => {
        "position": "fixed",
        "inset": "0",
        "z-index": "60",
        "display": "flex",
        "align-items": "center",
        "justify-content": "center",
        "padding": "30px",
        "background": "color-mix(in srgb, #06080e 58%, transparent)",
        "animation": "settings-fade 120ms ease",
    }
    "@keyframes settings-fade" => [
        "from" => {
            "opacity": "0",
        }
        "to" => {
            "opacity": "1",
        }
    ]
    ".settings-window" => {
        "display": "flex",
        "width": "min(1040px, 100%)",
        "height": "min(700px, 100%)",
        "border-radius": "20px",
        "overflow": "hidden",
        "border": "1px solid var(--window-border)",
        "background": "var(--panel-grad)",
        "box-shadow": "var(--shadow-strong)",
        "animation": "settings-pop 140ms ease",
    }
    "@keyframes settings-pop" => [
        "from" => {
            "opacity": "0",
            "transform": "translateY(6px) scale(0.985)",
        }
        "to" => {
            "opacity": "1",
            "transform": "none",
        }
    ]
    ".panel-close" => {
        "display": "grid",
        "place-items": "center",
        "flex": "none",
        "width": "32px",
        "height": "32px",
        "border-radius": "12px",
        "color": "var(--muted)",
        "transition": "background 120ms ease, color 120ms ease",
    }
    ".panel-close:hover" => {
        "background": "var(--surface-hover)",
        "color": "var(--text)",
    }
    ".shield-widget" => {
        "display": "flex",
        "flex-direction": "column",
        "gap": "14px",
        "padding": "16px",
    }
    ".shield-widget-head" => {
        "display": "flex",
        "align-items": "center",
        "gap": "12px",
    }
    ".shield-widget-text" => {
        "display": "flex",
        "flex-direction": "column",
        "gap": "2px",
        "flex": "1",
        "min-width": "0",
    }
    ".widget-icon" => {
        "display": "grid",
        "place-items": "center",
        "flex": "none",
        "width": "36px",
        "height": "36px",
        "border-radius": "14px",
        "background": "var(--accent-soft)",
        "color": "var(--accent-text)",
    }
    ".shield-widget.off .widget-icon" => {
        "background": "color-mix(in srgb, var(--text) 6%, transparent)",
        "color": "var(--muted)",
    }
    ".pill" => {
        "margin-left": "auto",
        "padding": "3px 9px",
        "border-radius": "999px",
        "background": "color-mix(in srgb, var(--text) 7%, transparent)",
        "color": "var(--muted)",
        "font-size": "11px",
        "font-weight": "600",
        "white-space": "nowrap",
    }
    ".pill.ok" => {
        "background": "var(--accent-soft)",
        "color": "var(--accent-text)",
    }
    ".widget-actions" => {
        "display": "flex",
        "flex-wrap": "wrap",
        "gap": "8px",
    }
    ".btn" => {
        "padding": "7px 12px",
        "border-radius": "12px",
        "background": "var(--surface)",
        "border": "1px solid var(--border)",
        "color": "var(--text-soft)",
        "font-size": "12.5px",
        "transition": "background 120ms ease, border-color 120ms ease, color 120ms ease",
    }
    ".btn:hover:not(:disabled)" => {
        "background": "var(--surface-hover)",
        "border-color": "var(--border-strong)",
        "color": "var(--text)",
    }
    ".btn:disabled" => {
        "opacity": "0.45",
    }
    ".settings-panel" => {
        "display": "flex",
        "flex": "1",
        "min-width": "0",
        "min-height": "0",
        "padding": "0",
        "overflow": "hidden",
    }
    ".transfer-banner" => {
        "display": "flex",
        "align-items": "center",
        "gap": "10px",
        "margin": "0 0 18px",
        "padding": "10px 12px",
        "border-radius": "13px",
        "border": "1px solid var(--border)",
        "background": "color-mix(in srgb, var(--text) 4%, transparent)",
        "font-size": "12.5px",
        "color": "var(--text-soft)",
    }
    ".transfer-banner.ok" => {
        "border-color": "color-mix(in srgb, var(--accent) 28%, transparent)",
        "background": "color-mix(in srgb, var(--accent) 8%, transparent)",
    }
    ".transfer-banner.bad" => {
        "border-color": "rgba(255, 138, 138, 0.35)",
        "background": "rgba(255, 138, 138, 0.08)",
    }
    ".transfer-banner-text" => {
        "flex": "1",
        "min-width": "0",
    }
    ".transfer-banner-path" => {
        "flex": "0 1 auto",
        "max-width": "230px",
        "overflow": "hidden",
        "text-overflow": "ellipsis",
        "white-space": "nowrap",
        "color": "var(--muted)",
        "font-size": "11.5px",
    }
    ".transfer-banner-close" => {
        "display": "grid",
        "place-items": "center",
        "flex": "none",
        "width": "22px",
        "height": "22px",
        "border-radius": "9px",
        "color": "var(--muted)",
        "font-size": "15px",
        "line-height": "1",
    }
    ".transfer-banner-close:hover" => {
        "background": "color-mix(in srgb, var(--text) 8%, transparent)",
        "color": "var(--text)",
    }
    ".transfer-error" => {
        "margin": "0 0 16px",
        "padding": "9px 12px",
        "border-radius": "13px",
        "border": "1px solid rgba(255, 138, 138, 0.35)",
        "background": "rgba(255, 138, 138, 0.08)",
        "color": "#ffb3b3",
        "font-size": "12.5px",
    }
    ".transfer-block" => {
        "display": "flex",
        "flex-direction": "column",
        "gap": "12px",
        "padding": "14px 16px 16px",
    }
    ".transfer-preview" => {
        "display": "flex",
        "flex-direction": "column",
        "gap": "10px",
        "padding": "14px 16px 16px",
        "border-top": "1px solid var(--border)",
        "background": "color-mix(in srgb, var(--text) 1.8%, transparent)",
    }
    ".transfer-preview-head" => {
        "display": "flex",
        "align-items": "center",
        "gap": "10px",
    }
    ".transfer-file" => {
        "flex": "1",
        "min-width": "0",
        "overflow": "hidden",
        "text-overflow": "ellipsis",
        "white-space": "nowrap",
        "font-size": "13px",
        "font-weight": "600",
        "color": "var(--text)",
    }
    ".transfer-meta" => {
        "display": "flex",
        "flex-wrap": "wrap",
        "gap": "6px 14px",
        "font-size": "12px",
        "color": "var(--muted)",
    }
    ".transfer-tabs" => {
        "display": "flex",
        "flex-wrap": "wrap",
        "gap": "5px",
        "max-height": "74px",
        "overflow-y": "auto",
    }
    ".transfer-tab" => {
        "max-width": "210px",
        "overflow": "hidden",
        "text-overflow": "ellipsis",
        "white-space": "nowrap",
        "padding": "2px 9px",
        "border-radius": "999px",
        "background": "color-mix(in srgb, var(--text) 5.5%, transparent)",
        "border": "1px solid var(--border)",
        "font-size": "11.5px",
        "color": "var(--text-soft)",
    }
    ".transfer-options" => {
        "display": "flex",
        "flex-direction": "column",
        "gap": "8px",
        "padding": "10px 12px",
        "border-radius": "13px",
        "background": "color-mix(in srgb, var(--text) 2.5%, transparent)",
        "border": "1px solid var(--border)",
    }
    ".transfer-radio" => {
        "display": "flex",
        "flex-wrap": "wrap",
        "gap": "6px 18px",
        "padding-left": "22px",
    }
    ".transfer-radio.disabled" => {
        "opacity": "0.45",
    }
    ".transfer-check" => {
        "display": "flex",
        "align-items": "center",
        "gap": "8px",
        "font-size": "12.5px",
        "color": "var(--text-soft)",
    }
    ".transfer-check input" => {
        "width": "14px",
        "height": "14px",
        "margin": "0",
        "accent-color": "var(--accent)",
    }
    ".transfer-password-row" => {
        "display": "flex",
        "align-items": "center",
        "flex-wrap": "wrap",
        "gap": "10px",
    }
    ".vault-choice, .vault-row" => {
        "display": "flex",
        "flex-wrap": "wrap",
        "align-items": "center",
        "gap": "8px",
        "font-size": "13px",
    }
    ".vault-choice" => {
        "justify-content": "center",
        "margin-bottom": "14px",
    }
    ".vault-choice strong" => {
        "width": "100%",
    }
    ".vault-fields" => {
        "display": "grid",
        "gap": "12px",
        "padding": "14px",
        "font-size": "13px",
        "line-height": "1.5",
        "overflow-wrap": "anywhere",
    }
    ".vault-row .transfer-input" => {
        "flex": "1 1 155px",
        "min-width": "0",
    }
    ".vault-fields output" => {
        "white-space": "pre-wrap",
        "user-select": "text",
        "-webkit-user-select": "text",
    }
    ".transfer-input" => {
        "width": "210px",
        "height": "30px",
        "padding": "0 10px",
        "border-radius": "11px",
        "border": "1px solid var(--border-strong)",
        "background": "var(--surface)",
        "color": "var(--text)",
        "font": "inherit",
        "font-size": "12.5px",
        "outline": "none",
        "user-select": "text",
        "-webkit-user-select": "text",
    }
    ".transfer-input::placeholder" => {
        "color": "color-mix(in srgb, var(--muted) 85%, transparent)",
    }
    ".transfer-input:focus" => {
        "border-color": "color-mix(in srgb, var(--accent) 45%, transparent)",
        "background": "var(--surface-hover)",
    }
    ".transfer-note" => {
        "margin": "0",
        "font-size": "12px",
        "line-height": "1.55",
        "color": "var(--muted)",
    }
    ".btn.primary" => {
        "background": "var(--accent)",
        "border-color": "var(--accent)",
        "color": "var(--accent-ink, #10121a)",
        "font-weight": "600",
    }
    ".btn.primary:hover:not(:disabled)" => {
        "background": "color-mix(in srgb, var(--accent) 86%, #ffffff)",
        "border-color": "color-mix(in srgb, var(--accent) 86%, #ffffff)",
        "color": "var(--accent-ink, #10121a)",
    }
    ".btn.danger" => {
        "background": "#e81123",
        "border-color": "#e81123",
        "color": "#ffffff",
        "font-weight": "600",
    }
    ".btn.danger:hover:not(:disabled)" => {
        "background": "#ff3b4a",
        "border-color": "#ff3b4a",
        "color": "#ffffff",
    }
    ".layout-picker" => {
        "display": "flex",
        "flex-direction": "column",
        "gap": "14px",
        "padding": "16px",
    }
    ".layout-cards" => {
        "display": "flex",
        "flex-wrap": "wrap",
        "gap": "10px",
    }
    ".layout-card" => {
        "display": "flex",
        "flex-direction": "column",
        "align-items": "center",
        "gap": "8px",
        "padding": "6px 6px 8px",
        "border-radius": "14px",
        "border": "1px solid transparent",
        "transition": "background 120ms ease, border-color 120ms ease",
    }
    ".layout-card:hover" => {
        "background": "color-mix(in srgb, var(--text) 3.5%, transparent)",
    }
    ".layout-card.active" => {
        "background": "color-mix(in srgb, var(--accent) 7%, transparent)",
        "border-color": "color-mix(in srgb, var(--accent) 35%, transparent)",
    }
    ".layout-card-label" => {
        "font-size": "12px",
        "color": "var(--muted)",
        "white-space": "nowrap",
    }
    ".layout-card.active .layout-card-label" => {
        "color": "var(--text)",
    }
    ".theme-picker" => {
        "display": "flex",
        "flex-direction": "column",
        "gap": "16px",
        "padding": "16px",
    }
    ".theme-line" => {
        "display": "flex",
        "flex-direction": "column",
        "gap": "9px",
    }
    ".theme-caption" => {
        "font-size": "12px",
        "color": "var(--muted)",
    }
    ".swatches" => {
        "display": "flex",
        "align-items": "center",
        "flex-wrap": "wrap",
        "gap": "9px",
    }
    ".swatch" => {
        "position": "relative",
        "width": "24px",
        "height": "24px",
        "border-radius": "50%",
        "background": "var(--swatch)",
        "border": "2px solid var(--surface)",
        "box-shadow": "0 0 0 1px var(--border-strong)",
        "transition": "transform 120ms ease, box-shadow 120ms ease",
    }
    ".swatch:hover" => {
        "transform": "scale(1.08)",
    }
    ".swatch.active" => {
        "box-shadow": "0 0 0 2px var(--bg), 0 0 0 4px var(--swatch)",
    }
    ".swatch-custom" => {
        "display": "grid",
        "place-items": "center",
        "overflow": "hidden",
        "background": "conic-gradient(from 200deg, #ffa8bd, #ffc9a8, #f5e6a6, #a9e2c4, #a6d8ee, #bcb0ff, #ffa8bd)",
    }
    ".swatch-custom input" => {
        "position": "absolute",
        "inset": "0",
        "width": "100%",
        "height": "100%",
        "padding": "0",
        "border": "0",
        "opacity": "0",
        "cursor": "pointer",
    }
    ".swatch-plus" => {
        "display": "grid",
        "place-items": "center",
        "width": "14px",
        "height": "14px",
        "border-radius": "50%",
        "background": "#12131a",
        "color": "#ffffff",
        "font-size": "12px",
        "font-weight": "700",
        "line-height": "1",
        "pointer-events": "none",
    }
    ".theme-hex" => {
        "margin-left": "4px",
        "padding": "3px 8px",
        "border-radius": "9px",
        "background": "color-mix(in srgb, var(--text) 6%, transparent)",
        "font-family": "inherit",
        "font-size": "11.5px",
        "color": "var(--text-soft)",
    }
    ".finish-cards" => {
        "display": "flex",
        "flex-wrap": "wrap",
        "gap": "10px",
    }
    ".finish-card" => {
        "display": "flex",
        "flex-direction": "column",
        "align-items": "center",
        "gap": "7px",
        "padding": "6px 6px 7px",
        "border-radius": "14px",
        "border": "1px solid transparent",
        "transition": "background 120ms ease, border-color 120ms ease",
    }
    ".finish-card:hover" => {
        "background": "color-mix(in srgb, var(--text) 4%, transparent)",
    }
    ".finish-card.active" => {
        "background": "color-mix(in srgb, var(--accent) 9%, transparent)",
        "border-color": "color-mix(in srgb, var(--accent) 38%, transparent)",
    }
    ".finish-thumb" => {
        "display": "block",
        "width": "92px",
        "height": "56px",
        "border-radius": "11px",
        "border": "1px solid var(--border-strong)",
        "overflow": "hidden",
        "transition": "border-color 120ms ease, box-shadow 120ms ease",
    }
    ".finish-card.active .finish-thumb" => {
        "border-color": "var(--accent)",
        "box-shadow": "0 0 0 2px var(--accent-soft)",
    }
    ".finish-thumb.matte" => {
        "background": "linear-gradient(180deg, #242938 0%, #1e2231 26%, #191c29 58%, #141620 100%)",
    }
    ".finish-thumb.glass" => {
        "background": "radial-gradient(44px 32px at 28% 36%, rgba(150, 186, 255, 0.42) 0%, rgba(150, 186, 255, 0.12) 45%, transparent 78%), radial-gradient(46px 36px at 76% 68%, rgba(196, 154, 255, 0.36) 0%, rgba(196, 154, 255, 0.1) 48%, transparent 78%), linear-gradient(140deg, rgba(124, 154, 224, 0.30) 0%, rgba(78, 92, 142, 0.34) 52%, rgba(40, 48, 80, 0.42) 100%)",
        "box-shadow": "inset 0 1px 0 rgba(255, 255, 255, 0.32)",
    }
    ".finish-thumb.pastel" => {
        "background": "radial-gradient(52px 34px at 72% 26%, rgba(255, 255, 255, 0.62) 0%, transparent 78%), linear-gradient(140deg, #fbe2ee 0%, #ebe1fb 38%, #e0f1ea 72%, #fff0e4 100%)",
        "border-color": "rgba(120, 86, 112, 0.20)",
    }
    ".finish-thumb.ribbed" => {
        "background": "repeating-linear-gradient(0deg, rgba(255, 255, 255, 0.06) 0 1px, transparent 1px 5px), linear-gradient(180deg, #202432 0%, #1a1d29 55%, #151720 100%)",
    }
    ".finish-label" => {
        "font-size": "12px",
        "color": "var(--muted)",
    }
    ".finish-card.active .finish-label" => {
        "color": "var(--text)",
    }
    ".segmented" => {
        "display": "inline-flex",
        "gap": "3px",
        "padding": "3px",
        "border-radius": "13px",
        "background": "var(--surface)",
        "border": "1px solid var(--border)",
    }
    ".segmented button" => {
        "padding": "5px 18px",
        "border-radius": "10px",
        "font-size": "12.5px",
        "color": "var(--text-soft)",
        "transition": "background 120ms ease, color 120ms ease",
    }
    ".segmented button:hover" => {
        "color": "var(--text)",
    }
    ".segmented button.active" => {
        "background": "var(--surface-active)",
        "color": "var(--text)",
        "box-shadow": "inset 0 0 0 1px color-mix(in srgb, var(--accent) 32%, transparent)",
    }
    ".theme-seg" => {
        "align-self": "flex-start",
    }
    ".search-picker" => {
        "display": "flex",
        "flex-direction": "column",
        "gap": "14px",
        "padding": "16px",
    }
    ".engine-grid" => {
        "display": "grid",
        "grid-template-columns": "repeat(auto-fit, minmax(280px, 1fr))",
        "gap": "10px",
    }
    ".engine-card" => {
        "display": "flex",
        "align-items": "center",
        "gap": "12px",
        "padding": "12px 14px",
        "border-radius": "15px",
        "border": "1px solid var(--border)",
        "background": "color-mix(in srgb, var(--text) 3%, transparent)",
        "text-align": "left",
        "transition": "background 120ms ease, border-color 120ms ease",
    }
    ".engine-card:hover" => {
        "background": "color-mix(in srgb, var(--text) 6%, transparent)",
    }
    ".engine-card.active" => {
        "border-color": "color-mix(in srgb, var(--accent) 55%, transparent)",
        "background": "color-mix(in srgb, var(--accent) 9%, transparent)",
    }
    ".engine-badge" => {
        "display": "grid",
        "place-items": "center",
        "flex": "none",
        "width": "34px",
        "height": "34px",
        "border-radius": "13px",
        "background": "color-mix(in srgb, var(--text) 7%, transparent)",
        "color": "var(--text-soft)",
        "font-size": "15px",
        "font-weight": "700",
    }
    ".engine-card.active .engine-badge" => {
        "background": "var(--accent-soft)",
        "color": "var(--accent-text)",
    }
    ".engine-text" => {
        "display": "flex",
        "flex-direction": "column",
        "gap": "2px",
        "flex": "1",
        "min-width": "0",
    }
    ".engine-name" => {
        "font-size": "13px",
        "font-weight": "600",
        "color": "var(--text)",
    }
    ".engine-hint" => {
        "font-size": "11.5px",
        "color": "var(--muted)",
    }
    ".engine-site" => {
        "font-size": "11px",
        "color": "var(--muted)",
        "opacity": "0.8",
    }
    ".engine-radio" => {
        "position": "relative",
        "flex": "none",
        "width": "16px",
        "height": "16px",
        "border-radius": "50%",
        "border": "1.5px solid var(--border-strong)",
    }
    ".engine-card.active .engine-radio" => {
        "border-color": "var(--accent)",
    }
    ".engine-card.active .engine-radio::after" => {
        "content": "''",
        "position": "absolute",
        "inset": "3px",
        "border-radius": "50%",
        "background": "var(--accent)",
    }
    ".layout-thumb" => {
        "position": "relative",
        "display": "block",
        "width": "108px",
        "height": "68px",
        "border-radius": "13px",
        "overflow": "hidden",
        "border": "1px solid var(--border-strong)",
        "background": "radial-gradient(84px 52px at 70% 28%, color-mix(in srgb, var(--accent) 28%, transparent) 0%, color-mix(in srgb, var(--accent) 8%, transparent) 42%, transparent 78%), linear-gradient(160deg, #2f3a5c 0%, #343b61 38%, #2b3150 68%, #242a45 100%)",
        "transition": "border-color 120ms ease, box-shadow 120ms ease",
    }
    ".layout-card.active .layout-thumb" => {
        "border-color": "var(--accent)",
        "box-shadow": "0 0 0 2px color-mix(in srgb, var(--accent) 22%, transparent)",
    }
    ".lt-side, .lt-tool" => {
        "position": "absolute",
        "display": "flex",
        "box-sizing": "border-box",
        "margin": "0",
    }
    ".lt-side" => {
        "background": "#10131d",
    }
    ".lt-tool" => {
        "background": "#191d2b",
        "border-bottom": "1px solid color-mix(in srgb, var(--text) 8%, transparent)",
    }
    ".lt-pill" => {
        "display": "block",
        "flex": "none",
        "width": "12px",
        "height": "4px",
        "border-radius": "3px",
        "background": "color-mix(in srgb, var(--text) 16%, transparent)",
    }
    ".lt-pill.on" => {
        "width": "16px",
        "height": "5px",
        "border-radius": "3.5px",
        "background": "var(--accent)",
    }
    ".lt-pill.short" => {
        "width": "10px",
    }
    ".layout-thumb.top .lt-side" => {
        "left": "0",
        "right": "0",
        "top": "0",
        "height": "15px",
        "flex-direction": "row",
        "align-items": "center",
        "gap": "4px",
        "padding": "0 6px",
        "border-bottom": "1px solid color-mix(in srgb, var(--text) 8%, transparent)",
    }
    ".layout-thumb.top .lt-pill" => {
        "width": "14px",
        "height": "6px",
        "border-radius": "4px",
    }
    ".layout-thumb.top .lt-pill.on" => {
        "width": "30px",
        "height": "6px",
        "border-radius": "4px",
    }
    ".layout-thumb.top .lt-pill.short" => {
        "width": "10px",
    }
    ".layout-thumb.top .lt-tool" => {
        "left": "0",
        "right": "0",
        "top": "15px",
        "height": "10px",
    }
    ".layout-thumb.left .lt-side" => {
        "left": "0",
        "top": "0",
        "bottom": "0",
        "width": "29px",
        "flex-direction": "column",
        "align-items": "center",
        "gap": "4px",
        "padding-top": "9px",
        "border-right": "1px solid color-mix(in srgb, var(--text) 8%, transparent)",
    }
    ".layout-thumb.left .lt-tool" => {
        "left": "29px",
        "right": "0",
        "top": "0",
        "height": "11px",
    }
    ".layout-thumb.right .lt-side" => {
        "right": "0",
        "top": "0",
        "bottom": "0",
        "width": "29px",
        "flex-direction": "column",
        "align-items": "center",
        "gap": "4px",
        "padding-top": "9px",
        "border-left": "1px solid color-mix(in srgb, var(--text) 8%, transparent)",
    }
    ".layout-thumb.right .lt-tool" => {
        "left": "0",
        "right": "29px",
        "top": "0",
        "height": "11px",
    }
    ".set-nav" => {
        "display": "flex",
        "flex-direction": "column",
        "gap": "10px",
        "flex": "none",
        "width": "218px",
        "padding": "14px 10px",
        "border-right": "1px solid var(--border)",
        "background": "color-mix(in srgb, var(--bg) 55%, transparent)",
        "overflow-y": "auto",
    }
    ".set-search" => {
        "display": "flex",
        "align-items": "center",
        "gap": "8px",
        "flex": "none",
        "height": "34px",
        "padding": "0 8px 0 10px",
        "border-radius": "12px",
        "background": "var(--surface)",
        "border": "1px solid var(--border-strong)",
        "color": "var(--muted)",
        "transition": "border-color 120ms ease, background 120ms ease, color 120ms ease",
    }
    ".set-search:focus-within" => {
        "border-color": "color-mix(in srgb, var(--accent) 45%, transparent)",
        "background": "var(--surface-hover)",
        "color": "var(--text-soft)",
    }
    ".set-search-input" => {
        "flex": "1",
        "min-width": "0",
        "height": "100%",
        "padding": "0",
        "border": "0",
        "outline": "none",
        "background": "transparent",
        "color": "var(--text)",
        "font": "inherit",
        "font-size": "13px",
        "user-select": "text",
        "-webkit-user-select": "text",
    }
    ".set-search-input::placeholder" => {
        "color": "color-mix(in srgb, var(--muted) 85%, transparent)",
    }
    ".set-search-clear" => {
        "display": "grid",
        "place-items": "center",
        "flex": "none",
        "width": "20px",
        "height": "20px",
        "border-radius": "9px",
        "color": "var(--muted)",
        "font-size": "15px",
        "line-height": "1",
    }
    ".set-search-clear:hover" => {
        "background": "color-mix(in srgb, var(--text) 8%, transparent)",
        "color": "var(--text)",
    }
    ".set-nav-list" => {
        "display": "flex",
        "flex-direction": "column",
        "gap": "2px",
    }
    ".set-nav-item" => {
        "display": "flex",
        "align-items": "center",
        "gap": "10px",
        "width": "100%",
        "padding": "8px 10px",
        "border-radius": "12px",
        "color": "var(--text-soft)",
        "font-size": "13px",
        "text-align": "start",
        "transition": "background 120ms ease, color 120ms ease",
    }
    ".set-nav-item svg" => {
        "flex": "none",
        "color": "var(--muted)",
        "transition": "color 120ms ease",
    }
    ".set-nav-item:hover" => {
        "background": "var(--surface-hover)",
        "color": "var(--text)",
    }
    ".set-nav-item:hover svg" => {
        "color": "var(--text-soft)",
    }
    ".set-nav-item.active" => {
        "background": "var(--surface-active)",
        "color": "var(--text)",
        "box-shadow": "inset 0 0 0 1px color-mix(in srgb, var(--accent) 14%, transparent)",
    }
    ".set-nav-item.active svg" => {
        "color": "var(--accent-text)",
    }
    ".set-nav-sep" => {
        "height": "1px",
        "margin": "8px 6px",
        "background": "var(--border)",
    }
    ".set-content" => {
        "position": "relative",
        "display": "flex",
        "flex-direction": "column",
        "flex": "1",
        "min-width": "0",
    }
    ".set-close" => {
        "position": "absolute",
        "top": "14px",
        "right": "16px",
        "z-index": "2",
    }
    ".set-scroll" => {
        "flex": "1",
        "overflow-y": "auto",
        "padding": "28px 36px 44px",
    }
    ".set-inner" => {
        "max-width": "720px",
        "margin": "0 auto",
    }
    ".set-title" => {
        "margin": "0 44px 22px 0",
        "font-size": "26px",
        "font-weight": "600",
        "letter-spacing": "0.005em",
        "color": "var(--text)",
    }
    ".set-group" => {
        "margin": "0 0 9px 2px",
        "font-size": "13.5px",
        "font-weight": "600",
        "color": "var(--text-soft)",
    }
    ".set-card" => {
        "margin-bottom": "22px",
        "border-radius": "15px",
        "background": "color-mix(in srgb, var(--text) 3.5%, transparent)",
        "border": "1px solid var(--border)",
        "overflow": "hidden",
    }
    ".set-row" => {
        "display": "flex",
        "align-items": "center",
        "justify-content": "space-between",
        "gap": "20px",
        "min-height": "54px",
        "padding": "10px 16px",
    }
    ".set-row + .set-row" => {
        "border-top": "1px solid var(--border)",
    }
    ".set-row-text" => {
        "display": "flex",
        "flex-direction": "column",
        "gap": "2px",
        "min-width": "0",
    }
    ".set-row-label" => {
        "font-size": "13.5px",
        "color": "var(--text)",
    }
    ".keep-on-exit" => {
        "display": "grid",
        "grid-template-columns": "repeat(auto-fit, minmax(155px, 1fr))",
        "padding": "14px 16px",
        "gap": "6px 12px",
    }
    ".keep-on-exit p" => {
        "grid-column": "1 / -1",
        "margin": "0 0 6px",
    }
    ".keep-on-exit label" => {
        "display": "flex",
        "align-items": "center",
        "gap": "8px",
        "min-height": "30px",
        "font-size": "13px",
        "cursor": "pointer",
        "accent-color": "var(--accent)",
    }
    ".set-row-hint" => {
        "font-size": "11.5px",
        "color": "var(--muted)",
    }
    ".set-row-control" => {
        "display": "flex",
        "align-items": "center",
        "gap": "10px",
        "flex": "none",
    }
    ".set-range" => {
        "width": "190px",
        "margin": "0",
        "accent-color": "var(--accent)",
    }
    ".set-value" => {
        "width": "44px",
        "font-size": "12.5px",
        "font-weight": "600",
        "color": "var(--text)",
        "font-variant-numeric": "tabular-nums",
        "text-align": "right",
    }
    ".set-status" => {
        "padding": "3px 9px",
        "border-radius": "999px",
        "background": "color-mix(in srgb, var(--text) 6%, transparent)",
        "color": "var(--muted)",
        "font-size": "11.5px",
        "font-weight": "600",
        "white-space": "nowrap",
    }
    ".set-status.ok" => {
        "background": "var(--accent-soft)",
        "color": "var(--accent-text)",
    }
    ".set-empty" => {
        "margin": "4px 0 0",
        "font-size": "13px",
        "color": "var(--muted)",
    }
    ".keys" => {
        "display": "flex",
        "align-items": "center",
        "gap": "4px",
    }
    ".key" => {
        "padding": "2px 7px",
        "border-radius": "9px",
        "background": "color-mix(in srgb, var(--text) 5.5%, transparent)",
        "border": "1px solid var(--border)",
        "font-family": "inherit",
        "font-size": "11px",
        "color": "var(--text-soft)",
        "white-space": "nowrap",
    }
    ".toggle" => {
        "position": "relative",
        "flex": "none",
        "width": "38px",
        "height": "22px",
        "border-radius": "999px",
        "background": "color-mix(in srgb, var(--text) 12%, transparent)",
        "box-shadow": "inset 0 0 0 1px color-mix(in srgb, var(--text) 6%, transparent)",
        "transition": "background 140ms ease",
    }
    ".toggle:hover" => {
        "background": "color-mix(in srgb, var(--text) 17%, transparent)",
    }
    ".toggle-knob" => {
        "position": "absolute",
        "top": "3px",
        "left": "3px",
        "width": "16px",
        "height": "16px",
        "border-radius": "50%",
        "background": "#aab2c7",
        "transition": "transform 140ms ease, background 140ms ease",
    }
    ".toggle.on" => {
        "background": "var(--accent)",
        "box-shadow": "none",
    }
    ".toggle.on:hover" => {
        "background": "var(--accent-hover)",
    }
    ".toggle.on .toggle-knob" => {
        "transform": "translateX(16px)",
        "background": "#10121a",
    }
    ".library-window" => {
        "flex-direction": "column",
        "width": "min(860px, 100%)",
        "height": "min(680px, 100%)",
        "background": "var(--panel-grad)",
    }
    ".library-head" => {
        "display": "flex",
        "align-items": "center",
        "gap": "12px",
        "padding": "18px 20px 14px 24px",
        "border-bottom": "1px solid var(--border)",
    }
    ".library-title" => {
        "flex": "1",
        "margin": "0",
        "font-size": "19px",
        "font-weight": "650",
        "letter-spacing": "-0.01em",
        "color": "var(--text)",
    }
    ".library-scroll" => {
        "display": "flex",
        "flex-direction": "column",
        "gap": "8px",
        "flex": "1",
        "min-height": "0",
        "padding": "16px 20px 20px",
        "overflow-y": "auto",
    }
    ".library-bar" => {
        "display": "flex",
        "align-items": "center",
        "gap": "10px",
        "margin-bottom": "4px",
    }
    ".library-grow" => {
        "flex": "1",
    }
    ".library-search" => {
        "flex": "1",
        "min-width": "0",
        "height": "34px",
        "padding": "0 12px",
        "border-radius": "12px",
        "border": "1px solid var(--border)",
        "background": "var(--surface)",
        "color": "var(--text)",
        "font-size": "13px",
        "outline": "none",
    }
    ".library-search:focus" => {
        "border-color": "color-mix(in srgb, var(--accent) 55%, transparent)",
    }
    ".library-count" => {
        "color": "var(--muted)",
        "font-size": "12px",
        "white-space": "nowrap",
    }
    ".library-empty" => {
        "display": "flex",
        "flex-direction": "column",
        "align-items": "center",
        "justify-content": "center",
        "gap": "6px",
        "flex": "1",
        "padding": "40px 16px",
        "text-align": "center",
        "color": "var(--muted)",
        "font-size": "14px",
    }
    ".library-empty p" => {
        "margin": "0",
    }
    ".library-empty-sub" => {
        "font-size": "12px",
        "opacity": "0.8",
    }
    ".lib-group" => {
        "margin": "10px 2px 2px",
        "font-size": "11px",
        "font-weight": "650",
        "letter-spacing": "0.07em",
        "text-transform": "uppercase",
        "color": "var(--muted)",
    }
    ".lib-row, .download-row" => {
        "display": "flex",
        "align-items": "center",
        "gap": "8px",
        "padding": "8px 10px",
        "border-radius": "14px",
        "border": "1px solid transparent",
        "background": "color-mix(in srgb, var(--surface) 55%, transparent)",
        "transition": "background 120ms ease, border-color 120ms ease",
    }
    ".lib-row:hover, .download-row:hover" => {
        "background": "var(--surface-hover)",
        "border-color": "var(--border)",
    }
    ".lib-badge" => {
        "display": "grid",
        "place-items": "center",
        "flex": "none",
        "width": "32px",
        "height": "32px",
        "border-radius": "12px",
        "background": "var(--accent-soft)",
        "color": "var(--accent-text)",
        "font-size": "13px",
        "font-weight": "700",
    }
    ".lib-time" => {
        "flex": "none",
        "width": "46px",
        "color": "var(--muted)",
        "font-size": "11px",
        "font-variant-numeric": "tabular-nums",
        "text-align": "right",
    }
    ".lib-main" => {
        "display": "flex",
        "flex-direction": "column",
        "gap": "1px",
        "flex": "1",
        "min-width": "0",
        "padding": "0",
        "text-align": "left",
        "color": "inherit",
    }
    ".lib-title" => {
        "overflow": "hidden",
        "color": "var(--text)",
        "font-size": "13px",
        "font-weight": "550",
        "text-overflow": "ellipsis",
        "white-space": "nowrap",
    }
    ".lib-main:hover .lib-title" => {
        "color": "var(--accent-text)",
    }
    ".lib-url" => {
        "overflow": "hidden",
        "color": "var(--muted)",
        "font-size": "11px",
        "text-overflow": "ellipsis",
        "white-space": "nowrap",
    }
    ".lib-rename" => {
        "flex": "1",
        "min-width": "0",
        "height": "30px",
        "padding": "0 10px",
        "border-radius": "11px",
        "border": "1px solid color-mix(in srgb, var(--accent) 55%, transparent)",
        "background": "var(--surface)",
        "color": "var(--text)",
        "font-size": "13px",
        "outline": "none",
    }
    ".lib-btn" => {
        "flex": "none",
        "display": "grid",
        "place-items": "center",
        "min-width": "28px",
        "height": "28px",
        "padding": "0 8px",
        "border-radius": "11px",
        "color": "var(--muted)",
        "font-size": "12px",
        "font-weight": "600",
        "transition": "background 120ms ease, color 120ms ease",
    }
    ".lib-btn:hover" => {
        "background": "var(--surface-active)",
        "color": "var(--text)",
    }
    ".lib-btn.primary" => {
        "background": "var(--accent-soft)",
        "color": "var(--accent-text)",
    }
    ".lib-btn.danger:hover" => {
        "background": "color-mix(in srgb, var(--danger) 18%, transparent)",
        "color": "var(--danger)",
    }
    ".download-row" => {
        "align-items": "flex-start",
        "padding": "10px 12px",
    }
    ".download-info" => {
        "display": "flex",
        "flex-direction": "column",
        "gap": "5px",
        "flex": "1",
        "min-width": "0",
    }
    ".download-top" => {
        "display": "flex",
        "align-items": "center",
        "gap": "8px",
    }
    ".download-state" => {
        "flex": "none",
        "padding": "2px 8px",
        "border-radius": "999px",
        "background": "color-mix(in srgb, var(--text) 8%, transparent)",
        "color": "var(--muted)",
        "font-size": "11px",
        "font-weight": "600",
    }
    ".download-state.ok" => {
        "background": "color-mix(in srgb, #5fd38d 16%, transparent)",
        "color": "#7fe0a5",
    }
    ".download-state.bad" => {
        "background": "color-mix(in srgb, var(--danger) 16%, transparent)",
        "color": "var(--danger)",
    }
    ".download-bar" => {
        "height": "5px",
        "border-radius": "999px",
        "background": "color-mix(in srgb, var(--text) 10%, transparent)",
        "overflow": "hidden",
    }
    ".download-fill" => {
        "display": "block",
        "height": "100%",
        "max-width": "100%",
        "border-radius": "inherit",
        "background": "var(--accent)",
        "transition": "width 180ms ease",
    }
    ".download-fill.done" => {
        "background": "#5fd38d",
    }
    ".download-fill.bad" => {
        "background": "var(--danger)",
    }
    ".download-meta" => {
        "overflow": "hidden",
        "color": "var(--muted)",
        "font-size": "11px",
        "text-overflow": "ellipsis",
        "white-space": "nowrap",
    }
    ".download-actions" => {
        "display": "flex",
        "align-items": "center",
        "gap": "4px",
        "flex": "none",
        "padding-top": "2px",
    }
    ".split-handle" => {
        "position": "absolute",
        "top": "0",
        "bottom": "0",
        "width": "6px",
        "z-index": "8",
        "display": "flex",
        "align-items": "center",
        "justify-content": "center",
        "cursor": "col-resize",
        "touch-action": "none",
        "background": "transparent",
        "transition": "background 140ms ease",
    }
    ".split-handle:hover, .split-handle.dragging" => {
        "background": "color-mix(in srgb, var(--accent) 30%, transparent)",
    }
    ".split-handle.closing" => {
        "background": "color-mix(in srgb, var(--danger) 45%, transparent)",
    }
    ".split-grip" => {
        "width": "6px",
        "height": "46px",
        "border-radius": "999px",
        "background-color": "var(--surface-active)",
        "background-image": "radial-gradient(circle, var(--muted) 1px, transparent 1.3px)",
        "background-size": "4px 7px",
        "background-position": "center",
        "box-shadow": "0 0 0 1px var(--border-strong), 0 4px 12px rgba(0, 0, 0, 0.35)",
        "opacity": "0.6",
        "transition": "opacity 140ms ease, background-color 140ms ease",
        "pointer-events": "none",
    }
    ".split-handle:hover .split-grip, .split-handle.dragging .split-grip" => {
        "opacity": "1",
        "background-color": "var(--accent-soft)",
    }
    ".split-handle.closing .split-grip" => {
        "background-color": "color-mix(in srgb, var(--danger) 30%, transparent)",
    }
    ".tab.dragging, .bm-tile.dragging" => {
        "opacity": "0.45",
    }
    ".tab.split-primary" => {
        "box-shadow": "inset 0 0 0 1px color-mix(in srgb, var(--accent) 45%, transparent)",
    }
    ".tab.split-second" => {
        "background": "color-mix(in srgb, var(--accent) 8%, transparent)",
        "box-shadow": "inset 0 0 0 1px color-mix(in srgb, var(--accent) 26%, transparent)",
    }
    ".tab.drop-left" => {
        "background": "color-mix(in srgb, var(--accent) 16%, transparent)",
        "box-shadow": "inset 3px 0 0 0 var(--accent), inset 0 0 0 1px color-mix(in srgb, var(--accent) 45%, transparent)",
    }
    ".tab.drop-right" => {
        "background": "color-mix(in srgb, var(--accent) 16%, transparent)",
        "box-shadow": "inset -3px 0 0 0 var(--accent), inset 0 0 0 1px color-mix(in srgb, var(--accent) 45%, transparent)",
    }
    ".tab.drop-before::after, .tab.drop-after::after" => {
        "content": "''",
        "position": "absolute",
        "left": "4px",
        "right": "4px",
        "height": "2px",
        "border-radius": "3px",
        "background": "var(--accent)",
        "pointer-events": "none",
    }
    ".tab.drop-before::after" => {
        "top": "-2px",
    }
    ".tab.drop-after::after" => {
        "bottom": "-2px",
    }
    ".shell.top .tab.drop-before::after, .shell.top .tab.drop-after::after" => {
        "left": "auto",
        "right": "auto",
        "top": "4px",
        "bottom": "4px",
        "width": "2px",
        "height": "auto",
    }
    ".shell.top .tab.drop-before::after" => {
        "left": "-2px",
    }
    ".shell.top .tab.drop-after::after" => {
        "right": "-2px",
    }
    ".tabs.strip-drop" => {
        "border-radius": "15px",
        "outline": "1px dashed color-mix(in srgb, var(--accent) 45%, transparent)",
        "outline-offset": "-3px",
    }
    ".tab-menu" => {
        "position": "fixed",
        "z-index": "90",
        "display": "flex",
        "flex-direction": "column",
        "min-width": "184px",
        "max-width": "min(294px, 100vw - 8px)",
        "padding": "5px",
        "border-radius": "14px",
        "border": "1px solid var(--border-strong)",
        "background": "var(--sidebar-grad)",
        "box-shadow": "var(--shadow-strong)",
    }
    ".tab-menu-item" => {
        "display": "flex",
        "align-items": "center",
        "min-height": "30px",
        "padding": "5px 10px",
        "border-radius": "10px",
        "color": "var(--text)",
        "font-size": "12.5px",
        "text-align": "left",
        "white-space": "normal",
        "transition": "background 100ms ease",
    }
    ".tab-menu-item:hover, .tab-menu-item:focus-visible" => {
        "background": "var(--surface-hover)",
    }
    ".tab-menu-check" => {
        "display": "inline-block",
        "width": "16px",
        "margin-right": "2px",
        "text-align": "center",
        "flex": "none",
        "color": "var(--accent-text)",
    }
    ".bm-bar" => {
        "display": "flex",
        "align-items": "center",
        "gap": "4px",
        "flex": "none",
        "height": "30px",
        "padding": "0 10px",
        "overflow-x": "auto",
        "overflow-y": "hidden",
        "border-bottom": "1px solid var(--border)",
        "background": "var(--panel-grad)",
        "scrollbar-width": "none",
    }
    ".bm-item" => {
        "display": "flex",
        "align-items": "center",
        "gap": "6px",
        "flex": "none",
        "max-width": "200px",
        "height": "22px",
        "padding": "0 8px 0 4px",
        "border-radius": "10px",
        "color": "var(--text-soft)",
        "font-size": "12px",
        "transition": "background 110ms ease, color 110ms ease",
    }
    ".bm-item:hover" => {
        "background": "var(--surface-hover)",
        "color": "var(--text)",
    }
    ".bm-dot" => {
        "display": "grid",
        "place-items": "center",
        "flex": "none",
        "width": "16px",
        "height": "16px",
        "border-radius": "8px",
        "background": "var(--accent-soft)",
        "color": "var(--accent-text)",
        "font-size": "9px",
        "font-weight": "700",
    }
    ".bm-label" => {
        "overflow": "hidden",
        "text-overflow": "ellipsis",
        "white-space": "nowrap",
    }
    ".bm-empty" => {
        "padding": "0 4px",
        "color": "var(--muted)",
        "font-size": "11.5px",
        "white-space": "nowrap",
    }
    ".shell.fullscreen .bm-bar" => {
        "display": "none",
    }
    ".shield-config" => {
        "display": "flex",
        "flex-direction": "column",
        "gap": "14px",
        "padding": "16px",
    }
    ".shield-lists" => {
        "display": "flex",
        "flex-direction": "column",
        "gap": "6px",
    }
    ".shield-list-row" => {
        "display": "flex",
        "align-items": "center",
        "gap": "10px",
        "padding": "8px 10px",
        "border-radius": "13px",
        "border": "1px solid var(--border)",
        "background": "color-mix(in srgb, var(--surface) 55%, transparent)",
    }
    ".shield-list-row .set-row-text" => {
        "flex": "1",
        "min-width": "0",
    }
    ".shield-list-title" => {
        "color": "var(--text)",
        "font-size": "13px",
        "font-weight": "550",
    }
    ".shield-list-url" => {
        "overflow": "hidden",
        "text-overflow": "ellipsis",
        "white-space": "nowrap",
        "font-size": "12px",
        "font-weight": "500",
    }
    ".shield-section" => {
        "display": "flex",
        "flex-direction": "column",
        "gap": "8px",
    }
    ".shield-section-head" => {
        "display": "flex",
        "align-items": "center",
        "gap": "10px",
    }
    ".shield-section-title" => {
        "flex": "1",
        "color": "var(--text)",
        "font-size": "12.5px",
        "font-weight": "600",
        "letter-spacing": "0.01em",
    }
    ".shield-textarea" => {
        "width": "100%",
        "min-height": "108px",
        "padding": "10px 12px",
        "border-radius": "13px",
        "border": "1px solid var(--border)",
        "background": "var(--surface)",
        "color": "var(--text)",
        "font-family": "'Cascadia Code', Consolas, monospace",
        "font-size": "12px",
        "line-height": "1.5",
        "resize": "vertical",
        "outline": "none",
        "user-select": "text",
        "-webkit-user-select": "text",
    }
    ".shield-textarea:focus" => {
        "border-color": "color-mix(in srgb, var(--accent) 55%, transparent)",
    }
    ".shield-textarea::placeholder" => {
        "color": "var(--muted)",
    }
    ".shield-add-row" => {
        "display": "flex",
        "align-items": "center",
        "gap": "8px",
    }
    ".shield-url-input" => {
        "flex": "1",
        "min-width": "0",
        "height": "34px",
    }
    ".shield-picker-row" => {
        "flex-direction": "row",
        "align-items": "center",
        "gap": "12px",
    }
    ".shield-picker-row .set-row-text" => {
        "flex": "1",
        "min-width": "0",
        "display": "flex",
        "flex-direction": "column",
        "gap": "2px",
    }
    ".ext-tool-btn" => {
        "overflow": "visible",
    }
    ".popup-wrap.extension-panel" => {
        "display":"flex",
        "justify-content":"space-between",
        "align-items":"flex-start",
        "border-radius":"12px 12px 0 0",
        "background":"var(--chrome-panel)",
        "max-height":"none",
        "overflow":"hidden",
        "padding-inline":"12px 4px",
    }
    ".extension-panel strong" => {
        "line-height":"34px",
        "text-overflow":"ellipsis",
        "white-space":"nowrap",
        "overflow":"hidden",
        "font-size":"13px",
    }
    ".ext-tool-icon" => {
        "width": "17px",
        "height": "17px",
        "object-fit": "contain",
        "pointer-events": "none",
        "border-radius": "6px",
    }
    ".ext-tool-letter" => {
        "display": "grid",
        "place-items": "center",
        "width": "17px",
        "height": "17px",
        "border-radius": "8px",
        "background": "color-mix(in srgb, var(--accent) 30%, transparent)",
        "color": "var(--text)",
        "font-size": "10.5px",
        "font-weight": "700",
        "line-height": "1",
        "pointer-events": "none",
    }
    ".ext-badge" => {
        "max-width": "28px",
        "overflow": "hidden",
        "white-space": "nowrap",
    }
    ".extensions-window" => {
        "width": "min(760px, 100%)",
        "height": "min(620px, 100%)",
    }
    ".ext-head-actions" => {
        "display": "flex",
        "align-items": "center",
        "gap": "8px",
    }
    ".ext-row" => {
        "display": "flex",
        "align-items": "flex-start",
        "gap": "12px",
        "padding": "12px 12px",
        "border-radius": "15px",
        "border": "1px solid var(--border)",
        "background": "var(--surface)",
    }
    ".ext-row.disabled" => {
        "opacity": "0.62",
    }
    ".ext-icon" => {
        "display": "grid",
        "place-items": "center",
        "flex": "none",
        "width": "36px",
        "height": "36px",
        "border-radius": "13px",
        "background": "color-mix(in srgb, var(--accent) 24%, transparent)",
        "color": "var(--text)",
        "font-size": "15px",
        "font-weight": "700",
        "overflow": "hidden",
    }
    ".ext-icon img" => {
        "width": "100%",
        "height": "100%",
        "object-fit": "contain",
    }
    ".ext-info" => {
        "display": "flex",
        "flex-direction": "column",
        "gap": "3px",
        "flex": "1",
        "min-width": "0",
    }
    ".ext-top" => {
        "display": "flex",
        "align-items": "baseline",
        "gap": "8px",
        "min-width": "0",
    }
    ".ext-top .lib-title" => {
        "min-width": "0",
        "overflow": "hidden",
        "text-overflow": "ellipsis",
        "white-space": "nowrap",
    }
    ".ext-version" => {
        "flex": "none",
        "font-size": "11px",
        "color": "var(--muted)",
    }
    ".ext-source" => {
        "flex": "none",
        "padding": "1px 7px",
        "border-radius": "999px",
        "border": "1px solid var(--border)",
        "font-size": "10.5px",
        "color": "var(--muted)",
    }
    ".ext-desc" => {
        "font-size": "12.5px",
        "color": "var(--text-soft, var(--text))",
        "overflow": "hidden",
        "text-overflow": "ellipsis",
        "display": "-webkit-box",
        "-webkit-line-clamp": "2",
        "line-clamp": "2",
        "-webkit-box-orient": "vertical",
    }
    ".ext-meta" => {
        "font-size": "11px",
        "color": "var(--muted)",
        "overflow-wrap": "anywhere",
    }
    ".ext-error" => {
        "font-size": "11.5px",
        "color": "#ff9a9a",
        "overflow-wrap": "anywhere",
    }
    ".ext-row .download-actions" => {
        "flex": "none",
        "align-items": "center",
    }
    ".install-overlay" => {
        "position": "fixed",
        "inset": "0",
        "z-index": "200",
        "display": "grid",
        "place-items": "center",
        "padding": "24px",
        "background": "rgba(6, 8, 14, 0.52)",
        "backdrop-filter": "blur(3px)",
    }
    ".install-modal" => {
        "display": "flex",
        "flex-direction": "column",
        "gap": "12px",
        "width": "min(440px, 100%)",
        "padding": "20px",
        "border-radius": "20px",
        "border": "1px solid var(--border)",
        "background": "var(--panel-grad, var(--sidebar))",
        "color": "var(--text)",
        "box-shadow": "0 24px 70px rgba(0, 0, 0, 0.5)",
    }
    ".install-head" => {
        "display": "flex",
        "align-items": "center",
        "gap": "12px",
    }
    ".install-icon" => {
        "display": "grid",
        "place-items": "center",
        "flex": "none",
        "width": "44px",
        "height": "44px",
        "border-radius": "15px",
        "object-fit": "contain",
        "background": "color-mix(in srgb, var(--accent) 24%, transparent)",
        "font-size": "18px",
        "font-weight": "700",
    }
    ".install-icon-letter" => {
        "color": "var(--text)",
    }
    ".install-head-text" => {
        "display": "flex",
        "flex-direction": "column",
        "gap": "2px",
        "min-width": "0",
    }
    ".install-title" => {
        "font-size": "16px",
        "font-weight": "650",
        "letter-spacing": "-0.01em",
    }
    ".install-version" => {
        "font-size": "12px",
        "color": "var(--muted)",
    }
    ".install-desc" => {
        "margin": "0",
        "font-size": "13px",
        "line-height": "1.45",
        "color": "var(--text-soft, var(--text))",
        "overflow-wrap": "anywhere",
    }
    ".install-perms" => {
        "display": "flex",
        "flex-direction": "column",
        "gap": "6px",
    }
    ".install-perms-title" => {
        "font-size": "11.5px",
        "font-weight": "600",
        "color": "var(--muted)",
        "text-transform": "uppercase",
        "letter-spacing": "0.04em",
    }
    ".install-chips" => {
        "display": "flex",
        "flex-wrap": "wrap",
        "gap": "6px",
        "max-height": "120px",
        "overflow-y": "auto",
    }
    ".install-chip" => {
        "padding": "3px 8px",
        "border-radius": "10px",
        "border": "1px solid var(--border)",
        "background": "var(--surface)",
        "font-size": "11.5px",
        "color": "var(--text)",
        "overflow-wrap": "anywhere",
    }
    ".install-chip.host" => {
        "color": "var(--muted)",
    }
    ".install-note" => {
        "margin": "0",
        "font-size": "11.5px",
        "line-height": "1.4",
        "color": "var(--muted)",
    }
    ".install-actions" => {
        "display": "flex",
        "justify-content": "flex-end",
        "gap": "8px",
        "margin-top": "4px",
    }
    ".sidebar-actions" => {
        "display": "flex",
        "align-items": "center",
        "justify-content": "space-between",
        "width": "100%",
        "gap": "8px",
    }
    ".bookmarks-corner-btn" => {
        "position": "relative",
        "align-self": "flex-start",
        "display": "grid",
        "place-items": "center",
        "width": "34px",
        "height": "34px",
        "border-radius": "13px",
        "border": "1px solid var(--border)",
        "background": "color-mix(in srgb, var(--text) 4%, transparent)",
        "color": "var(--text-soft)",
        "transition": "background 120ms ease, border-color 120ms ease, color 120ms ease",
    }
    ".bookmarks-corner-btn.hover-open::after, .bookmarks-top-btn.hover-open::after" => {
        "content": "''",
        "position": "absolute",
        "inset-inline": "-1px",
        "bottom": "100%",
        "height": "8px",
    }
    ".bookmarks-top-btn.hover-open::after" => {
        "top": "100%",
        "bottom": "auto",
        "height": "calc((var(--toolbar-h) - 30px) / 2 + 1px)",
    }
    ".support-corner-btn" => {
        "display": "grid",
        "place-items": "center",
        "width": "34px",
        "height": "34px",
        "border-radius": "13px",
        "border": "1px solid color-mix(in srgb, var(--support-heart) 36%, var(--border))",
        "background": "color-mix(in srgb, var(--support-heart) 10%, transparent)",
        "color": "var(--support-heart)",
        "transition": "background 120ms ease, border-color 120ms ease, color 120ms ease, transform 120ms ease",
    }
    ".support-corner-btn:hover" => {
        "background": "color-mix(in srgb, var(--support-heart) 18%, transparent)",
        "border-color": "color-mix(in srgb, var(--support-heart) 56%, transparent)",
        "color": "var(--support-heart-strong)",
        "transform": "translateY(-1px)",
    }
    ".support-top-btn" => {
        "color": "var(--support-heart)",
    }
    ".support-top-btn:hover:not(:disabled)" => {
        "background": "color-mix(in srgb, var(--support-heart) 14%, transparent)",
        "color": "var(--support-heart-strong)",
    }
    ".support-corner-btn:focus-visible, .support-top-btn:focus-visible" => {
        "outline": "2px solid color-mix(in srgb, var(--support-heart) 55%, transparent)",
        "outline-offset": "2px",
    }
    ".support-head" => {
        "display": "flex",
        "align-items": "center",
        "gap": "10px",
        "padding": "18px 20px 10px",
    }
    ".support-head-icon" => {
        "display": "grid",
        "place-items": "center",
        "width": "34px",
        "height": "34px",
        "border-radius": "12px",
        "background": "color-mix(in srgb, var(--support-heart) 14%, transparent)",
        "color": "var(--support-heart)",
        "flex": "none",
    }
    ".support-head-icon svg" => {
        "width": "20px",
        "height": "20px",
    }
    ".support-title" => {
        "margin": "0",
        "flex": "1",
        "font-size": "18px",
        "font-weight": "650",
        "letter-spacing": "-0.01em",
    }
    ".support-lead" => {
        "margin": "0 0 14px",
        "color": "var(--text-soft)",
        "font-size": "13px",
        "line-height": "1.5",
    }
    ".support-grid" => {
        "display": "flex",
        "flex-wrap": "wrap",
        "justify-content": "center",
        "gap": "12px",
    }
    ".support-card" => {
        "display": "flex",
        "box-sizing": "border-box",
        "flex": "1 1 232px",
        "max-width": "336px",
        "flex-direction": "column",
        "align-items": "center",
        "gap": "10px",
        "min-width": "0",
        "padding": "14px",
        "border-radius": "16px",
        "border": "1px solid var(--border)",
        "background": "color-mix(in srgb, var(--text) 4%, transparent)",
    }
    ".support-card-head" => {
        "display": "flex",
        "align-items": "center",
        "min-height": "38px",
        "gap": "7px",
        "width": "100%",
    }
    ".support-coin" => {
        "display": "grid",
        "place-items": "center",
        "width": "24px",
        "height": "24px",
        "border-radius": "8px",
        "color": "#ffffff",
        "font-size": "14px",
        "font-weight": "700",
        "line-height": "1",
    }
    ".support-coin.btc" => {
        "background": "#f7931a",
    }
    ".support-coin.eth" => {
        "background": "#627eea",
    }
    ".support-coin.usdt" => {
        "background": "#12866c",
    }
    ".support-network" => {
        "display": "block",
        "margin-top": "3px",
        "font-size": "12px",
        "font-weight": "500",
        "color": "var(--text-soft)",
    }
    ".support-coin-name" => {
        "font-size": "13.5px",
        "font-weight": "600",
    }
    ".support-ticker" => {
        "margin-left": "auto",
        "color": "var(--muted)",
        "font-size": "10.5px",
        "letter-spacing": "0.08em",
    }
    ".support-qr" => {
        "display": "block",
        "width": "min(160px, 100%)",
        "aspect-ratio": "1",
        "padding": "8px",
        "border-radius": "16px",
        "background": "#ffffff",
        "object-fit": "contain",
        "box-shadow": "0 0 0 1px var(--border)",
        "user-select": "none",
    }
    ".support-address" => {
        "display": "block",
        "box-sizing": "border-box",
        "width": "100%",
        "padding": "8px 10px",
        "border-radius": "10px",
        "background": "color-mix(in srgb, var(--text) 5%, transparent)",
        "color": "var(--text-soft)",
        "font-family": "ui-monospace, 'Cascadia Mono', Consolas, monospace",
        "font-size": "10.5px",
        "line-height": "1.45",
        "text-align": "center",
        "overflow-wrap": "anywhere",
        "user-select": "text",
        "-webkit-user-select": "text",
    }
    ".support-copy" => {
        "margin-top": "auto",
        "width": "100%",
        "white-space": "normal",
        "overflow-wrap": "anywhere",
    }
    ".support-copy.copied" => {
        "border-color": "color-mix(in srgb, var(--success) 45%, transparent)",
        "color": "var(--success)",
    }
    ".bookmarks-corner-btn:hover" => {
        "background": "var(--surface-hover)",
        "border-color": "var(--border-strong)",
        "color": "var(--text)",
    }
    ".bookmarks-corner-btn.active" => {
        "background": "var(--accent-soft)",
        "border-color": "color-mix(in srgb, var(--accent) 35%, transparent)",
        "color": "var(--accent-text)",
    }
    ".bookmarks-top-btn.active" => {
        "background": "var(--surface-active)",
        "color": "var(--accent-text)",
        "box-shadow": "inset 0 0 0 1px color-mix(in srgb, var(--accent) 16%, transparent)",
    }
    ".ephemeral-pill" => {
        "padding": "2px 7px",
        "border-radius": "999px",
        "border": "1px solid color-mix(in srgb, var(--accent) 34%, transparent)",
        "background": "var(--accent-soft)",
        "color": "var(--accent-text)",
        "font-size": "9.5px",
        "font-weight": "600",
        "letter-spacing": "0.02em",
        "white-space": "nowrap",
        "max-width": "120px",
        "overflow": "hidden",
        "text-overflow": "ellipsis",
    }
    ".about-hero" => {
        "display": "flex",
        "align-items": "center",
        "gap": "18px",
        "padding": "18px",
        "margin-bottom": "14px",
        "border-radius": "18px",
        "border": "1px solid var(--border)",
        "background": "radial-gradient(520px 260px at 12% 0%, color-mix(in srgb, var(--accent) 18%, transparent) 0%, transparent 72%), var(--surface)",
    }
    ".about-logo" => {
        "flex": "none",
        "display": "grid",
        "place-items": "center",
        "width": "150px",
        "height": "82px",
        "padding": "8px 14px",
        "border-radius": "16px",
        "background": "linear-gradient(145deg, #2a2340 0%, #1b1830 55%, #141322 100%)",
        "box-shadow": "inset 0 0 0 1px rgba(255, 255, 255, 0.1), 0 10px 26px rgba(0, 0, 0, 0.28)",
    }
    ".about-logo img" => {
        "width": "100%",
        "height": "100%",
        "object-fit": "contain",
        "pointer-events": "none",
    }
    ".about-hero-text h3" => {
        "margin": "0 0 3px",
        "font-size": "20px",
        "font-weight": "700",
    }
    ".about-hero-text p" => {
        "margin": "7px 0 0",
        "color": "var(--muted)",
        "font-size": "12.5px",
        "line-height": "1.45",
    }
    ".about-version" => {
        "color": "var(--accent-text)",
        "font-size": "12px",
        "font-weight": "600",
    }
    ".about-inline-actions, .about-actions" => {
        "display": "flex",
        "flex-wrap": "wrap",
        "gap": "8px",
    }
    ".about-actions" => {
        "margin": "12px 0 4px",
    }
    ".about-updates" => {
        "margin-top": "8px",
    }
    ".update-notes" => {
        "margin": "8px 0 0",
        "white-space": "pre-wrap",
        "color": "var(--text-soft)",
        "font-size": "12px",
        "line-height": "1.5",
    }
    ".tor-row" => {
        "display": "flex",
        "align-items": "center",
        "justify-content": "space-between",
        "gap": "12px",
        "margin-top": "10px",
        "padding-top": "12px",
        "border-top": "1px solid var(--border)",
    }
    ".help-intro" => {
        "margin": "0 0 12px",
        "color": "var(--text-soft)",
        "font-size": "13px",
        "line-height": "1.5",
    }
    ".help-index" => {
        "display": "flex",
        "flex-wrap": "wrap",
        "gap": "7px",
        "margin-bottom": "8px",
    }
    ".help-chip" => {
        "padding": "5px 11px",
        "border-radius": "999px",
        "border": "1px solid var(--border)",
        "background": "var(--surface)",
        "color": "var(--text-soft)",
        "font-size": "11.5px",
        "transition": "background 110ms ease, color 110ms ease, border-color 110ms ease",
    }
    ".help-chip:hover, .help-chip:focus-visible" => {
        "background": "var(--accent-soft)",
        "border-color": "color-mix(in srgb, var(--accent) 36%, transparent)",
        "color": "var(--accent-text)",
        "outline": "none",
    }
    ".help-section" => {
        "scroll-margin-top": "10px",
    }
    ".help-card" => {
        "display": "flex",
        "flex-direction": "column",
        "gap": "9px",
        "padding": "14px 16px",
    }
    ".help-card p" => {
        "margin": "0",
        "color": "var(--text-soft)",
        "font-size": "12.5px",
        "line-height": "1.55",
    }
    ".help-card h4" => {
        "margin": "6px 0 0",
        "color": "var(--text)",
        "font-size": "12.5px",
        "font-weight": "650",
    }
    ".help-card ul" => {
        "margin": "0",
        "padding-inline-start": "18px",
        "display": "flex",
        "flex-direction": "column",
        "gap": "5px",
        "color": "var(--text-soft)",
        "font-size": "12.5px",
        "line-height": "1.5",
    }
    ".help-note" => {
        "padding": "9px 11px",
        "border-radius": "11px",
        "background": "color-mix(in srgb, var(--accent) 10%, transparent)",
        "border": "1px solid color-mix(in srgb, var(--accent) 22%, transparent)",
        "color": "var(--text) !important",
    }
    ".privacy-card" => {
        "display": "flex",
        "flex-direction": "column",
        "gap": "12px",
        "padding": "14px 16px",
    }
    ".privacy-lead" => {
        "margin": "0",
        "color": "var(--text)",
        "font-size": "12.5px",
        "line-height": "1.5",
    }
    ".privacy-cols" => {
        "display": "grid",
        "grid-template-columns": "repeat(2, minmax(0, 1fr))",
        "gap": "16px",
    }
    ".privacy-cols h4" => {
        "margin": "0 0 6px",
        "font-size": "12px",
        "font-weight": "650",
        "color": "var(--text)",
    }
    ".privacy-cols ul" => {
        "margin": "0",
        "padding-inline-start": "17px",
        "display": "flex",
        "flex-direction": "column",
        "gap": "5px",
        "color": "var(--text-soft)",
        "font-size": "12px",
        "line-height": "1.5",
    }
    ".privacy-limit" => {
        "margin": "0",
        "color": "var(--muted)",
        "font-size": "11.5px",
        "line-height": "1.45",
    }
    ".privacy-ephemeral" => {
        "margin": "0",
        "padding": "9px 11px",
        "border-radius": "11px",
        "border": "1px solid color-mix(in srgb, var(--accent) 32%, transparent)",
        "background": "var(--accent-soft)",
        "color": "var(--accent-text)",
        "font-size": "12px",
        "line-height": "1.45",
    }
    ".network-card" => {
        "display": "flex",
        "flex-direction": "column",
        "gap": "12px",
        "padding": "14px 16px",
    }
    ".network-head" => {
        "display": "flex",
        "align-items": "flex-start",
        "justify-content": "space-between",
        "gap": "16px",
    }
    ".network-grid" => {
        "display": "flex",
        "flex-wrap": "wrap",
        "align-items": "flex-end",
        "gap": "10px",
    }
    ".network-field" => {
        "display": "flex",
        "flex-direction": "column",
        "gap": "5px",
        "min-width": "190px",
        "flex": "0 1 220px",
    }
    ".network-field-wide" => {
        "flex": "1 1 280px",
    }
    ".network-caption" => {
        "color": "var(--muted)",
        "font-size": "11px",
        "font-weight": "600",
        "letter-spacing": "0.02em",
    }
    ".network-select" => {
        "cursor": "pointer",
    }
    ".network-strict" => {
        "margin": "0",
        "font-size": "12px",
    }
    ".network-error" => {
        "color": "var(--danger)",
        "font-size": "12px",
    }
    ".network-status" => {
        "display": "flex",
        "align-items": "center",
        "gap": "8px",
        "padding": "8px 10px",
        "border-radius": "11px",
        "border": "1px solid var(--border)",
        "background": "var(--surface)",
        "color": "var(--text-soft)",
        "font-size": "12px",
        "line-height": "1.4",
        "overflow-wrap": "anywhere",
    }
    ".network-dot" => {
        "flex": "none",
        "width": "8px",
        "height": "8px",
        "border-radius": "50%",
        "background": "var(--muted)",
    }
    ".network-status.ok" => {
        "border-color": "color-mix(in srgb, var(--success) 35%, transparent)",
        "background": "color-mix(in srgb, var(--success) 9%, transparent)",
        "color": "var(--text)",
    }
    ".network-status.ok .network-dot" => {
        "background": "var(--success)",
        "box-shadow": "0 0 8px color-mix(in srgb, var(--success) 55%, transparent)",
    }
    ".network-status.warn" => {
        "border-color": "color-mix(in srgb, #ffcb6b 38%, transparent)",
        "background": "color-mix(in srgb, #ffcb6b 9%, transparent)",
        "color": "var(--text)",
    }
    ".network-status.warn .network-dot" => {
        "background": "#ffcb6b",
    }
    ".network-status.bad" => {
        "border-color": "color-mix(in srgb, var(--danger) 38%, transparent)",
        "background": "color-mix(in srgb, var(--danger) 9%, transparent)",
        "color": "var(--text)",
    }
    ".network-status.bad .network-dot" => {
        "background": "var(--danger)",
    }
    ".language-picker" => {
        "display": "flex",
        "flex-direction": "column",
        "gap": "12px",
        "padding": "14px 16px",
    }
    ".language-line" => {
        "display": "flex",
        "align-items": "center",
        "flex-wrap": "wrap",
        "gap": "10px",
    }
    ".language-select" => {
        "min-width": "240px",
        "max-width": "100%",
        "cursor": "pointer",
    }
    ".language-current" => {
        "color": "var(--muted)",
        "font-size": "12px",
    }
    ".ext-note" => {
        "display": "flex",
        "align-items": "center",
        "gap": "12px",
        "margin": "0 16px 10px",
        "padding": "9px 11px",
        "border-radius": "12px",
        "border": "1px solid var(--border)",
        "background": "var(--surface)",
        "color": "var(--text-soft)",
        "font-size": "11.5px",
        "line-height": "1.45",
    }
    ".ext-note .btn" => {
        "flex": "none",
    }
    ".welcome-overlay" => {
        "position": "fixed",
        "inset": "0",
        "z-index": "90",
        "display": "grid",
        "place-items": "center",
        "padding": "22px",
        "background": "var(--backdrop-grad)",
        "overflow": "auto",
    }
    ".welcome-card" => {
        "display": "flex",
        "flex-direction": "column",
        "align-items": "center",
        "width": "min(680px, 100%)",
        "max-height": "calc(100vh - 44px)",
        "overflow": "auto",
        "padding": "26px 30px 24px",
        "border-radius": "24px",
        "border": "1px solid var(--window-border)",
        "background": "var(--panel-grad)",
        "box-shadow": "var(--shadow-strong)",
        "text-align": "center",
        "animation": "welcome-pop 220ms ease",
    }
    "@keyframes welcome-pop" => [
        "from" => {
            "opacity": "0",
            "transform": "translateY(10px) scale(0.985)",
        }
        "to" => {
            "opacity": "1",
            "transform": "none",
        }
    ]
    ".welcome-hero" => {
        "position": "relative",
        "display": "grid",
        "place-items": "center",
        "width": "min(430px, 100%)",
        "height": "152px",
        "margin-bottom": "16px",
        "border-radius": "22px",
        "overflow": "hidden",
        "background": "radial-gradient(circle at 50% 42%, rgba(255, 140, 156, 0.24) 0%, transparent 64%), linear-gradient(145deg, #2c2444 0%, #1c1832 56%, #141322 100%)",
        "box-shadow": "inset 0 0 0 1px rgba(255, 255, 255, 0.1), 0 16px 40px rgba(0, 0, 0, 0.26)",
    }
    ".welcome-glow" => {
        "position": "absolute",
        "width": "300px",
        "height": "300px",
        "border-radius": "50%",
        "background": "radial-gradient( circle, color-mix(in srgb, var(--accent) 30%, transparent) 0%, color-mix(in srgb, var(--accent) 8%, transparent) 46%, transparent 72% )",
        "filter": "blur(6px)",
        "pointer-events": "none",
    }
    ".welcome-logo" => {
        "position": "relative",
        "width": "min(340px, 80%)",
        "max-height": "112px",
        "object-fit": "contain",
        "pointer-events": "none",
    }
    ".welcome-title" => {
        "margin": "0",
        "font-size": "25px",
        "font-weight": "700",
        "letter-spacing": "-0.02em",
    }
    ".welcome-lead" => {
        "margin": "8px 0 16px",
        "max-width": "540px",
        "color": "var(--text-soft)",
        "font-size": "13.5px",
        "line-height": "1.55",
    }
    ".welcome-features" => {
        "display": "grid",
        "grid-template-columns": "repeat(3, minmax(0, 1fr))",
        "gap": "10px",
        "width": "100%",
        "margin-bottom": "14px",
    }
    ".welcome-feature" => {
        "display": "flex",
        "flex-direction": "column",
        "align-items": "flex-start",
        "gap": "6px",
        "padding": "13px",
        "border-radius": "16px",
        "border": "1px solid var(--border)",
        "background": "var(--surface)",
        "text-align": "start",
    }
    ".welcome-feature-icon" => {
        "display": "grid",
        "place-items": "center",
        "width": "30px",
        "height": "30px",
        "border-radius": "10px",
        "background": "var(--accent-soft)",
        "color": "var(--accent-text)",
    }
    ".welcome-feature strong" => {
        "font-size": "12.5px",
        "font-weight": "650",
    }
    ".welcome-feature span:last-child" => {
        "color": "var(--muted)",
        "font-size": "11.5px",
        "line-height": "1.45",
    }
    ".welcome-note" => {
        "margin": "0 0 16px",
        "color": "var(--muted)",
        "font-size": "11.5px",
    }
    ".welcome-actions" => {
        "display": "flex",
        "justify-content": "center",
        "flex-wrap": "wrap",
        "gap": "9px",
    }
    "@media (max-width: 620px)" => [
        ".welcome-features, .privacy-cols" => {
            "grid-template-columns": "1fr",
        }
        ".about-hero" => {
            "flex-direction": "column",
            "align-items": "flex-start",
        }
    ]
    "@media (prefers-reduced-motion: reduce)" => [
        ".welcome-card" => {
            "animation": "none",
        }
    ]
    "[dir='rtl'] .shell.side-left .brand-row" => {
        "padding-right": "142px",
        "padding-left": "14px",
    }
    "[dir='rtl'] .shell.side-right .brand-row" => {
        "padding-right": "14px",
        "padding-left": "14px",
    }
    "[dir='rtl'] .shell.side-left .toolbar" => {
        "padding-right": "8px",
    }
    "[dir='rtl'] .shell.side-right .toolbar" => {
        "padding-right": "142px",
    }
    "[dir='rtl'] .shell:not(.side-right) .sidebar-resizer" => {
        "left": "auto",
        "right": "calc(var(--sidebar-w) - 8px)",
    }
    "[dir='rtl'] .shell.side-right .sidebar-resizer" => {
        "right": "auto",
        "left": "calc(var(--sidebar-w) - 8px)",
    }
    // Menu
    ".menu" => {
        "box-sizing": "border-box",
        "display": "flex",
        "flex-direction": "column",
        "width": "100%",
        "max-height": "calc(100vh - 100px)",
        "overflow-y": "auto",
        "padding": "6px",
        "background": "var(--sidebar)",
        "border": "1px solid var(--border)",
        "border-radius": "18px",
    }
    ".menu-head" => {
        "display": "flex",
        "align-items": "center",
        "gap": "10px",
        "padding": "6px 10px 7px",
    }
    ".menu-avatar" => {
        "width": "22px",
        "height": "22px",
        "object-fit": "contain",
        "pointer-events": "none",
    }
    ".bun[data-surface='pastel'][data-pastel='light'] .menu-avatar" => {
        "filter": "brightness(0) saturate(100%) opacity(0.82)",
    }
    ".menu-name" => {
        "font-size": "13px",
        "font-weight": "600",
        "color": "var(--text)",
    }
    ".menu-version" => {
        "margin-left": "auto",
        "font-size": "11px",
        "color": "var(--muted)",
    }
    ".menu-sep" => {
        "height": "1px",
        "margin": "5px 8px",
        "background": "var(--border)",
    }
    ".menu-item" => {
        "display": "flex",
        "flex-shrink": "0",
        "align-items": "center",
        "gap": "11px",
        "width": "100%",
        "height": "34px",
        "padding": "0 10px",
        "border-radius": "11px",
        "color": "var(--text)",
        "font-size": "13px",
        "text-align": "start",
        "outline": "none",
        "transition": "background 100ms ease",
    }
    ".menu-item:hover, .menu-item:focus-visible" => {
        "background": "var(--surface-hover)",
    }
    ".menu-icon" => {
        "display": "grid",
        "place-items": "center",
        "flex": "none",
        "width": "18px",
        "height": "18px",
        "color": "var(--text-soft)",
        "transition": "color 100ms ease",
    }
    ".menu-item:hover .menu-icon, .menu-item:focus-visible .menu-icon" => {
        "color": "var(--accent-text)",
    }
    ".menu-label" => {
        "flex": "1",
        "min-width": "0",
        "white-space": "nowrap",
        "overflow": "hidden",
        "text-overflow": "ellipsis",
    }
    ".menu-shortcut" => {
        "flex": "none",
        "font-size": "11.5px",
        "color": "var(--muted)",
        "letter-spacing": "0.01em",
        "direction": "ltr",
        "unicode-bidi": "isolate",
    }
    // Bookmarks
    ".bm-panel" => {
        "position": "relative",
        "box-sizing": "border-box",
        "width": "100%",
        "padding": "10px",
        "display": "flex",
        "flex-direction": "column",
        "gap": "8px",
        "border-radius": "18px",
        "overflow": "hidden",
        "background": "var(--sidebar)",
        "color": "var(--text)",
        "outline": "none",
    }
    ".bm-panel:focus, .bm-panel:focus-visible" => {
        "outline": "none",
    }
    ".bm-head" => {
        "display": "flex",
        "align-items": "center",
        "gap": "7px",
        "padding": "2px 2px 2px 4px",
    }
    ".bm-title" => {
        "font-size": "13px",
        "font-weight": "650",
        "letter-spacing": "-0.01em",
        "color": "var(--text)",
    }
    ".bm-count" => {
        "font-size": "11px",
        "color": "var(--muted)",
    }
    ".bm-add" => {
        "display": "grid",
        "place-items": "center",
        "width": "26px",
        "height": "26px",
        "margin-left": "auto",
        "border-radius": "11px",
        "color": "var(--text-soft)",
        "transition": "background 110ms ease, color 110ms ease",
    }
    ".bm-add:hover" => {
        "background": "var(--surface-hover)",
        "color": "var(--accent-text)",
    }
    ".bm-grid" => {
        "display": "grid",
        "grid-template-columns": "repeat(3, minmax(0, 1fr))",
        "grid-auto-rows": "102px",
        "gap": "8px 6px",
        "max-height": "326px",
        "padding": "2px",
        "overflow-y": "auto",
        "overflow-x": "hidden",
        "scrollbar-gutter": "stable",
        "overscroll-behavior": "contain",
    }
    ".bm-grid::-webkit-scrollbar" => {
        "width": "6px",
    }
    ".bm-grid::-webkit-scrollbar-track" => {
        "background": "transparent",
    }
    ".bm-grid::-webkit-scrollbar-thumb" => {
        "background": "color-mix(in srgb, var(--text) 22%, transparent)",
        "border-radius": "999px",
    }
    ".bm-grid::-webkit-scrollbar-thumb:hover" => {
        "background": "color-mix(in srgb, var(--text) 34%, transparent)",
    }
    ".bm-cell" => {
        "display": "flex",
        "min-width": "0",
        "height": "102px",
    }
    ".bm-tile" => {
        "display": "flex",
        "flex-direction": "column",
        "align-items": "center",
        "gap": "5px",
        "width": "100%",
        "height": "100%",
        "min-width": "0",
        "padding": "6px 2px 5px",
        "border-radius": "15px",
        "cursor": "pointer",
        "outline": "none",
        "scroll-margin": "4px",
        "transition": "background 110ms ease",
    }
    ".bm-tile:hover, .bm-tile:focus-visible" => {
        "background": "var(--surface-hover)",
    }
    ".bm-tile:focus-visible" => {
        "box-shadow": "inset 0 0 0 1px color-mix(in srgb, var(--accent) 55%, transparent)",
    }
    ".bm-grid.moving .bm-tile" => {
        "position": "relative",
    }
    // Include half the grid gap on each side so adjacent drop targets meet.
    ".bm-grid.moving .bm-tile::after" => {
        "content": "''",
        "position": "absolute",
        "inset": "-4px -3px",
    }
    ".bm-tile.drop-target" => {
        "outline": "2px dashed var(--accent)",
        "outline-offset": "-2px",
        "background": "var(--accent-soft)",
    }
    ".bm-icon" => {
        "display": "grid",
        "place-items": "center",
        "flex": "none",
        "width": "56px",
        "height": "56px",
        "border-radius": "19px",
        "overflow": "hidden",
        "background": "hsl(var(--tile-hue) 42% 38%)",
        "color": "#ffffff",
        "box-shadow": "inset 0 0 0 1px rgba(255, 255, 255, 0.08)",
    }
    ".bm-icon.has-icon" => {
        "padding": "7px",
        "background": "color-mix(in srgb, var(--text) 5%, transparent)",
        "box-shadow": "inset 0 0 0 1px var(--border)",
    }
    ".bm-icon img" => {
        "display": "block",
        "width": "100%",
        "height": "100%",
        "object-fit": "contain",
        "pointer-events": "none",
        "border-radius": "10px",
    }
    ".bm-letter" => {
        "font-size": "20px",
        "font-weight": "700",
        "line-height": "1",
        "user-select": "none",
    }
    ".bm-name" => {
        "display": "-webkit-box",
        "-webkit-line-clamp": "2",
        "line-clamp": "2",
        "-webkit-box-orient": "vertical",
        "overflow": "hidden",
        "width": "100%",
        "color": "var(--text)",
        "font-size": "11px",
        "line-height": "1.25",
        "text-align": "center",
        "overflow-wrap": "anywhere",
    }
    ".bm-rename" => {
        "width": "100%",
        "height": "23px",
        "padding": "0 4px",
        "border-radius": "9px",
        "border": "1px solid color-mix(in srgb, var(--accent) 60%, transparent)",
        "background": "var(--surface)",
        "color": "var(--text)",
        "font": "inherit",
        "font-size": "11px",
        "text-align": "center",
        "outline": "none",
    }
    ".bm-empty" => {
        "display": "flex",
        "flex-direction": "column",
        "align-items": "center",
        "gap": "6px",
        "padding": "24px 12px 20px",
        "color": "var(--muted)",
        "font-size": "11.5px",
        "text-align": "center",
    }
    ".bm-empty svg" => {
        "color": "color-mix(in srgb, var(--accent) 75%, var(--muted))",
    }
    ".bm-empty p" => {
        "margin": "0",
        "color": "var(--text)",
        "font-size": "13px",
        "font-weight": "600",
    }
    ".bm-empty span" => {
        "max-width": "230px",
        "line-height": "1.4",
    }
    ".bm-context" => {
        "position": "absolute",
        "z-index": "20",
        "display": "flex",
        "flex-direction": "column",
        "gap": "2px",
        "min-width": "124px",
        "padding": "4px",
        "border-radius": "13px",
        "border": "1px solid var(--border)",
        "background": "var(--sidebar)",
        "box-shadow": "0 12px 34px rgba(0, 0, 0, 0.48)",
    }
    ".bm-context-item" => {
        "padding": "6px 9px",
        "border-radius": "10px",
        "color": "var(--text)",
        "font-size": "12.5px",
        "text-align": "start",
        "transition": "background 100ms ease, color 100ms ease",
    }
    ".bm-context-item:hover, .bm-context-item:focus-visible" => {
        "background": "var(--surface-hover)",
        "outline": "none",
    }
    ".bm-context-item.danger:hover" => {
        "background": "color-mix(in srgb, var(--danger) 18%, transparent)",
        "color": "var(--danger)",
    }
    // Find
    ".findbar" => {
        "box-sizing": "border-box",
        "display": "flex",
        "align-items": "center",
        "gap": "4px",
        "width": "100%",
        "height": "100%",
        "padding": "0 7px 0 12px",
        "background": "var(--sidebar)",
        "border": "1px solid var(--border-strong)",
        "border-radius": "18px",
    }
    ".find-icon" => {
        "display": "grid",
        "place-items": "center",
        "flex": "none",
        "color": "var(--muted)",
    }
    ".find-input" => {
        "flex": "1",
        "min-width": "0",
        "height": "100%",
        "padding": "0 6px",
        "border": "none",
        "background": "transparent",
        "color": "var(--text)",
        "font-family": "inherit",
        "font-size": "13px",
        "outline": "none",
    }
    ".find-input::placeholder" => {
        "color": "var(--muted)",
    }
    ".find-input::selection" => {
        "background": "color-mix(in srgb, var(--accent) 45%, transparent)",
    }
    ".find-count" => {
        "flex": "none",
        "padding": "0 4px",
        "color": "var(--muted)",
        "font-size": "11.5px",
        "font-variant-numeric": "tabular-nums",
        "white-space": "nowrap",
    }
    ".find-count.none" => {
        "color": "var(--danger)",
    }
    ".find-btn" => {
        "display": "grid",
        "place-items": "center",
        "flex": "none",
        "width": "28px",
        "height": "28px",
        "border-radius": "11px",
        "color": "var(--muted)",
        "transition": "background 110ms ease, color 110ms ease",
    }
    ".find-btn.text" => {
        "width": "30px",
        "font-size": "12px",
        "font-weight": "650",
        "letter-spacing": "0.01em",
    }
    ".find-btn:hover" => {
        "background": "var(--surface-hover)",
        "color": "var(--text)",
    }
    ".find-btn.on" => {
        "background": "var(--accent-soft)",
        "color": "var(--accent-text)",
    }
    ".find-btn:focus-visible" => {
        "outline": "2px solid color-mix(in srgb, var(--accent) 70%, transparent)",
        "outline-offset": "-2px",
    }
};
