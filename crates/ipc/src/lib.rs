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
pub use bam_core::settings::{
    DohProvider, NetworkSettings, SearchEngine, SidebarSide, UiState,
};

/// Live status of Bam's local DNS / proxy router, shown in Privacy settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct NetworkStatus {
    /// `doh` (DoH working), `fallback` (system DNS fallback was used),
    /// `system` (DoH disabled) or `error`.
    pub mode: String,
    /// Active DoH provider id (`quad9`, `cloudflare`, `google`, `custom`).
    pub provider: String,
    /// Last error / fallback detail (empty when healthy).
    pub detail: String,
    /// Total successful DoH lookups since start.
    pub queries: u64,
    /// Number of system-DNS fallbacks since start.
    pub fallbacks: u64,
    /// Tor helper state: `off`, `starting`, `ready` or `error`.
    pub tor_state: String,
    /// Tor bootstrap progress 0..=100.
    pub tor_progress: u8,
    /// Tor error / status detail (empty when healthy).
    pub tor_detail: String,
}

/// State of the in-browser updater.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct UpdateStatus {
    /// `idle`, `checking`, `uptodate`, `available`, `downloading`, `ready`,
    /// `installing` or `error`.
    pub state: String,
    /// Current application version.
    pub current_version: String,
    /// Latest version advertised by the feed (empty when unknown).
    pub latest_version: String,
    /// Release notes from the manifest.
    pub notes: String,
    /// Download progress 0..=100.
    pub progress: u8,
    /// Human-readable error (empty when none).
    pub error: String,
}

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
    NewWindow,
    History,
    Downloads,
    Extensions,
    Settings,
    Help,
    Widgets,
    About,
    Exit,
}

/// A saved bookmark shown in the bookmarks window and the toolbar star state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BookmarkInfo {
    pub id: u64,
    pub title: String,
    pub url: String,
    pub created_at: i64,
    /// Locally cached site icon as a `data:` URL.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
}

/// One visit in the History page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryEntryInfo {
    pub url: String,
    pub title: String,
    pub visited_at: i64,
}

/// One download in the Downloads page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadInfo {
    pub id: u64,
    pub url: String,
    pub filename: String,
    pub path: String,
    pub total_bytes: i64,
    pub received_bytes: i64,
    pub percent: i32,
    /// `"progress"` | `"paused"` | `"completed"` | `"cancelled"` | `"interrupted"`
    pub state: String,
    pub started_at: i64,
    pub finished_at: Option<i64>,
}

/// One installed Bam extension (shown in the toolbar and on the Extensions
/// page).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtensionInfo {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub enabled: bool,
    /// `"store"` | `"unpacked"` | `"file"`
    pub source: String,
    /// Optional icon as a `data:` URL.
    pub icon: Option<String>,
    pub popup: bool,
    pub background: bool,
    pub badge: String,
    pub permissions: Vec<String>,
    pub errors: Vec<String>,
}

/// Confirmation prompt shown before installing an extension.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtensionInstallPrompt {
    /// Empty id means an error message (bad extension / archive).
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub icon: Option<String>,
    pub permissions: Vec<String>,
    pub hosts: Vec<String>,
}

/// One bundled filter list in the Shield settings UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShieldListInfo {
    pub file: String,
    pub title: String,
    pub hint: String,
    pub enabled: bool,
}

/// One custom remote filter list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomListInfo {
    pub url: String,
    pub enabled: bool,
}

/// Shield filter configuration pushed to the UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShieldConfig {
    pub lists: Vec<ShieldListInfo>,
    pub custom_filters: String,
    pub custom_lists: Vec<CustomListInfo>,
}

/// Active split view of a window: the active tab fills the left pane and
/// `second` fills the right pane; `ratio` is the left pane's percentage of the
/// content width (15..=85, clamped by the shell).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SplitInfo {
    pub second: TabId,
    pub ratio: u8,
}

