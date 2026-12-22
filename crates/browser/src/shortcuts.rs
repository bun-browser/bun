//! The trusted shell and OS key handlers use the same commands. A page
//! cannot synthesize a browser shortcut via a DOM event or IPC message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shortcut {
    NewTab,
    CloseTab,
    NewWindow,
    Address,
    Reload,
    Cycle(i8),
    Index(usize),
    Back,
    Forward,
    History,
    Downloads,
    Bookmarks,
    Bookmark,
    Settings,
    Find,
    FindNext(bool),
    Picker,
    Fullscreen,
    Escape,
    Print,
    Zoom(i8),
    Reopen,
    Menu,
}

impl Shortcut {
    pub fn from_key(key: &str, ctrl: bool, shift: bool, alt: bool) -> Option<Self> {
        use Shortcut::*;
        let key = key
            .strip_prefix("Key")
            .or_else(|| key.strip_prefix("Digit"))
            .unwrap_or(key);
        Some(match (key, ctrl, shift, alt) {
            ("T", true, false, false) => NewTab,
            ("T", true, true, false) => Reopen,
            ("W", true, false, false) => CloseTab,
            ("N", true, false, false) => NewWindow,
            ("L", true, false, false) => Address,
            ("R", true, _, false) | ("F5", false, _, false) => Reload,
            ("Tab", true, false, false) => Cycle(1),
            ("Tab", true, true, false) => Cycle(-1),
            ("ArrowLeft", false, false, true) => Back,
            ("ArrowRight", false, false, true) => Forward,
            ("H", true, false, false) => History,
            ("J", true, false, false) => Downloads,
            ("B", true, false, false) => Bookmarks,
            ("D", true, false, false) => Bookmark,
            ("Comma" | ",", true, false, false) => Settings,
            ("F", true, false, false) => Find,
            ("F3", false, _, false) => FindNext(!shift),
            ("E", true, true, false) => Picker,
            ("F11", false, false, false) => Fullscreen,
            ("Escape", false, false, false) => Escape,
            ("P", true, false, false) => Print,
            ("Equal" | "+" | "=" | "NumpadAdd", true, _, false) => Zoom(1),
            ("Minus" | "-" | "NumpadSubtract", true, _, false) => Zoom(-1),
            ("0", true, false, false) => Zoom(0),
            ("F10", false, false, false) => Menu,
            (digit, true, false, false) if matches!(digit.as_bytes(), [b'1'..=b'9']) => {
                Index((digit.as_bytes()[0] - b'1') as usize)
            }
            _ => return None,
        })
    }
}

pub const KEYBOARD: &[(&str, &str)] = &[
    ("New tab", "Ctrl T"),
    ("Close tab", "Ctrl W"),
    ("New window", "Ctrl N"),
    ("Focus address field", "Ctrl L"),
    ("Reload page", "Ctrl R"),
    ("Reload page (alternate)", "F5"),
    ("Next / previous tab", "Ctrl Tab"),
    ("Switch to tab 1–9", "Ctrl 1…9"),
    ("Back", "Alt ←"),
    ("Forward", "Alt →"),
    ("History", "Ctrl H"),
    ("Downloads", "Ctrl J"),
    ("Bookmarks", "Ctrl B"),
    ("Open settings", "Ctrl ,"),
    ("Find in page", "Ctrl F"),
    ("Find next match", "F3"),
    ("Find previous match", "Shift F3"),
    ("Block element", "Ctrl Shift E"),
    ("Fullscreen", "F11"),
    ("Close panel / leave address field", "Esc"),
    ("Exit", "Alt F4"),
    ("Print", "Ctrl P"),
    ("Zoom", "Ctrl + / − / 0"),
    ("Bookmark this page", "Ctrl D"),
    ("Menu", "F10"),
    ("Reopen closed tab", "Ctrl Shift T"),
];
