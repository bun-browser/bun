//! Typed messages exchanged between the Svelte UI (running in the UI browser)
//! and the Rust shell.
//!
//! Both directions are JSON over `CefMessageRouter`:
//! * UI -> shell: [`UiCommand`], serialised with a `"type"` tag in camelCase.
//! * shell -> UI: [`ShellEvent`], serialised the same way.
//!
//! Keeping the protocol in its own crate lets the UI contract be tested and
//! documented without pulling in CEF.

use serde::{Deserialize, Serialize};

/// Stable identifier of a tab, assigned by the shell.
pub type TabId = u32;

/// Operations the UI can ask the shell to perform.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum UiCommand {
    /// Load a URL (or search query) in the active tab.
    Navigate { url: String },
    /// Open a new tab, optionally with a URL.
    NewTab { url: Option<String> },
    /// Close a tab.
    CloseTab { tab_id: TabId },
    /// Make a tab active.
    ActivateTab { tab_id: TabId },
    /// History navigation for the active tab.
    Back,
    Forward,
    Reload,
    Stop,
    /// Title-bar drag / window buttons for the frameless window.
    WindowControl { action: WindowAction },
}

/// Window-level actions triggered from the custom title bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WindowAction {
    Minimize,
    MaximizeToggle,
    Close,
}

/// Events pushed by the shell to keep the UI in sync.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ShellEvent {
    /// Full tab list snapshot after any structural change.
    TabsChanged { tabs: Vec<TabInfo>, active: Option<TabId> },
    /// Navigation state of the active tab changed.
    ActiveTabChanged {
        tab_id: TabId,
        url: String,
        title: String,
        can_go_back: bool,
        can_go_forward: bool,
        loading: bool,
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
    fn commands_round_trip() {
        let samples = [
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
            UiCommand::WindowControl {
                action: WindowAction::MaximizeToggle,
            },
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
            }],
            active: Some(1),
        };
        let json = serde_json::to_string(&ev).unwrap();
        let back: ShellEvent = serde_json::from_str(&json).unwrap();
        assert_eq!(ev, back);
    }
}