/// Which half of a tab another tab was dropped on when creating a split.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SplitSide {
    Left,
    Right,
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
    /// Privacy protections: block third-party cookies and send opt-out
    /// headers (DNT + Sec-GPC). Both are persisted in `settings.json`.
    SetPrivacy {
        #[serde(rename = "thirdPartyCookies")]
        third_party_cookies: bool,
        #[serde(rename = "sendDnt")]
        send_dnt: bool,
    },
    /// Apply new layout preferences (clamped by the shell and persisted).
    UpdateUi { ui: UiState },
    /// Choose the omnibox search engine (persisted in `settings.json`).
    SetSearchEngine { engine: SearchEngine },
    /// Choose the UI/documentation language (`system` or a locale code;
    /// persisted in `settings.json`).
    SetLanguage { language: String },
    /// Update DNS-over-HTTPS / network privacy preferences (persisted in
    /// `settings.json` and applied to the local resolver immediately).
    SetNetwork { network: NetworkSettings },
    /// Ask the shell to re-emit the current network / Tor status (used while
    /// Tor is bootstrapping).
    RequestNetworkStatus,
    /// Check the update feed for a newer Bam version.
    CheckForUpdates,
    /// Download and install the update found by `CheckForUpdates`.
    InstallUpdate,
    /// Open the active profile folder in the system file manager.
    OpenProfileFolder,
    /// Open the profile logs folder in the system file manager.
    OpenLogsFolder,
    /// Open the bundled third-party licenses file (LICENSES.txt).
    OpenLicenses,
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
    /// Open the bookmarks popup next to `anchor` (bottom-left corner button),
    /// or close it if it is open.
    ToggleBookmarksPanel { anchor: MenuAnchor },
    /// Close the bookmarks popup (sent by the popup page itself, e.g. on Esc).
    CloseBookmarksPanel,
    /// The bookmarks popup reports its content height (CSS px).
    ResizeBookmarksPanel { height: i32 },
    /// Ask the shell to push the current bookmark list (`BookmarksChanged`).
    RequestBookmarks,
    /// Pick a destination for the light settings key (native Save dialog) and
    /// write it. The result arrives as `TransferStatus`.
    PickExportKey,
    /// Pick a `.bam` key (native Open dialog) and emit `TransferPreview`.
    PickImportKey,
    /// Apply the key shown in the last `TransferPreview`.
    ApplyKey {
        #[serde(rename = "applySettings")]
        apply_settings: bool,
        #[serde(rename = "openTabs")]
        open_tabs: bool,
        #[serde(rename = "replaceTabs")]
        replace_tabs: bool,
        #[serde(rename = "applyBookmarks", default)]
        apply_bookmarks: bool,
    },
    /// Forget the previewed key / snapshot.
    CancelTransfer,
    /// Pick a destination for a full snapshot (native Save dialog) and start
    /// exporting. The window closes; the archive is written after CEF shut
    /// down and the app relaunches, reporting through `TransferStatus`.
    PickExportSnapshot { password: Option<String> },
    /// Pick a `.bam` snapshot (native Open dialog) and emit `TransferPreview`
    /// (`needsPassword` tells the UI whether to ask for the password first).
    PickImportSnapshot,
    /// Try to decrypt the picked snapshot with `password`.
    DecryptSnapshot { password: String },
    /// Import the decrypted snapshot: the window closes, the profile is
    /// backed up and replaced, and the app relaunches.
    ConfirmImportSnapshot,
    /// Dismiss the last persisted transfer status banner.
    ClearTransferStatus,
    /// Bookmark the active page (or remove it from bookmarks).
    ToggleBookmark,
    RemoveBookmark { id: u64 },
    RenameBookmark { id: u64, title: String },
    /// Ask the shell to push the current history list (`HistoryChanged`).
    RequestHistory,
    RemoveHistoryEntry {
        url: String,
        #[serde(rename = "visitedAt")]
        visited_at: i64,
    },
    ClearHistory,
    /// "Always ask where to save downloads" toggle.
    SetDownloadsAsk { ask: bool },
    PauseDownload { id: u64 },
    ResumeDownload { id: u64 },
    CancelDownload { id: u64 },
    RetryDownload { id: u64 },
    OpenDownload { id: u64 },
    ShowDownloadInFolder { id: u64 },
    RemoveDownload { id: u64 },
    ClearFinishedDownloads,
    /// Find `text` in the active page (sent by the find bar popup).
    Find {
        text: String,
        forward: bool,
        #[serde(default, rename = "matchCase")]
        match_case: bool,
        #[serde(rename = "findNext")]
        find_next: bool,
    },
    /// Close the find bar and clear the search highlights.
    CloseFind,
    /// Open a new browser window with a fresh new-tab page.
    NewWindow,
    /// Split the window into two panes: `tab_id` was dropped on the `side`
    /// half of `target_tab_id`. Side `right` keeps the target on the left;
    /// side `left` puts the dragged tab on the left.
    SplitTab {
        #[serde(rename = "tabId")]
        tab_id: TabId,
        #[serde(rename = "targetTabId")]
        target_tab_id: TabId,
        side: SplitSide,
    },
    /// Remove one tab from the split (the other tab keeps the whole viewport).
    UnsplitTab {
        #[serde(rename = "tabId")]
        tab_id: TabId,
    },
    /// Drag the split separator: left pane percentage (clamped to 15..=85).
    SetSplitRatio { ratio: u8 },
    /// Close the right pane; the active tab keeps the whole viewport.
    Unsplit,
    /// Reorder a tab in the strip: insert it at `index` among the other tabs.
    MoveTab {
        #[serde(rename = "tabId")]
        tab_id: TabId,
        index: usize,
    },
    /// Ask the shell to push the current Shield configuration.
    RequestShieldConfig,
    /// Switch bundled filter lists on/off (`disabled` = file names).
    SetShieldLists { disabled: Vec<String> },
    /// Replace the user's own filter rules ("My filters").
    SetCustomFilters { filters: String },
    /// Replace the custom remote filter lists (downloads enabled ones).
    SetCustomLists { lists: Vec<CustomListInfo> },
    /// Re-download all enabled custom filter lists.
    RefreshCustomLists,
    /// Start the interactive "block element" picker on the active page; the
    /// picked element becomes a cosmetic rule in "My filters".
    StartElementPicker,
    /// Ask the shell to push the installed extensions list.
    RequestExtensions,
    SetExtensionEnabled { id: String, enabled: bool },
    RemoveExtension { id: String },
    ReloadExtension { id: String },
    /// Pick an unpacked extension folder (native folder dialog) and install it.
    LoadUnpackedExtension,
    /// Pick a local `.crx` / `.zip` extension file and prepare installation.
    InstallExtensionFile,
    /// Confirm the pending installation (after the permission prompt).
    ConfirmExtensionInstall { id: String },
    CancelExtensionInstall { id: String },
    /// Open the extension's action popup next to `anchor` (CSS px relative to
    /// the UI page).
    OpenExtensionPopup {
        #[serde(rename = "extId")]
        ext_id: String,
        anchor: MenuAnchor,
    },
    CloseExtensionPopup,
    ResizeExtensionPopup { width: i32, height: i32 },
}

