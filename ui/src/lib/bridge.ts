// Typed bridge between the Svelte UI and the Rust shell.
//
// * UI -> shell: `window.cefQuery` (injected by CEF's message router in the
//   browser's render process) carrying JSON `UiCommand`.
// * shell -> UI: the shell calls `window.__bamEmit(event)` with JSON
//   `ShellEvent` via ExecuteJavaScript.
//
// The types below mirror `crates/ipc/src/lib.rs` (and `UiState` from
// `crates/core/src/settings.rs`) one-to-one.

export type TabInfo = {
  id: number
  title: string
  url: string
  loading: boolean
  /** Restored from a session or unloaded while idle; loads on first activation. */
  suspended: boolean
  /** Requests blocked on this tab's current page by the shield. */
  blocked: number
  /** Whether the shield is active for this tab's site (false = paused). */
  shieldEnabled: boolean
}

/** Where the tabs live: classic strip on top (default), or a vertical sidebar. */
export type Side = 'top' | 'left' | 'right'

/** Surface finish of the browser chrome. */
export type SurfaceStyle = 'matte' | 'glass' | 'pastel' | 'ribbed'
/** Base palette for the pastel finish. */
export type PastelMode = 'light' | 'dark'

/** Layout preferences (camelCase mirrors `bam_core::settings::UiState`). */
export type UiState = {
  sidebarSide: Side
  sidebarWidth: number
  toolbarHeight: number
  tabHeight: number
  sidebarShieldWidget: boolean
  showNewTabButton: boolean
  newTabButtonBottom: boolean
  alwaysShowTabClose: boolean
  showSupportButton: boolean
  accentColor: string
  surfaceStyle: SurfaceStyle
  pastelMode: PastelMode
}

export const DEFAULT_UI: UiState = {
  sidebarSide: 'top',
  sidebarWidth: 256,
  toolbarHeight: 44,
  tabHeight: 36,
  sidebarShieldWidget: false,
  showNewTabButton: true,
  newTabButtonBottom: false,
  alwaysShowTabClose: false,
  showSupportButton: true,
  accentColor: '#9db8ff',
  surfaceStyle: 'matte',
  pastelMode: 'light',
}

export const UI_LIMITS = {
  sidebarWidth: { min: 180, max: 480 },
  toolbarHeight: { min: 36, max: 64 },
  tabHeight: { min: 28, max: 48 },
} as const

export type DohProvider = 'quad9' | 'cloudflare' | 'google' | 'custom'

export type NetworkSettings = {
  dohEnabled: boolean
  dohProvider: DohProvider
  dohUrl: string
  dohStrict: boolean
  torEnabled: boolean
}

export const DEFAULT_NETWORK: NetworkSettings = {
  dohEnabled: true,
  dohProvider: 'quad9',
  dohUrl: '',
  dohStrict: false,
  torEnabled: false,
}

export type NetworkStatus = {
  mode: 'doh' | 'fallback' | 'system' | 'error' | string
  provider: string
  detail: string
  queries: number
  fallbacks: number
  torState: 'off' | 'starting' | 'ready' | 'error' | string
  torProgress: number
  torDetail: string
}

export type UpdateStatus = {
  state: 'idle' | 'checking' | 'uptodate' | 'available' | 'downloading' | 'installing' | 'error' | string
  currentVersion: string
  latestVersion: string
  notes: string
  progress: number
  error: string
}

export type TransferCounts = {
  tabs: number
  pausedSites: number
  cookies: number
  storageFiles: number
  history: boolean
}

/** Preview of a picked `.bam` transfer file. */
export type TransferPreview = {
  kind: 'key' | 'snapshot'
  fileName: string
  path: string
  createdAt: number
  appVersion: string
  encrypted: boolean
  needsPassword: boolean
  contents: string[]
  counts: TransferCounts
  tabTitles: string[]
  layout: string
}

export type TransferStatus = { ok: boolean; message: string; path: string | null }

/** Search engine used by the address bar for non-URL queries. */
export type SearchEngine =
  | 'google'
  | 'duckDuckGo'
  | 'startpage'
  | 'swisscows'
  | 'perplexity'
  | 'yahooJapan'

export const DEFAULT_SEARCH_ENGINE: SearchEngine = 'google'

export type BookmarkInfo = {
  id: number
  title: string
  url: string
  createdAt: number
  /** Locally cached site icon (`data:` URL), if one was fetched. */
  icon?: string | null
}
export type HistoryEntryInfo = { url: string; title: string; visitedAt: number }
export type DownloadInfo = {
  id: number
  url: string
  filename: string
  path: string
  totalBytes: number
  receivedBytes: number
  percent: number
  state: 'progress' | 'paused' | 'completed' | 'cancelled' | 'interrupted'
  startedAt: number
  finishedAt: number | null
}

