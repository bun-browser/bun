//! Typed messages exchanged between the Svelte UI (running in the UI browser)
//! and the Rust shell.
//!
//! * UI -> shell: [`UiCommand`], sent as JSON over `window.cefQuery`.
//! * shell -> UI: [`ShellEvent`], pushed with `window.__bamEmit(event)` via
//!   `Frame::execute_java_script`.
//!
//! Both are serialised with a `"type"` tag in camelCase, so the TypeScript
//! types in `ui/src/lib/bridge.ts` mirror these enums one-to-one.

use serde::{Deserialize, Serialize};

/// Layout preferences shared with the UI (defined in `bam-core` together
/// with their persistence).
pub use bam_core::settings::{SidebarSide, UiState};

/// Stable identifier of a tab, assigned by the shell.
pub type TabId = u32;

/// Anchor rectangle of the "⋮" button in CSS pixels relative to the UI page;
/// the shell positions the menu popup window next to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MenuAnchor {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// Actions selectable in the "⋮" menu popup.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MenuAction {
    NewTab,
    Settings,
    Widgets,
    About,
    Exit,
}

/// Operations the UI can ask the shell to perform.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum UiCommand {
    /// Ask the shell to push a fresh tab snapshot (sent once by the UI after
    /// it has loaded).
    Sync,
    /// Load a URL (or search query) in the active tab.
    Navigate { url: String },
    /// Open a new tab, optionally navigating it to a URL.
    NewTab { url: Option<String> },
    /// Close a tab.
    ///
    /// Note: `rename_all` on the enum renames variant names only, not fields,
    /// hence the explicit camelCase field renames (the TS bridge sends
    /// `tabId`).
    CloseTab {
        #[serde(rename = "tabId")]
        tab_id: TabId,
    },
    /// Make a tab active.
    ActivateTab {
        #[serde(rename = "tabId")]
        tab_id: TabId,
    },
    /// History navigation for the active tab.
    Back,
    Forward,
    Reload,
    Stop,
    /// Pause/resume the ad & tracker shield for the active tab's site
    /// (persisted in the profile settings; the tab is reloaded).
    ToggleShield,
    /// Master switch for the shield (all sites).
    SetShieldEnabled { enabled: bool },
    /// Apply new layout preferences (clamped by the shell and persisted).
    UpdateUi { ui: UiState },
    /// Hide (`true`) the active content browser while an in-UI panel (Widgets /
    /// Customize) covers the viewport, or bring it back (`false`).
    SetOverlay { visible: bool },
    /// Frameless-window controls.
    WindowControl { action: WindowAction },
    /// Open the "⋮" menu popup next to `anchor`, or close it if it is open.
    ToggleMenu { anchor: MenuAnchor },
    /// Close the menu popup (sent by the menu page itself, e.g. on Esc).
    CloseMenu,
    /// An item chosen in the menu popup (sent by the menu page).
    MenuAction { action: MenuAction },
    /// The menu page reports its content height (CSS px) so the shell can
    /// shrink/grow the popup window to fit.
    ResizeMenu { height: i32 },
}

/// Window-level actions triggered from the custom title bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WindowAction {
    Minimize,
    MaximizeToggle,
    Close,
    /// The user started dragging a drag-region; the shell enters the native
    /// window-move loop.
    DragStart,
}

/// Events pushed by the shell to keep the UI in sync.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ShellEvent {
    /// Full tab list snapshot after any change (tabs, titles, URLs, loading).
    TabsChanged { tabs: Vec<TabInfo>, active: Option<TabId> },
    /// Layout preferences (authoritative, clamped) and the shield master switch.
    UiChanged {
        ui: UiState,
        #[serde(rename = "adblockEnabled")]
        adblock_enabled: bool,
    },
}