/// Counts shown in the transfer preview.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct TransferCounts {
    pub tabs: usize,
    pub paused_sites: usize,
    pub cookies: usize,
    pub storage_files: usize,
    pub history: bool,
}

/// Preview of a picked `.bam` file, shown in Settings → Transfer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferPreview {
    /// `"key"` or `"snapshot"`.
    pub kind: String,
    pub file_name: String,
    pub path: String,
    pub created_at: i64,
    pub app_version: String,
    pub encrypted: bool,
    pub needs_password: bool,
    pub contents: Vec<String>,
    pub counts: TransferCounts,
    pub tab_titles: Vec<String>,
    /// Layout of the imported settings (`top`/`left`/`right`), or `""`.
    pub layout: String,
}

/// Result of a transfer operation (also persisted for the next launch).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferStatus {
    pub ok: bool,
    pub message: String,
    pub path: Option<String>,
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
    /// Full tab list snapshot after any change (tabs, titles, URLs, loading)
    /// plus the window's split view, if one is open.
    TabsChanged {
        tabs: Vec<TabInfo>,
        active: Option<TabId>,
        split: Option<SplitInfo>,
    },
    /// Layout preferences (authoritative, clamped), the shield master switch
    /// and the omnibox search engine.
    UiChanged {
        ui: UiState,
        #[serde(rename = "adblockEnabled")]
        adblock_enabled: bool,
        #[serde(rename = "searchEngine")]
        search_engine: SearchEngine,
        #[serde(rename = "downloadsAsk")]
        downloads_ask: bool,
        #[serde(rename = "thirdPartyCookies")]
        third_party_cookies: bool,
        #[serde(rename = "sendDnt")]
        send_dnt: bool,
        /// Language preference: `system` or a supported locale code.
        language: String,
        /// True in `--ephemeral` / `--private` sessions.
        ephemeral: bool,
    },
    /// The bookmark list changed (toggle / rename / delete / sync).
    BookmarksChanged { bookmarks: Vec<BookmarkInfo> },
    /// The newest history entries (newest first) were requested or changed.
    HistoryChanged { entries: Vec<HistoryEntryInfo> },
    /// The download list or one of its items changed.
    DownloadsChanged { downloads: Vec<DownloadInfo> },
    /// Shield filter configuration (lists, custom filters, custom lists).
    ShieldConfigChanged { config: ShieldConfig },
    /// The installed extensions list changed.
    ExtensionsChanged { extensions: Vec<ExtensionInfo> },
    /// Ask the user to confirm installing an extension.
    ExtensionInstallPrompt { prompt: ExtensionInstallPrompt },
    /// Current network / DoH settings and live router status.
    NetworkChanged {
        network: NetworkSettings,
        status: NetworkStatus,
    },
    /// Progress / result of the in-browser updater.
    UpdateStatus { status: UpdateStatus },
    /// A `.bam` file was picked and parsed; show its preview / password prompt.
    TransferPreview { preview: TransferPreview },
    /// Result of a transfer operation (export/import success or an error).
    TransferStatus { status: TransferStatus },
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
        assert!(json.contains("\"newTabButtonBottom\":false"), "{json}");
        assert!(json.contains("\"alwaysShowTabClose\":false"), "{json}");
        assert!(json.contains("\"showSupportButton\":true"), "{json}");
        assert!(json.contains("\"accentColor\":\"#9db8ff\""), "{json}");
        assert!(json.contains("\"surfaceStyle\":\"matte\""), "{json}");
        assert!(json.contains("\"pastelMode\":\"light\""), "{json}");
        assert_eq!(serde_json::from_str::<UiCommand>(&json).unwrap(), update);

        assert_eq!(
            serde_json::to_string(&UiCommand::SetPrivacy {
                third_party_cookies: true,
                send_dnt: false,
            })
            .unwrap(),
            r#"{"type":"setPrivacy","thirdPartyCookies":true,"sendDnt":false}"#
        );
        let ev = ShellEvent::UiChanged {
            ui: UiState::default(),
            adblock_enabled: true,
            search_engine: SearchEngine::DuckDuckGo,
            downloads_ask: true,
            third_party_cookies: true,
            send_dnt: false,
            language: "ru".into(),
            ephemeral: false,
        };
        let json = serde_json::to_string(&ev).unwrap();
        assert!(json.starts_with(r#"{"type":"uiChanged""#), "{json}");
        assert!(json.contains("\"adblockEnabled\":true"), "{json}");
        assert!(json.contains("\"searchEngine\":\"duckDuckGo\""), "{json}");
        assert!(json.contains("\"downloadsAsk\":true"), "{json}");
        assert!(json.contains("\"thirdPartyCookies\":true"), "{json}");
        assert!(json.contains("\"sendDnt\":false"), "{json}");
        assert!(json.contains("\"language\":\"ru\""), "{json}");
        assert!(json.contains("\"ephemeral\":false"), "{json}");
        assert_eq!(serde_json::from_str::<ShellEvent>(&json).unwrap(), ev);

        let bookmarks = ShellEvent::BookmarksChanged {
            bookmarks: vec![BookmarkInfo {
                id: 3,
                title: "Example".into(),
                url: "https://example.org/".into(),
                created_at: 11,
                icon: None,
            }],
        };
        let json = serde_json::to_string(&bookmarks).unwrap();
        assert_eq!(
            json,
            r#"{"type":"bookmarksChanged","bookmarks":[{"id":3,"title":"Example","url":"https://example.org/","createdAt":11}]}"#
        );
        let with_icon = ShellEvent::BookmarksChanged {
            bookmarks: vec![BookmarkInfo {
                id: 4,
                title: "Icon".into(),
                url: "https://icon.example/".into(),
                created_at: 12,
                icon: Some("data:image/png;base64,AA".into()),
            }],
        };
        let json = serde_json::to_string(&with_icon).unwrap();
        assert!(json.contains("\"icon\":\"data:image/png;base64,AA\""), "{json}");
        assert_eq!(serde_json::from_str::<ShellEvent>(&json).unwrap(), with_icon);
        let history = ShellEvent::HistoryChanged {
            entries: vec![HistoryEntryInfo {
                url: "https://example.org/".into(),
                title: "Example".into(),
                visited_at: 12,
            }],
        };
        let json = serde_json::to_string(&history).unwrap();
        assert!(json.contains("\"type\":\"historyChanged\"") && json.contains("\"visitedAt\":12"), "{json}");
        assert_eq!(
            serde_json::to_string(&UiCommand::RemoveHistoryEntry {
                url: "https://a/".into(),
                visited_at: 5,
            })
            .unwrap(),
            r#"{"type":"removeHistoryEntry","url":"https://a/","visitedAt":5}"#
        );
        assert_eq!(
            serde_json::to_string(&UiCommand::SetDownloadsAsk { ask: false }).unwrap(),
            r#"{"type":"setDownloadsAsk","ask":false}"#
        );
        assert_eq!(
            serde_json::to_string(&UiCommand::Find {
                text: "bam".into(),
                forward: true,
                match_case: true,
                find_next: false,
            })
            .unwrap(),
            r#"{"type":"find","text":"bam","forward":true,"matchCase":true,"findNext":false}"#
        );
        assert_eq!(
            serde_json::to_string(&UiCommand::CloseFind).unwrap(),
            r#"{"type":"closeFind"}"#
        );
        assert_eq!(
            serde_json::to_string(&UiCommand::SetSearchEngine {
                engine: SearchEngine::YahooJapan
            })
            .unwrap(),
            r#"{"type":"setSearchEngine","engine":"yahooJapan"}"#
        );
        assert_eq!(
            serde_json::to_string(&UiCommand::ToggleBookmarksPanel {
                anchor: MenuAnchor { x: 1, y: 2, width: 3, height: 4 },
            })
            .unwrap(),
            r#"{"type":"toggleBookmarksPanel","anchor":{"x":1,"y":2,"width":3,"height":4}}"#
        );
        assert_eq!(
            serde_json::to_string(&UiCommand::CloseBookmarksPanel).unwrap(),
            r#"{"type":"closeBookmarksPanel"}"#
        );
        assert_eq!(
            serde_json::to_string(&UiCommand::ResizeBookmarksPanel { height: 200 }).unwrap(),
            r#"{"type":"resizeBookmarksPanel","height":200}"#
        );
        assert_eq!(
            serde_json::to_string(&UiCommand::RequestBookmarks).unwrap(),
            r#"{"type":"requestBookmarks"}"#
        );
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
    fn transfer_commands_and_events_use_camel_case() {
        assert_eq!(
            serde_json::to_string(&UiCommand::PickExportKey).unwrap(),
            r#"{"type":"pickExportKey"}"#
        );
        assert_eq!(
            serde_json::to_string(&UiCommand::ApplyKey {
                apply_settings: true,
                open_tabs: false,
                replace_tabs: true,
                apply_bookmarks: false,
            })
            .unwrap(),
            r#"{"type":"applyKey","applySettings":true,"openTabs":false,"replaceTabs":true,"applyBookmarks":false}"#
        );
        // Older senders without `applyBookmarks` still deserialize.
        let legacy: UiCommand = serde_json::from_str(
            r#"{"type":"applyKey","applySettings":true,"openTabs":true,"replaceTabs":false}"#,
        )
        .unwrap();
        assert_eq!(
            legacy,
            UiCommand::ApplyKey {
                apply_settings: true,
                open_tabs: true,
                replace_tabs: false,
                apply_bookmarks: false,
            }
        );
        assert_eq!(
            serde_json::to_string(&UiCommand::PickExportSnapshot {
                password: Some("pw".into())
            })
            .unwrap(),
            r#"{"type":"pickExportSnapshot","password":"pw"}"#
        );
        let preview = TransferPreview {
            kind: "snapshot".into(),
            file_name: "Bam-Snapshot.bam".into(),
            path: r"C:\x\Bam-Snapshot.bam".into(),
            created_at: 10,
            app_version: "0.1.0".into(),
            encrypted: true,
            needs_password: true,
            contents: vec!["settings".into(), "cookies".into()],
            counts: TransferCounts {
                tabs: 2,
                paused_sites: 1,
                cookies: 5,
                storage_files: 7,
                history: true,
            },
            tab_titles: vec!["Example".into()],
            layout: "top".into(),
        };
        let ev = ShellEvent::TransferPreview {
            preview: preview.clone(),
        };
        let json = serde_json::to_string(&ev).unwrap();
        assert!(json.starts_with(r#"{"type":"transferPreview","preview":{"#), "{json}");
        assert!(json.contains("\"needsPassword\":true"), "{json}");
        assert!(json.contains("\"pausedSites\":1"), "{json}");
        assert_eq!(serde_json::from_str::<ShellEvent>(&json).unwrap(), ev);

        let status = ShellEvent::TransferStatus {
            status: TransferStatus {
                ok: true,
                message: "Key saved".into(),
                path: None,
            },
        };
        let json = serde_json::to_string(&status).unwrap();
        assert_eq!(
            json,
            r#"{"type":"transferStatus","status":{"ok":true,"message":"Key saved","path":null}}"#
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
            UiCommand::SetPrivacy {
                third_party_cookies: false,
                send_dnt: true,
            },
            UiCommand::SetOverlay { visible: true },
            UiCommand::SetSearchEngine {
                engine: SearchEngine::Perplexity,
            },
            UiCommand::SetLanguage {
                language: "de".into(),
            },
            UiCommand::SetNetwork {
                network: NetworkSettings::default(),
            },
            UiCommand::OpenProfileFolder,
            UiCommand::OpenLogsFolder,
            UiCommand::SetSearchEngine {
                engine: SearchEngine::Google,
            },
            UiCommand::UpdateUi {
                ui: UiState {
                    sidebar_side: SidebarSide::Right,
                    sidebar_width: 300,
                    toolbar_height: 48,
                    tab_height: 34,
                    sidebar_shield_widget: true,
                    show_new_tab_button: false,
                    new_tab_button_bottom: true,
                    always_show_tab_close: true,
                    show_support_button: false,
                    accent_color: "#ff8800".into(),
                    surface_style: bam_core::settings::SurfaceStyle::Glass,
                    pastel_mode: bam_core::settings::PastelMode::Dark,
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
                action: MenuAction::NewWindow,
            },
            UiCommand::MenuAction {
                action: MenuAction::Settings,
            },
            UiCommand::MenuAction {
                action: MenuAction::Help,
            },
            UiCommand::MenuAction {
                action: MenuAction::Widgets,
            },
            UiCommand::MenuAction {
                action: MenuAction::About,
            },
            UiCommand::MenuAction {
                action: MenuAction::History,
            },
            UiCommand::MenuAction {
                action: MenuAction::Downloads,
            },
            UiCommand::MenuAction {
                action: MenuAction::Extensions,
            },
            UiCommand::MenuAction {
                action: MenuAction::Exit,
            },
            UiCommand::ResizeMenu { height: 248 },
            UiCommand::ToggleBookmarksPanel {
                anchor: MenuAnchor {
                    x: 12,
                    y: 80,
                    width: 30,
                    height: 30,
                },
            },
            UiCommand::CloseBookmarksPanel,
            UiCommand::ResizeBookmarksPanel { height: 320 },
            UiCommand::RequestBookmarks,
            UiCommand::PickExportKey,
            UiCommand::PickImportKey,
            UiCommand::ApplyKey {
                apply_settings: true,
                open_tabs: true,
                replace_tabs: false,
                apply_bookmarks: true,
            },
            UiCommand::ApplyKey {
                apply_settings: true,
                open_tabs: true,
                replace_tabs: false,
                apply_bookmarks: false,
            },
            UiCommand::CancelTransfer,
            UiCommand::PickExportSnapshot {
                password: Some("secret".into()),
            },
            UiCommand::PickExportSnapshot { password: None },
            UiCommand::PickImportSnapshot,
            UiCommand::DecryptSnapshot {
                password: "secret".into(),
            },
            UiCommand::ConfirmImportSnapshot,
            UiCommand::ClearTransferStatus,
            UiCommand::ToggleBookmark,
            UiCommand::RemoveBookmark { id: 4 },
            UiCommand::RenameBookmark {
                id: 4,
                title: "Renamed".into(),
            },
            UiCommand::RequestHistory,
            UiCommand::RemoveHistoryEntry {
                url: "https://a/".into(),
                visited_at: 5,
            },
            UiCommand::ClearHistory,
            UiCommand::SetDownloadsAsk { ask: false },
            UiCommand::PauseDownload { id: 1 },
            UiCommand::ResumeDownload { id: 1 },
            UiCommand::CancelDownload { id: 1 },
            UiCommand::RetryDownload { id: 1 },
            UiCommand::OpenDownload { id: 1 },
            UiCommand::ShowDownloadInFolder { id: 1 },
            UiCommand::RemoveDownload { id: 1 },
            UiCommand::ClearFinishedDownloads,
            UiCommand::Find {
                text: "needle".into(),
                forward: true,
                match_case: false,
                find_next: false,
            },
            UiCommand::Find {
                text: "needle".into(),
                forward: false,
                match_case: true,
                find_next: true,
            },
            UiCommand::CloseFind,
            UiCommand::NewWindow,
            UiCommand::SplitTab {
                tab_id: 1,
                target_tab_id: 2,
                side: SplitSide::Left,
            },
            UiCommand::SplitTab {
                tab_id: 1,
                target_tab_id: 2,
                side: SplitSide::Right,
            },
            UiCommand::UnsplitTab { tab_id: 2 },
            UiCommand::SetSplitRatio { ratio: 50 },
            UiCommand::Unsplit,
            UiCommand::MoveTab {
                tab_id: 3,
                index: 1,
            },
            UiCommand::RequestShieldConfig,
            UiCommand::SetShieldLists {
                disabled: vec!["easyprivacy.txt".into()],
            },
            UiCommand::SetCustomFilters {
                filters: "||ads.example^".into(),
            },
            UiCommand::SetCustomLists {
                lists: vec![CustomListInfo {
                    url: "https://example.com/list.txt".into(),
                    enabled: true,
                }],
            },
            UiCommand::RefreshCustomLists,
            UiCommand::StartElementPicker,
            UiCommand::RequestExtensions,
            UiCommand::SetExtensionEnabled {
                id: "abcdefghijklmnopabcdefghijklmnop".into(),
                enabled: false,
            },
            UiCommand::RemoveExtension {
                id: "abcdefghijklmnopabcdefghijklmnop".into(),
            },
            UiCommand::ReloadExtension {
                id: "abcdefghijklmnopabcdefghijklmnop".into(),
            },
            UiCommand::LoadUnpackedExtension,
            UiCommand::InstallExtensionFile,
            UiCommand::ConfirmExtensionInstall {
                id: "abcdefghijklmnopabcdefghijklmnop".into(),
            },
            UiCommand::CancelExtensionInstall {
                id: "abcdefghijklmnopabcdefghijklmnop".into(),
            },
            UiCommand::OpenExtensionPopup {
                ext_id: "abcdefghijklmnopabcdefghijklmnop".into(),
                anchor: MenuAnchor {
                    x: 10,
                    y: 10,
                    width: 30,
                    height: 30,
                },
            },
            UiCommand::CloseExtensionPopup,
            UiCommand::ResizeExtensionPopup {
                width: 360,
                height: 480,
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
                suspended: false,
                blocked: 3,
                shield_enabled: true,
            }],
            active: Some(1),
            split: Some(SplitInfo { second: 2, ratio: 50 }),
        };
        let json = serde_json::to_string(&ev).unwrap();
        assert!(json.starts_with(r#"{"type":"tabsChanged","#), "{json}");
        assert!(
            json.contains(r#""split":{"second":2,"ratio":50}"#),
            "{json}"
        );
        let back: ShellEvent = serde_json::from_str(&json).unwrap();
        assert_eq!(ev, back);

        let unsplit = ShellEvent::TabsChanged {
            tabs: vec![],
            active: None,
            split: None,
        };
        let json = serde_json::to_string(&unsplit).unwrap();
        assert!(json.contains(r#""split":null"#), "{json}");

        let shield = ShellEvent::ShieldConfigChanged {
            config: ShieldConfig {
                lists: vec![ShieldListInfo {
                    file: "easylist.txt".into(),
                    title: "EasyList".into(),
                    hint: "Ads".into(),
                    enabled: true,
                }],
                custom_filters: "||ads.example^".into(),
                custom_lists: vec![CustomListInfo {
                    url: "https://example.com/list.txt".into(),
                    enabled: false,
                }],
            },
        };
        let json = serde_json::to_string(&shield).unwrap();
        assert_eq!(
            json,
            r#"{"type":"shieldConfigChanged","config":{"lists":[{"file":"easylist.txt","title":"EasyList","hint":"Ads","enabled":true}],"customFilters":"||ads.example^","customLists":[{"url":"https://example.com/list.txt","enabled":false}]}}"#
        );
        assert_eq!(serde_json::from_str::<ShellEvent>(&json).unwrap(), shield);
        assert_eq!(
            serde_json::to_string(&UiCommand::SetShieldLists {
                disabled: vec!["easyprivacy.txt".into()],
            })
            .unwrap(),
            r#"{"type":"setShieldLists","disabled":["easyprivacy.txt"]}"#
        );
        assert_eq!(
            serde_json::to_string(&MenuAction::Extensions).unwrap(),
            "\"extensions\""
        );
        assert_eq!(
            serde_json::to_string(&UiCommand::OpenExtensionPopup {
                ext_id: "abc".into(),
                anchor: MenuAnchor {
                    x: 1,
                    y: 2,
                    width: 3,
                    height: 4,
                },
            })
            .unwrap(),
            r#"{"type":"openExtensionPopup","extId":"abc","anchor":{"x":1,"y":2,"width":3,"height":4}}"#
        );
        let ext_event = ShellEvent::ExtensionsChanged {
            extensions: vec![ExtensionInfo {
                id: "abc".into(),
                name: "Test".into(),
                version: "1.0".into(),
                description: "d".into(),
                enabled: true,
                source: "store".into(),
                icon: None,
                popup: true,
                background: false,
                badge: "".into(),
                permissions: vec!["storage".into()],
                errors: vec![],
            }],
        };
        let json = serde_json::to_string(&ext_event).unwrap();
        assert!(json.starts_with(r#"{"type":"extensionsChanged","#), "{json}");
        assert!(json.contains(r#""popup":true"#), "{json}");
        assert_eq!(serde_json::from_str::<ShellEvent>(&json).unwrap(), ext_event);
        let prompt_event = ShellEvent::ExtensionInstallPrompt {
            prompt: ExtensionInstallPrompt {
                id: "abc".into(),
                name: "Test".into(),
                version: "1.0".into(),
                description: "d".into(),
                icon: None,
                permissions: vec!["storage".into()],
                hosts: vec!["https://example.com/*".into()],
            },
        };
        let json = serde_json::to_string(&prompt_event).unwrap();
        assert!(json.starts_with(r#"{"type":"extensionInstallPrompt","#), "{json}");
        assert_eq!(serde_json::from_str::<ShellEvent>(&json).unwrap(), prompt_event);

        assert_eq!(
            serde_json::to_string(&UiCommand::SplitTab {
                tab_id: 1,
                target_tab_id: 2,
                side: SplitSide::Right,
            })
            .unwrap(),
            r#"{"type":"splitTab","tabId":1,"targetTabId":2,"side":"right"}"#
        );
        assert_eq!(
            serde_json::to_string(&UiCommand::UnsplitTab { tab_id: 2 }).unwrap(),
            r#"{"type":"unsplitTab","tabId":2}"#
        );
        assert_eq!(
            serde_json::to_string(&UiCommand::SetSplitRatio { ratio: 40 }).unwrap(),
            r#"{"type":"setSplitRatio","ratio":40}"#
        );
        assert_eq!(
            serde_json::to_string(&UiCommand::MoveTab {
                tab_id: 1,
                index: 0,
            })
            .unwrap(),
            r#"{"type":"moveTab","tabId":1,"index":0}"#
        );
        assert_eq!(
            serde_json::to_string(&UiCommand::NewWindow).unwrap(),
            r#"{"type":"newWindow"}"#
        );
        assert_eq!(
            serde_json::to_string(&MenuAction::NewWindow).unwrap(),
            "\"newWindow\""
        );
    }

    #[test]
    fn unknown_commands_are_rejected() {
        assert!(serde_json::from_str::<UiCommand>(r#"{"type":"rm -rf"}"#).is_err());
        assert!(serde_json::from_str::<UiCommand>("not json").is_err());
    }
}