/** One bundled filter list in Shield settings. */
export type ShieldListInfo = { file: string; title: string; hint: string; enabled: boolean }
/** One custom remote filter list. */
export type CustomListInfo = { url: string; enabled: boolean }
/** Shield filter configuration pushed by the shell. */
export type ShieldConfig = {
  lists: ShieldListInfo[]
  customFilters: string
  customLists: CustomListInfo[]
}

/** One installed Bam extension. */
export type ExtensionInfo = {
  id: string
  name: string
  version: string
  description: string
  enabled: boolean
  /** `store` | `unpacked` | `file` */
  source: string
  /** Optional icon as a `data:` URL. */
  icon: string | null
  popup: boolean
  background: boolean
  badge: string
  permissions: string[]
  errors: string[]
}

/** Confirmation prompt shown before installing an extension (an empty `id`
 *  means the extension could not be loaded and `description` is the error). */
export type ExtensionInstallPrompt = {
  id: string
  name: string
  version: string
  description: string
  icon: string | null
  permissions: string[]
  hosts: string[]
}

/** Active split view of a window: active tab on the left, `second` on the right. */
export type SplitInfo = { second: number; ratio: number }

export type ShellEvent =
  | { type: 'tabsChanged'; tabs: TabInfo[]; active: number | null; split: SplitInfo | null }
  | {
      type: 'uiChanged'
      ui: UiState
      adblockEnabled: boolean
      searchEngine: SearchEngine
      downloadsAsk: boolean
      thirdPartyCookies: boolean
      sendDnt: boolean
      language: string
      ephemeral: boolean
    }
  | { type: 'bookmarksChanged'; bookmarks: BookmarkInfo[] }
  | { type: 'historyChanged'; entries: HistoryEntryInfo[] }
  | { type: 'downloadsChanged'; downloads: DownloadInfo[] }
  | { type: 'shieldConfigChanged'; config: ShieldConfig }
  | { type: 'extensionsChanged'; extensions: ExtensionInfo[] }
  | { type: 'extensionInstallPrompt'; prompt: ExtensionInstallPrompt }
  | { type: 'transferPreview'; preview: TransferPreview }
  | { type: 'transferStatus'; status: TransferStatus }
  | { type: 'networkChanged'; network: NetworkSettings; status: NetworkStatus }
  | { type: 'updateStatus'; status: UpdateStatus }

export type WindowAction = 'minimize' | 'maximizeToggle' | 'close' | 'dragStart'

/** Anchor rectangle of the "⋮" button (CSS px relative to the UI page). */
export type MenuAnchor = { x: number; y: number; width: number; height: number }

/** Items of the "⋮" menu popup. */
export type MenuAction =
  | 'newTab'
  | 'newWindow'
  | 'history'
  | 'downloads'
  | 'extensions'
  | 'settings'
  | 'help'
  | 'widgets'
  | 'about'
  | 'exit'