/// UI-facing description of a single tab.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TabInfo {
    pub id: TabId,
    pub title: String,
    pub url: String,
    pub loading: bool,
    /// Restored from a previous session (or unloaded to save memory) and not
    /// loaded yet: the browser is created on first activation.
    pub suspended: bool,
    /// Requests blocked on this tab's current page by the shield.
    pub blocked: u32,
    /// Whether the shield is active for this tab's site (false = paused).
    pub shield_enabled: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ui_commands_use_type_tag() {
        let json = serde_json::to_string(&UiCommand::Navigate {
            url: "https://example.com".into(),
        })
        .unwrap();
        assert_eq!(json, r#"{"type":"navigate","url":"https://example.com"}"#);
    }

    #[test]
    fn tab_commands_use_camel_case_fields() {
        assert_eq!(
            serde_json::to_string(&UiCommand::ActivateTab { tab_id: 3 }).unwrap(),
            r#"{"type":"activateTab","tabId":3}"#
        );
        assert_eq!(
            serde_json::to_string(&UiCommand::CloseTab { tab_id: 4 }).unwrap(),
            r#"{"type":"closeTab","tabId":4}"#
        );
        let parsed: UiCommand =
            serde_json::from_str(r#"{"type":"activateTab","tabId":9}"#).unwrap();
        assert_eq!(parsed, UiCommand::ActivateTab { tab_id: 9 });
    }

    #[test]
    fn ui_commands_and_events_use_camel_case() {
        assert_eq!(
            serde_json::to_string(&UiCommand::SetOverlay { visible: true }).unwrap(),
            r#"{"type":"setOverlay","visible":true}"#
        );
        assert_eq!(
            serde_json::to_string(&UiCommand::SetShieldEnabled { enabled: true }).unwrap(),
            r#"{"type":"setShieldEnabled","enabled":true}"#
        );
        let update = UiCommand::UpdateUi { ui: UiState::default() };
        let json = serde_json::to_string(&update).unwrap();
        assert!(json.contains("\"type\":\"updateUi\""), "{json}");
        // Default layout: classic tab strip on top.
        assert!(json.contains("\"sidebarSide\":\"top\""), "{json}");
        assert!(json.contains("\"sidebarWidth\":256"), "{json}");
        assert!(json.contains("\"sidebarShieldWidget\":false"), "{json}");
        assert!(json.contains("\"showNewTabButton\":true"), "{json}");
        assert!(json.contains("\"alwaysShowTabClose\":false"), "{json}");
        assert_eq!(serde_json::from_str::<UiCommand>(&json).unwrap(), update);

        let ev = ShellEvent::UiChanged {
            ui: UiState::default(),
            adblock_enabled: true,
        };
        let json = serde_json::to_string(&ev).unwrap();
        assert!(json.starts_with(r#"{"type":"uiChanged""#), "{json}");
        assert!(json.contains("\"adblockEnabled\":true"), "{json}");
        assert_eq!(serde_json::from_str::<ShellEvent>(&json).unwrap(), ev);
    }

    #[test]
    fn menu_commands_use_camel_case() {
        assert_eq!(
            serde_json::to_string(&UiCommand::ToggleMenu {
                anchor: MenuAnchor { x: 10, y: 20, width: 30, height: 40 },
            })
            .unwrap(),
            r#"{"type":"toggleMenu","anchor":{"x":10,"y":20,"width":30,"height":40}}"#
        );
        assert_eq!(
            serde_json::to_string(&UiCommand::MenuAction { action: MenuAction::NewTab }).unwrap(),
            r#"{"type":"menuAction","action":"newTab"}"#
        );
        assert_eq!(
            serde_json::to_string(&UiCommand::MenuAction { action: MenuAction::Exit }).unwrap(),
            r#"{"type":"menuAction","action":"exit"}"#
        );
        assert_eq!(
            serde_json::to_string(&UiCommand::CloseMenu).unwrap(),
            r#"{"type":"closeMenu"}"#
        );
        assert_eq!(
            serde_json::to_string(&UiCommand::ResizeMenu { height: 200 }).unwrap(),
            r#"{"type":"resizeMenu","height":200}"#
        );
    }

    #[test]
    fn shield_command_is_plain_camel_case() {
        assert_eq!(
            serde_json::to_string(&UiCommand::ToggleShield).unwrap(),
            r#"{"type":"toggleShield"}"#
        );
    }

    #[test]
    fn window_actions_are_camel_case() {
        let json = serde_json::to_string(&UiCommand::WindowControl {
            action: WindowAction::MaximizeToggle,
        })
        .unwrap();
        assert_eq!(json, r#"{"type":"windowControl","action":"maximizeToggle"}"#);
    }

    #[test]
    fn commands_round_trip() {
        let samples = [
            UiCommand::Sync,
            UiCommand::NewTab {
                url: Some("https://example.com".into()),
            },
            UiCommand::NewTab { url: None },
            UiCommand::CloseTab { tab_id: 7 },
            UiCommand::ActivateTab { tab_id: 7 },
            UiCommand::Back,
            UiCommand::Forward,
            UiCommand::Reload,
            UiCommand::Stop,
            UiCommand::ToggleShield,
            UiCommand::SetShieldEnabled { enabled: false },
            UiCommand::SetOverlay { visible: true },
            UiCommand::UpdateUi {
                ui: UiState {
                    sidebar_side: SidebarSide::Right,
                    sidebar_width: 300,
                    toolbar_height: 48,
                    tab_height: 34,
                    sidebar_shield_widget: true,
                    show_new_tab_button: false,
                    always_show_tab_close: true,
                },
            },
            UiCommand::WindowControl {
                action: WindowAction::DragStart,
            },
            UiCommand::WindowControl {
                action: WindowAction::Minimize,
            },
            UiCommand::WindowControl {
                action: WindowAction::Close,
            },
            UiCommand::ToggleMenu {
                anchor: MenuAnchor {
                    x: 1204,
                    y: 4,
                    width: 30,
                    height: 30,
                },
            },
            UiCommand::CloseMenu,
            UiCommand::MenuAction {
                action: MenuAction::NewTab,
            },
            UiCommand::MenuAction {
                action: MenuAction::Settings,
            },
            UiCommand::MenuAction {
                action: MenuAction::Widgets,
            },
            UiCommand::MenuAction {
                action: MenuAction::About,
            },
            UiCommand::MenuAction {
                action: MenuAction::Exit,
            },
            UiCommand::ResizeMenu { height: 248 },
        ];
        for cmd in samples {
            let json = serde_json::to_string(&cmd).unwrap();
            let back: UiCommand = serde_json::from_str(&json).unwrap();
            assert_eq!(cmd, back);
        }
    }

    #[test]
    fn shell_events_round_trip() {
        let ev = ShellEvent::TabsChanged {
            tabs: vec![TabInfo {
                id: 1,
                title: "Example".into(),
                url: "https://example.com/".into(),
                loading: false,
                suspended: false,
                blocked: 3,
                shield_enabled: true,
            }],
            active: Some(1),
        };
        let json = serde_json::to_string(&ev).unwrap();
        assert!(json.starts_with(r#"{"type":"tabsChanged","#), "{json}");
        let back: ShellEvent = serde_json::from_str(&json).unwrap();
        assert_eq!(ev, back);
    }

    #[test]
    fn unknown_commands_are_rejected() {
        assert!(serde_json::from_str::<UiCommand>(r#"{"type":"rm -rf"}"#).is_err());
        assert!(serde_json::from_str::<UiCommand>("not json").is_err());
    }
}