export type UiCommand =
  | { type: 'sync' }
  | { type: 'navigate'; url: string }
  | { type: 'newTab'; url?: string | null }
  | { type: 'closeTab'; tabId: number }
  | { type: 'activateTab'; tabId: number }
  | { type: 'back' }
  | { type: 'forward' }
  | { type: 'reload' }
  | { type: 'stop' }
  | { type: 'toggleShield' }
  | { type: 'setShieldEnabled'; enabled: boolean }
  | { type: 'setPrivacy'; thirdPartyCookies: boolean; sendDnt: boolean }
  | { type: 'updateUi'; ui: UiState }
  | { type: 'setSearchEngine'; engine: SearchEngine }
  | { type: 'setLanguage'; language: string }
  | { type: 'setNetwork'; network: NetworkSettings }
  | { type: 'requestNetworkStatus' }
  | { type: 'checkForUpdates' }
  | { type: 'installUpdate' }
  | { type: 'openProfileFolder' }
  | { type: 'openLogsFolder' }
  | { type: 'openLicenses' }
  | { type: 'setOverlay'; visible: boolean }
  | { type: 'windowControl'; action: WindowAction }
  | { type: 'toggleMenu'; anchor: MenuAnchor }
  | { type: 'closeMenu' }
  | { type: 'menuAction'; action: MenuAction }
  | { type: 'resizeMenu'; height: number }
  | { type: 'toggleBookmarksPanel'; anchor: MenuAnchor }
  | { type: 'closeBookmarksPanel' }
  | { type: 'resizeBookmarksPanel'; height: number }
  | { type: 'requestBookmarks' }
  | { type: 'pickExportKey' }
  | { type: 'pickImportKey' }
  | {
      type: 'applyKey'
      applySettings: boolean
      openTabs: boolean
      replaceTabs: boolean
      applyBookmarks: boolean
    }
  | { type: 'cancelTransfer' }
  | { type: 'pickExportSnapshot'; password: string | null }
  | { type: 'pickImportSnapshot' }
  | { type: 'decryptSnapshot'; password: string }
  | { type: 'confirmImportSnapshot' }
  | { type: 'clearTransferStatus' }
  | { type: 'toggleBookmark' }
  | { type: 'removeBookmark'; id: number }
  | { type: 'renameBookmark'; id: number; title: string }
  | { type: 'requestHistory' }
  | { type: 'removeHistoryEntry'; url: string; visitedAt: number }
  | { type: 'clearHistory' }
  | { type: 'setDownloadsAsk'; ask: boolean }
  | { type: 'pauseDownload'; id: number }
  | { type: 'resumeDownload'; id: number }
  | { type: 'cancelDownload'; id: number }
  | { type: 'retryDownload'; id: number }
  | { type: 'openDownload'; id: number }
  | { type: 'showDownloadInFolder'; id: number }
  | { type: 'removeDownload'; id: number }
  | { type: 'clearFinishedDownloads' }
  | { type: 'find'; text: string; forward: boolean; matchCase: boolean; findNext: boolean }
  | { type: 'closeFind' }
  | { type: 'newWindow' }
  | { type: 'splitTab'; tabId: number; targetTabId: number; side: 'left' | 'right' }
  | { type: 'unsplitTab'; tabId: number }
  | { type: 'setSplitRatio'; ratio: number }
  | { type: 'unsplit' }
  | { type: 'moveTab'; tabId: number; index: number }
  | { type: 'requestShieldConfig' }
  | { type: 'setShieldLists'; disabled: string[] }
  | { type: 'setCustomFilters'; filters: string }
  | { type: 'setCustomLists'; lists: CustomListInfo[] }
  | { type: 'refreshCustomLists' }
  | { type: 'startElementPicker' }
  | { type: 'requestExtensions' }
  | { type: 'setExtensionEnabled'; id: string; enabled: boolean }
  | { type: 'removeExtension'; id: string }
  | { type: 'reloadExtension'; id: string }
  | { type: 'loadUnpackedExtension' }
  | { type: 'installExtensionFile' }
  | { type: 'confirmExtensionInstall'; id: string }
  | { type: 'cancelExtensionInstall'; id: string }
  | { type: 'openExtensionPopup'; extId: string; anchor: MenuAnchor }
  | { type: 'closeExtensionPopup' }
  | { type: 'resizeExtensionPopup'; width: number; height: number }

type CefQueryOptions = {
  request: string
  onSuccess: (response: string) => void
  onFailure: (code: number, message: string) => void
}

declare global {
  interface Window {
    cefQuery?: (options: CefQueryOptions) => void
    __bamEmit?: (event: ShellEvent) => void
    __bamFocusOmnibox?: () => void
    /** Opens the Settings dialog on a section (called by the shell). */
    __bamOpenSettings?: (tab: string) => void
    /** Opens an internal library page: bookmarks / history / downloads. */
    __bamOpenPage?: (page: string) => void
    /** The "⋮" menu popup was closed (called by the shell). */
    __bamMenuClosed?: () => void
    /** Ctrl+B asks the main UI to toggle the bookmarks popup at its button. */
    __bamToggleBookmarks?: () => void
    /** The bookmarks popup was closed (called by the shell). */
    __bamBookmarksClosed?: () => void
    /** F11 fullscreen was toggled (hide/show the browser chrome). */
    __bamFullscreen?: (on: boolean) => void
    /** Find bar popup hooks (called by the shell). */
    __bamFindFocus?: () => void
    __bamFindNext?: (direction: number) => void
    __bamFindResult?: (count: number, active: number, finalUpdate: boolean) => void
  }
}

export const NEWTAB_URL = 'bam://newtab'
export const DONATE_URL = 'bam://donate'

/** Sends a command to the shell. Resolves even on failure: the UI is a view
 * and must never hang because of a rejected command. */
export function send(command: UiCommand): Promise<void> {
  return new Promise((resolve) => {
    const query = window.cefQuery
    if (!query) {
      // Plain browser preview (e.g. `npm run dev`): no shell attached.
      resolve()
      return
    }
    try {
      query({
        request: JSON.stringify(command),
        onSuccess: () => resolve(),
        onFailure: (_code, message) => {
          console.error('[bam] command failed', command, message)
          resolve()
        },
      })
    } catch (err) {
      console.error('[bam] bridge error', err)
      resolve()
    }
  })
}
