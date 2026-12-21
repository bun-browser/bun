<script lang="ts">
  import { onMount } from 'svelte'
  import {
    DEFAULT_NETWORK,
    DEFAULT_SEARCH_ENGINE,
    DEFAULT_UI,
    DONATE_URL,
    NEWTAB_URL,
    UI_LIMITS,
    send,
    type BookmarkInfo,
    type DohProvider,
    type DownloadInfo,
    type ExtensionInfo,
    type ExtensionInstallPrompt,
    type HistoryEntryInfo,
    type NetworkSettings,
    type NetworkStatus,
    type SearchEngine,
    type ShellEvent,
    type ShieldConfig,
    type Side,
    type SplitInfo,
    type SurfaceStyle,
    type TabInfo,
    type TransferPreview,
    type TransferStatus,
    type UiState,
    type UpdateStatus,
    type WindowAction,
  } from './lib/bridge'
  import { applyTheme } from './lib/theme'
  import {
    LOCALES,
    applyLanguage,
    i18n,
    localizeBackendMessage,
    t,
    uiLocaleTag,
  } from './lib/i18n.svelte'
  import { HELP_SECTIONS } from './lib/helpContent'

  // In-UI overlay pages: the Settings dialog and the internal library pages
  // (History / Downloads / Extensions). Only one is open at a time.
  type Panel = 'none' | 'settings' | 'history' | 'downloads' | 'extensions'

  let tabs = $state<TabInfo[]>([])
  let activeId = $state<number | null>(null)
  let omniboxValue = $state('')
  let editing = $state(false)
  let omniboxEl: HTMLInputElement | undefined = $state()
  let ui = $state<UiState>({ ...DEFAULT_UI })
  let adblockEnabled = $state(true)
  let thirdPartyCookies = $state(true)
  let sendDnt = $state(true)
  let searchEngine = $state<SearchEngine>(DEFAULT_SEARCH_ENGINE)
  let panel = $state<Panel>('none')
  let fullscreen = $state(false)
  let bookmarks = $state<BookmarkInfo[]>([])
  let historyEntries = $state<HistoryEntryInfo[]>([])
  let downloads = $state<DownloadInfo[]>([])
  let downloadsAsk = $state(true)
  let supportCopied = $state<'' | 'btc' | 'eth'>('')
  let supportCopiedTimer: ReturnType<typeof setTimeout> | undefined
  let historySearch = $state('')
  let ephemeral = $state(false)
  let network = $state<NetworkSettings>({ ...DEFAULT_NETWORK })
  let networkStatus = $state<NetworkStatus | null>(null)
  let networkError = $state('')
  let dohUrlDraft = $state('')
  let updateStatus = $state<UpdateStatus | null>(null)
  let diagnosticsCopied = $state(false)
  let diagnosticsTimer: ReturnType<typeof setTimeout> | undefined
  const welcomeParam = new URLSearchParams(location.search).get('welcome') === '1'
  let welcomeOpen = $state(welcomeParam)
  let welcomeBtnEl: HTMLButtonElement | undefined = $state()

  const SUPPORT_ADDRESSES = {
    btc: 'bc1qa3m59rqdjmp9h9tqs0x9xvllm496qlmmkdqf6q',
    eth: '0x1c3845135961be92b7586c32751B729B5d558fa3',
  } as const
  // Split view (Zen-style): `split` mirrors the shell's split state of this
  // window; `splitRatio` is tracked locally while dragging the separator.
  let split = $state<SplitInfo | null>(null)
  let splitRatio = $state(50)
  let splitDragging = $state(false)
  let splitCancel = $state(false)
  let splitRaf = 0
  // Tab drag & drop / context menu.
  let dragTabId = $state<number | null>(null)
  let dropTarget = $state<{
    tabId: number
    zone: 'left' | 'right' | 'mid'
    before: boolean
  } | null>(null)
  let stripDrop = $state(false)
  let tabMenu = $state<{ tabId: number; x: number; y: number } | null>(null)
  let newTabMenu = $state<{ x: number; y: number } | null>(null)

  // ── Shield configuration (filter lists, My filters, custom lists) ──────
  let shieldConfig = $state<ShieldConfig>({ lists: [], customFilters: '', customLists: [] })
  let customFiltersDraft = $state('')
  let customFiltersDirty = $state(false)
  let newListUrl = $state('')

  function toggleShieldList(file: string, enabled: boolean) {
    const disabled = shieldConfig.lists
      .filter((list) => list.file !== file && !list.enabled)
      .map((list) => list.file)
    if (!enabled) disabled.push(file)
    shieldConfig = {
      ...shieldConfig,
      lists: shieldConfig.lists.map((list) =>
        list.file === file ? { ...list, enabled } : list,
      ),
    }
    void send({ type: 'setShieldLists', disabled })
  }

  function saveCustomFilters() {
    customFiltersDirty = false
    shieldConfig = { ...shieldConfig, customFilters: customFiltersDraft }
    void send({ type: 'setCustomFilters', filters: customFiltersDraft })
  }

  function addCustomList() {
    const url = newListUrl.trim()
    if (!url) return
    if (shieldConfig.customLists.some((list) => list.url === url)) {
      newListUrl = ''
      return
    }
    newListUrl = ''
    const lists = [...shieldConfig.customLists, { url, enabled: true }]
    shieldConfig = { ...shieldConfig, customLists: lists }
    void send({ type: 'setCustomLists', lists })
  }

  function removeCustomList(url: string) {
    const lists = shieldConfig.customLists.filter((list) => list.url !== url)
    shieldConfig = { ...shieldConfig, customLists: lists }
    void send({ type: 'setCustomLists', lists })
  }

  function toggleCustomList(url: string, enabled: boolean) {
    const lists = shieldConfig.customLists.map((list) =>
      list.url === url ? { ...list, enabled } : list,
    )
    shieldConfig = { ...shieldConfig, customLists: lists }
    void send({ type: 'setCustomLists', lists })
  }

  function refreshCustomLists() {
    void send({ type: 'refreshCustomLists' })
  }

  function pickElement() {
    closePanel()
    void send({ type: 'startElementPicker' })
  }

  // ── Bam Extensions ──────────────────────────────────────────────────────
  let extensions = $state<ExtensionInfo[]>([])
  let installPrompt = $state<ExtensionInstallPrompt | null>(null)

  function onExtensionIconClick(ext: ExtensionInfo, e: MouseEvent) {
    if (!ext.popup) {
      void send({ type: 'menuAction', action: 'extensions' })
      return
    }
    const rect = (e.currentTarget as HTMLElement).getBoundingClientRect()
    void send({
      type: 'openExtensionPopup',
      extId: ext.id,
      anchor: {
        x: Math.round(rect.left),
        y: Math.round(rect.top),
        width: Math.round(rect.width),
        height: Math.round(rect.height),
      },
    })
  }

  function openExtensionPopupFromPage(ext: ExtensionInfo) {
    void send({
      type: 'openExtensionPopup',
      extId: ext.id,
      anchor: { x: 0, y: 0, width: 0, height: 0 },
    })
  }

  function confirmInstall() {
    const prompt = installPrompt
    if (!prompt) return
    installPrompt = null
    if (prompt.id) void send({ type: 'confirmExtensionInstall', id: prompt.id })
  }

  function cancelInstall() {
    const prompt = installPrompt
    if (!prompt) return
    installPrompt = null
    if (prompt.id) void send({ type: 'cancelExtensionInstall', id: prompt.id })
  }

  function extensionIconLetter(ext: ExtensionInfo): string {
    return (ext.name.trim().charAt(0) || '?').toUpperCase()
  }

  function extensionSourceLabel(source: string): string {
    if (source === 'store') return t('Chrome Web Store')
    if (source === 'unpacked') return t('Unpacked')
    if (source === 'file') return t('Local file')
    return source
  }

  // ── Settings (Zen-style navigation + section cards, opened via "⋮") ──

  type SettingsTab =
    | 'general'
    | 'appearance'
    | 'widgets'
    | 'transfer'
    | 'privacy'
    | 'shortcuts'
    | 'help'
    | 'about'
  type SettingId =
    | 'sidebarSide'
    | 'sidebarWidth'
    | 'toolbarHeight'
    | 'tabHeight'
    | 'sidebarShieldWidget'
    | 'adblockEnabled'
    | 'thirdPartyCookies'
    | 'sendDnt'
    | 'showNewTabButton'
    | 'newTabButtonBottom'
    | 'alwaysShowTabClose'
    | 'showSupportButton'
  type SettingItem = {
    cat: SettingsTab
    group: string
    kind:
      | 'layout'
      | 'range'
      | 'toggle'
      | 'status'
      | 'action'
      | 'keys'
      | 'shield'
      | 'theme'
      | 'search'
      | 'shieldConfig'
      | 'language'
      | 'network'
    label: string
    hint?: string
    keywords?: string
    id?: SettingId
    min?: number
    max?: number
    step?: number
    status?: string
    tone?: 'ok' | 'muted'
    keys?: string[]
  }

  const SETTINGS_NAV: { id: SettingsTab; label: string; icon: string; bottom?: boolean }[] = [
    { id: 'general', label: 'General', icon: 'general' },
    { id: 'appearance', label: 'Appearance', icon: 'appearance' },
    { id: 'widgets', label: 'Widgets', icon: 'widgets' },
    { id: 'transfer', label: 'Transfer & Backup', icon: 'transfer' },
    { id: 'privacy', label: 'Privacy & Security', icon: 'privacy', bottom: true },
    { id: 'shortcuts', label: 'Shortcuts', icon: 'shortcuts', bottom: true },
    { id: 'help', label: 'Help & Guide', icon: 'help', bottom: true },
    { id: 'about', label: 'About', icon: 'about', bottom: true },
  ]
  const primaryNav = SETTINGS_NAV.filter((n) => !n.bottom)
  const secondaryNav = SETTINGS_NAV.filter((n) => n.bottom)

  const SETTINGS_ITEMS: SettingItem[] = [
    // General: language, search and other non-visual browser preferences.
    {
      cat: 'general',
      group: 'Language',
      kind: 'language',
      label: 'Language',
      hint: 'Interface and guide language. Arabic, Urdu and Persian use a right-to-left layout.',
      keywords: 'language locale english chinese hindi spanish arabic french bengali russian portuguese urdu indonesian german japanese swahili marathi telugu turkish tamil korean vietnamese persian italian thai polish ukrainian dutch malay filipino gujarati kannada',
    },
    {
      cat: 'general',
      group: 'Search',
      kind: 'search',
      label: 'Search engine',
      hint: 'Used by the address bar when the input is not a URL',
      keywords: 'search engine google duckduckgo startpage swisscows perplexity yahoo japan web search',
    },
    // Appearance: all visual customization (theme, layout, sidebar, bars,
    // tabs and interface switches) in one dedicated section.
    {
      cat: 'appearance',
      group: 'Color & finish',
      kind: 'theme',
      label: 'Theme',
      hint: 'Accent color and surface finish of the browser chrome',
      keywords: 'accent color theme style matte glass pastel ribbed texture finish palette',
    },
    {
      cat: 'appearance',
      group: 'Layout',
      kind: 'layout',
      id: 'sidebarSide',
      label: 'Sidebar position',
      hint: 'Classic tabs on top, or a sidebar on the left / right edge',
      keywords: 'top classic tabs horizontal left right side placement layout',
    },
    {
      cat: 'appearance',
      group: 'Sidebar',
      kind: 'range',
      id: 'sidebarWidth',
      label: 'Sidebar width',
      hint: 'Width of the vertical sidebar — or drag its inner edge in the window',
      keywords: 'size wide narrow resize drag',
      min: UI_LIMITS.sidebarWidth.min,
      max: UI_LIMITS.sidebarWidth.max,
      step: 2,
    },
    {
      cat: 'appearance',
      group: 'Top bar & tabs',
      kind: 'range',
      id: 'toolbarHeight',
      label: 'Toolbar height',
      hint: 'Height of the top bar with navigation and the address field',
      keywords: 'top bar address size',
      min: UI_LIMITS.toolbarHeight.min,
      max: UI_LIMITS.toolbarHeight.max,
      step: 1,
    },
    {
      cat: 'appearance',
      group: 'Top bar & tabs',
      kind: 'range',
      id: 'tabHeight',
      label: 'Tab height',
      hint: 'Row height in a vertical sidebar, or height of the top tab strip',
      keywords: 'tabs size rows strip',
      min: UI_LIMITS.tabHeight.min,
      max: UI_LIMITS.tabHeight.max,
      step: 1,
    },
    {
      cat: 'appearance',
      group: 'Tabs',
      kind: 'toggle',
      id: 'showNewTabButton',
      label: 'Show the new tab button',
      hint: 'Show the + button next to the tab list',
      keywords: 'plus add create tab button',
    },
    {
      cat: 'appearance',
      group: 'Tabs',
      kind: 'toggle',
      id: 'newTabButtonBottom',
      label: 'New tab button at the bottom',
      hint: 'Place the + New tab button at the bottom of the sidebar (sidebar layouts)',
      keywords: 'plus add create tab button bottom lower sidebar down',
    },
    {
      cat: 'appearance',
      group: 'Tabs',
      kind: 'toggle',
      id: 'alwaysShowTabClose',
      label: 'Always show tab close buttons',
      hint: 'Otherwise they appear on hover and on the active tab',
      keywords: 'close x button hover tabs',
    },
    {
      cat: 'appearance',
      group: 'Interface',
      kind: 'toggle',
      id: 'showSupportButton',
      label: 'Show support button',
      hint: 'Show the soft red heart button that opens the support page with Bitcoin and Ethereum addresses',
      keywords: 'support donate donation bitcoin ethereum crypto heart tip',
    },
    {
      cat: 'appearance',
      group: 'Reset',
      kind: 'action',
      label: 'Restore default layout',
      hint: 'Tabs on top (classic) · toolbar 44 px · tabs 36 px',
      keywords: 'reset defaults restore',
    },
    {
      cat: 'widgets',
      group: 'Shield',
      kind: 'shield',
      label: 'Shield',
      keywords: 'shield blocking requests ads trackers widget counter pause',
    },
    {
      cat: 'widgets',
      group: 'Sidebar',
      kind: 'toggle',
      id: 'sidebarShieldWidget',
      label: 'Pin Shield to the sidebar',
      hint: 'Keep the compact shield widget at the bottom of the sidebar',
      keywords: 'widget shield pinned sidebar',
    },
    {
      cat: 'privacy',
      group: 'Shield',
      kind: 'toggle',
      id: 'adblockEnabled',
      label: 'Block ads & trackers',
      hint: 'Master switch for the shield on every site',
      keywords: 'adblock shield pause everywhere',
    },
    {
      cat: 'privacy',
      group: 'Shield',
      kind: 'shieldConfig',
      label: 'Filter lists & My filters',
      hint: 'Bundled lists, your own uBlock-compatible rules, custom lists and the element picker',
      keywords: 'filter lists my filters custom rules scriptlets redirects easylist easyprivacy ublock picker block element zapper',
    },
    {
      cat: 'privacy',
      group: 'Protections',
      kind: 'toggle',
      id: 'thirdPartyCookies',
      label: 'Block third-party cookies',
      hint: 'Cookies from another site are neither sent nor saved',
      keywords: 'cookies tracking',
    },
    {
      cat: 'privacy',
      group: 'Protections',
      kind: 'toggle',
      id: 'sendDnt',
      label: 'Send tracking opt-out signals',
      hint: 'Every request carries DNT: 1 and Sec-GPC: 1',
      keywords: 'do not track gpc',
    },
    {
      cat: 'privacy',
      group: 'Protections',
      kind: 'status',
      label: 'WebRTC IP leaks',
      hint: 'Host and public IP candidates are suppressed (no non-proxied UDP)',
      status: 'Protected',
      tone: 'ok',
      keywords: 'webrtc ip leak udp ice',
    },
    {
      cat: 'privacy',
      group: 'Protections',
      kind: 'status',
      label: 'Ad & tracker filters',
      hint: 'EasyList, EasyPrivacy and uBlock Origin lists',
      status: '6 lists',
      tone: 'ok',
      keywords: 'adblock easylist easyprivacy ublock filters',
    },
    {
      cat: 'privacy',
      group: 'Protections',
      kind: 'status',
      label: 'Site permissions',
      hint: 'Camera, microphone, location, notifications',
      status: 'Deny by default',
      tone: 'muted',
      keywords: 'camera mic geolocation notifications',
    },
    {
      cat: 'privacy',
      group: 'Protections',
      kind: 'status',
      label: 'Ephemeral profile',
      hint: 'Start with --ephemeral to keep nothing on disk after exit',
      status: '--ephemeral',
      tone: 'muted',
      keywords: 'private incognito temporary clean',
    },
    {
      cat: 'privacy',
      group: 'Network & DNS',
      kind: 'network',
      label: 'Secure DNS (DoH)',
      hint: "Resolve hostnames over HTTPS (DNS-over-HTTPS) through Bam's local router. Protects DNS queries from your network provider; it does not hide your IP address.",
      keywords: 'doh dns https quad9 cloudflare google secure dns network resolver privacy',
    },
    {
      cat: 'shortcuts',
      group: 'Keyboard',
      kind: 'keys',
      label: 'New tab',
      keys: ['Ctrl', 'T'],
      keywords: 'create open',
    },
    {
      cat: 'shortcuts',
      group: 'Keyboard',
      kind: 'keys',
      label: 'Close tab',
      keys: ['Ctrl', 'W'],
      keywords: 'close',
    },
    {
      cat: 'shortcuts',
      group: 'Keyboard',
      kind: 'keys',
      label: 'New window',
      keys: ['Ctrl', 'N'],
      keywords: 'window open',
    },
    {
      cat: 'shortcuts',
      group: 'Keyboard',
      kind: 'keys',
      label: 'Focus address field',
      keys: ['Ctrl', 'L'],
      keywords: 'omnibox url search',
    },
    {
      cat: 'shortcuts',
      group: 'Keyboard',
      kind: 'keys',
      label: 'Reload page',
      keys: ['Ctrl', 'R'],
      keywords: 'refresh f5',
    },
    {
      cat: 'shortcuts',
      group: 'Keyboard',
      kind: 'keys',
      label: 'Reload page (alternate)',
      keys: ['F5'],
      keywords: 'refresh',
    },
    {
      cat: 'shortcuts',
      group: 'Keyboard',
      kind: 'keys',
      label: 'Next / previous tab',
      keys: ['Ctrl', 'Tab'],
      keywords: 'cycle switch',
    },
    {
      cat: 'shortcuts',
      group: 'Keyboard',
      kind: 'keys',
      label: 'Switch to tab 1–9',
      keys: ['Ctrl', '1…9'],
      keywords: 'select',
    },
    {
      cat: 'shortcuts',
      group: 'Keyboard',
      kind: 'keys',
      label: 'Back',
      keys: ['Alt', '←'],
      keywords: 'history',
    },
    {
      cat: 'shortcuts',
      group: 'Keyboard',
      kind: 'keys',
      label: 'Forward',
      keys: ['Alt', '→'],
      keywords: 'history',
    },
    {
      cat: 'shortcuts',
      group: 'Keyboard',
      kind: 'keys',
      label: 'History',
      keys: ['Ctrl', 'H'],
      keywords: 'library visits',
    },
    {
      cat: 'shortcuts',
      group: 'Keyboard',
      kind: 'keys',
      label: 'Downloads',
      keys: ['Ctrl', 'J'],
      keywords: 'files save',
    },
    {
      cat: 'shortcuts',
      group: 'Keyboard',
      kind: 'keys',
      label: 'Bookmarks',
      keys: ['Ctrl', 'B'],
      keywords: 'bookmark panel popup',
    },
    {
      cat: 'shortcuts',
      group: 'Keyboard',
      kind: 'keys',
      label: 'Open settings',
      keys: ['Ctrl', ','],
      keywords: 'preferences',
    },
    {
      cat: 'shortcuts',
      group: 'Keyboard',
      kind: 'keys',
      label: 'Find in page',
      keys: ['Ctrl', 'F'],
      keywords: 'search text',
    },
    {
      cat: 'shortcuts',
      group: 'Keyboard',
      kind: 'keys',
      label: 'Find next match',
      keys: ['F3'],
      keywords: 'find next',
    },
    {
      cat: 'shortcuts',
      group: 'Keyboard',
      kind: 'keys',
      label: 'Find previous match',
      keys: ['Shift', 'F3'],
      keywords: 'find previous',
    },
    {
      cat: 'shortcuts',
      group: 'Keyboard',
      kind: 'keys',
      label: 'Block element',
      keys: ['Ctrl', 'Shift', 'E'],
      keywords: 'picker shield hide',
    },
    {
      cat: 'shortcuts',
      group: 'Keyboard',
      kind: 'keys',
      label: 'Fullscreen',
      keys: ['F11'],
      keywords: 'full screen',
    },
    {
      cat: 'shortcuts',
      group: 'Keyboard',
      kind: 'keys',
      label: 'Close panel / leave address field',
      keys: ['Esc'],
      keywords: 'escape dismiss',
    },
    {
      cat: 'shortcuts',
      group: 'Keyboard',
      kind: 'keys',
      label: 'Exit',
      keys: ['Alt', 'F4'],
      keywords: 'quit close',
    },
    {
      cat: 'about',
      group: 'About',
      kind: 'status',
      label: 'Version',
      hint: '0.1',
      status: 'Bam 0.1',
      tone: 'ok',
      keywords: 'version about',
    },
  ]

  const LAYOUT_OPTIONS: { id: Side; label: string }[] = [
    { id: 'top', label: 'Top tabs' },
    { id: 'left', label: 'Sidebar left' },
    { id: 'right', label: 'Sidebar right' },
  ]

  const ACCENT_PRESETS = [
    '#9db8ff',
    '#b9a4ff',
    '#ffa6c9',
    '#ffbe98',
    '#9fe0bd',
    '#8fd6e8',
    '#ff9fa8',
    '#ecd08f',
  ]

  const FINISH_OPTIONS: { id: SurfaceStyle; label: string }[] = [
    { id: 'matte', label: 'Matte' },
    { id: 'glass', label: 'Glass' },
    { id: 'pastel', label: 'Pastel' },
    { id: 'ribbed', label: 'Ribbed' },
  ]

  const SEARCH_ENGINES: { id: SearchEngine; name: string; hint: string; site: string }[] = [
    { id: 'google', name: 'Google', hint: 'The most widely used search engine', site: 'google.com' },
    { id: 'duckDuckGo', name: 'DuckDuckGo', hint: 'Private search without personal tracking', site: 'duckduckgo.com' },
    { id: 'startpage', name: 'Startpage', hint: 'Google results, privately', site: 'startpage.com' },
    { id: 'swisscows', name: 'Swisscows', hint: 'Swiss private search, family friendly', site: 'swisscows.com' },
    { id: 'perplexity', name: 'Perplexity', hint: 'AI answer engine with sources', site: 'perplexity.ai' },
    { id: 'yahooJapan', name: 'Yahoo! JAPAN', hint: 'Japanese web search portal', site: 'search.yahoo.co.jp' },
  ]

  function chooseSearchEngine(engine: SearchEngine) {
    if (engine === searchEngine) return
    searchEngine = engine
    void send({ type: 'setSearchEngine', engine })
  }

  // Applies the chosen theme to the document: finish, pastel base and accent
  // tokens (fill, ink on fill, contrast-corrected accent text/icon colour).
  $effect(() => {
    applyTheme(document.documentElement, ui.accentColor, ui.surfaceStyle, ui.pastelMode)
  })

  let settingsTab = $state<SettingsTab>('general')
  let settingsQuery = $state('')
  let menuOpen = $state(false)
  let lastMenuClosedAt = 0
  let moreBtnEl: HTMLButtonElement | undefined = $state()
  // Bookmarks popup: opens from the bottom-left corner button (sidebar
  // layouts) or the toolbar button (Top layout), anchored to that button.
  let bookmarksOpen = $state(false)
  let lastBookmarksClosedAt = 0
  let bookmarksBtnEl: HTMLButtonElement | undefined = $state()
  let bookmarksToolBtnEl: HTMLButtonElement | undefined = $state()

  // ── Transfer & Backup (settings key + full snapshot) ─────────────────
  let transferPreview = $state<TransferPreview | null>(null)
  let transferStatus = $state<TransferStatus | null>(null)
  let transferError = $state('')
  let keyApplySettings = $state(true)
  let keyApplyBookmarks = $state(true)
  let keyOpenTabs = $state(true)
  let keyTabsMode = $state<'add' | 'replace'>('add')
  let snapshotPassword = $state('')
  let snapshotUnlock = $state('')
  let transferConfirmImport = $state(false)

  // ── Sidebar resize by dragging its inner edge ──────────────────────────

  let resizingSidebar = $state(false)
  let resizeCtx: { pointerId: number; startX: number; startWidth: number } | null = null
  let resizeSendTimer: number | null = null

  const clampSidebarWidth = (value: number) =>
    Math.min(UI_LIMITS.sidebarWidth.max, Math.max(UI_LIMITS.sidebarWidth.min, Math.round(value)))

  function queueUiSend(delay = 33) {
    if (resizeSendTimer !== null) return
    resizeSendTimer = window.setTimeout(() => {
      resizeSendTimer = null
      void send({ type: 'updateUi', ui })
    }, delay)
  }

  function onSidebarResizeDown(e: PointerEvent) {
    if (e.button !== 0) return
    e.preventDefault()
    e.stopPropagation()
    try {
      ;(e.currentTarget as HTMLElement).setPointerCapture(e.pointerId)
    } catch {
      /* older engines: keep drag without capture */
    }
    resizeCtx = { pointerId: e.pointerId, startX: e.clientX, startWidth: ui.sidebarWidth }
    resizingSidebar = true
  }

  function onSidebarResizeMove(e: PointerEvent) {
    const ctx = resizeCtx
    if (!ctx || e.pointerId !== ctx.pointerId) return
    // Dragging the inner edge away from the sidebar's side widens it.
    const delta = sideRight ? ctx.startX - e.clientX : e.clientX - ctx.startX
    const width = clampSidebarWidth(ctx.startWidth + delta)
    if (width === ui.sidebarWidth) return
    ui = { ...ui, sidebarWidth: width }
    queueUiSend()
  }

  function onSidebarResizeUp(e: PointerEvent) {
    const ctx = resizeCtx
    if (!ctx || e.pointerId !== ctx.pointerId) return
    resizeCtx = null
    resizingSidebar = false
    try {
      ;(e.currentTarget as HTMLElement).releasePointerCapture(e.pointerId)
    } catch {
      /* ignore */
    }
    if (resizeSendTimer !== null) {
      clearTimeout(resizeSendTimer)
      resizeSendTimer = null
    }
    // Final authoritative send with the clamped width.
    void send({ type: 'updateUi', ui })
  }

  function onSidebarResizeKey(e: KeyboardEvent) {
    if (e.key !== 'ArrowLeft' && e.key !== 'ArrowRight') return
    e.preventDefault()
    // Right arrow moves the divider right: wider on a left sidebar, narrower on a right one.
    const grow = e.key === (sideRight ? 'ArrowLeft' : 'ArrowRight')
    const next = clampSidebarWidth(ui.sidebarWidth + (grow ? 12 : -12))
    if (next !== ui.sidebarWidth) updateUi({ sidebarWidth: next })
  }

  function resetSidebarWidth() {
    if (ui.sidebarWidth !== DEFAULT_UI.sidebarWidth) updateUi({ sidebarWidth: DEFAULT_UI.sidebarWidth })
  }

  const searching = $derived(settingsQuery.trim().length > 0)
  const settingsTitle = $derived(
    searching
      ? t('Search')
      : t(SETTINGS_NAV.find((n) => n.id === settingsTab)?.label ?? 'General'),
  )
  const visibleGroups = $derived.by(() => {
    const q = settingsQuery.trim().toLowerCase()
    const source = q
      ? SETTINGS_ITEMS.filter((item) =>
          `${t(item.label)} ${item.hint ? t(item.hint) : ''} ${item.keywords ?? ''}`
            .toLowerCase()
            .includes(q),
        )
      : SETTINGS_ITEMS.filter((item) => item.cat === settingsTab)
    // Keyed by category + group: search results may contain two sections with
    // the same title (e.g. "Shield" in Widgets and in Privacy & Security), and
    // Svelte's keyed each throws on duplicate keys.
    const groups: { key: string; name: string; items: SettingItem[] }[] = []
    for (const item of source) {
      const key = `${item.cat}:${item.group}`
      const last = groups[groups.length - 1]
      if (last && last.key === key) last.items.push(item)
      else groups.push({ key, name: item.group, items: [item] })
    }
    return groups
  })

  const activeTab = $derived(tabs.find((t) => t.id === activeId) ?? null)
  const isNewTab = $derived(!activeTab || activeTab.url === NEWTAB_URL)
  const isDonate = $derived(activeTab?.url === DONATE_URL)
  const inputValue = $derived(
    editing
      ? omniboxValue
      : activeTab && activeTab.url !== NEWTAB_URL && activeTab.url !== DONATE_URL
        ? activeTab.url
        : '',
  )
  const loading = $derived(activeTab?.loading ?? false)
  const blocked = $derived(activeTab?.blocked ?? 0)
  const shieldOn = $derived(activeTab?.shieldEnabled ?? true)
  const canToggleShield = $derived(!!activeTab && activeTab.url !== NEWTAB_URL && activeTab.url !== DONATE_URL)
  const sideRight = $derived(ui.sidebarSide === 'right')
  const sideLeft = $derived(ui.sidebarSide === 'left')
  const tabsOnTop = $derived(ui.sidebarSide === 'top')
  const shellStyle = $derived(
    `--sidebar-w:${ui.sidebarWidth}px;--toolbar-h:${ui.toolbarHeight}px;--tab-h:${ui.tabHeight}px`,
  )

  onMount(() => {
    window.__bamEmit = (event: ShellEvent) => applyEvent(event)
    window.__bamFocusOmnibox = () => focusOmnibox()
    window.__bamOpenSettings = (tab: string) => openSettingsFromShell(tab)
    window.__bamMenuClosed = () => {
      menuOpen = false
      lastMenuClosedAt = performance.now()
    }
    window.__bamToggleBookmarks = () => toggleBookmarksPanel()
    window.__bamBookmarksClosed = () => {
      bookmarksOpen = false
      lastBookmarksClosedAt = performance.now()
    }
    window.__bamFullscreen = (on: boolean) => {
      fullscreen = on
    }
    window.__bamOpenPage = (page: string) => openPageFromShell(page)
    window.addEventListener('keydown', onGlobalKeydown)
    window.addEventListener('pointerdown', onWindowPointerDown)
    // The welcome flag is consumed once per window load; remove it from the
    // address so a soft reload does not bring the overlay back.
    if (welcomeParam) {
      try {
        const url = new URL(location.href)
        url.searchParams.delete('welcome')
        history.replaceState(null, '', url.pathname + url.search)
      } catch {
        /* ignore */
      }
    }
    if (welcomeOpen) {
      void send({ type: 'setOverlay', visible: true })
      queueMicrotask(() => welcomeBtnEl?.focus())
    }
    void send({ type: 'sync' })
    return () => {
      if (diagnosticsTimer) clearTimeout(diagnosticsTimer)
      if (supportCopiedTimer) clearTimeout(supportCopiedTimer)
      window.removeEventListener('keydown', onGlobalKeydown)
      window.removeEventListener('pointerdown', onWindowPointerDown)
      window.__bamEmit = undefined
      window.__bamFocusOmnibox = undefined
      window.__bamOpenSettings = undefined
      window.__bamOpenPage = undefined
      window.__bamMenuClosed = undefined
      window.__bamToggleBookmarks = undefined
      window.__bamBookmarksClosed = undefined
      window.__bamFullscreen = undefined
    }
  })

  /** Esc anywhere in an overlay page: clear the search first, then close. */
  function onGlobalKeydown(e: KeyboardEvent) {
    if (welcomeOpen) {
      if (e.key === 'Escape') {
        e.preventDefault()
        closeWelcome()
      }
      return
    }
    if (e.key === 'Escape' && (tabMenu || newTabMenu)) {
      e.preventDefault()
      tabMenu = null
      newTabMenu = null
      return
    }
    if (e.key !== 'Escape' || panel === 'none') return
    e.preventDefault()
    if (panel === 'settings') {
      if (settingsQuery) settingsQuery = ''
      else closePanel()
    } else {
      closePanel()
    }
  }

  /** Called by the shell (Ctrl+, or a menu item) to show the Settings dialog
   *  on a section. The shell has already hidden the content browser. */
  function openSettingsFromShell(tab: string) {
    const known: SettingsTab[] = [
      'general',
      'appearance',
      'widgets',
      'transfer',
      'privacy',
      'shortcuts',
      'help',
      'about',
    ]
    if (known.includes(tab as SettingsTab)) settingsTab = tab as SettingsTab
    settingsQuery = ''
    menuOpen = false
    panel = 'settings'
    void send({ type: 'setOverlay', visible: true })
    void send({ type: 'requestShieldConfig' })
  }

  function openHelp() {
    closeWelcome()
    openSettingsFromShell('help')
  }

  function closeWelcome() {
    if (!welcomeOpen) return
    welcomeOpen = false
    void send({ type: 'setOverlay', visible: false })
  }

  function chooseLanguage(value: string) {
    applyLanguage(value)
    void send({ type: 'setLanguage', language: value })
  }

  const DOH_PROVIDER_NAMES: Record<DohProvider, string> = {
    quad9: 'Quad9',
    cloudflare: 'Cloudflare',
    google: 'Google',
    custom: 'Custom URL',
  }

  function isValidDohUrl(value: string): boolean {
    const text = value.trim()
    if (!text.startsWith('https://') || text.length > 512 || /\s/.test(text)) return false
    const rest = text.slice('https://'.length)
    const host = rest.split(/[/?#]/)[0] || ''
    return host.length > 0 && !host.startsWith(':') && !host.includes('@')
  }

  function dohProviderLabel(id: string): string {
    if (id === 'custom') return t('Custom URL')
    return DOH_PROVIDER_NAMES[id as DohProvider] ?? id
  }

  function updateNetwork(patch: Partial<NetworkSettings>) {
    const next: NetworkSettings = { ...network, ...patch }
    if (next.dohEnabled && next.dohProvider === 'custom' && !isValidDohUrl(next.dohUrl)) {
      network = next
      networkError = next.dohUrl ? t('Enter a valid https:// DoH URL') : ''
      return
    }
    networkError = ''
    network = next
    void send({ type: 'setNetwork', network: next })
  }

  function commitDohUrl() {
    const value = dohUrlDraft.trim()
    if (value && !isValidDohUrl(value)) {
      networkError = t('Enter a valid https:// DoH URL')
      return
    }
    if (value !== network.dohUrl) updateNetwork({ dohUrl: value })
    else networkError = ''
  }

  function networkStatusText(): string {
    if (!network.dohEnabled) return t('System DNS (no DoH)')
    const status = networkStatus
    if (!status) return t('DoH starting…')
    if (status.mode === 'fallback') {
      return t('Fallback to system DNS: {detail}', { detail: status.detail || '' })
    }
    if (status.mode === 'error') {
      return t('DoH error: {detail}', { detail: status.detail || '' })
    }
    return t('DoH active: {provider}', {
      provider: dohProviderLabel(status.provider || network.dohProvider),
    })
  }

  function torStatusText(): string {
    if (!network.torEnabled) return ''
    const status = networkStatus
    if (!status || status.torState === 'starting') {
      return t('Connecting to the Tor network… {progress}%', {
        progress: status?.torProgress ?? 0,
      })
    }
    if (status.torState === 'error') {
      return t('Tor error: {detail}', { detail: status.torDetail || '' })
    }
    if (status.torState === 'ready') {
      return t('Tor active — your IP is hidden')
    }
    return t('Tor is starting…')
  }

  function updateBusy(): boolean {
    const state = updateStatus?.state
    return state === 'checking' || state === 'downloading' || state === 'installing'
  }

  function updateCanInstall(): boolean {
    return updateStatus?.state === 'available'
  }

  function updateStatusText(): string {
    const status = updateStatus
    if (!status || status.state === 'idle') return t('Check for a newer version of Bam')
    switch (status.state) {
      case 'checking':
        return t('Checking for updates…')
      case 'uptodate':
        return status.latestVersion
          ? t('You have the latest version ({version})', { version: status.latestVersion })
          : t('You have the latest version')
      case 'available':
        return t('Update {version} is available', { version: status.latestVersion })
      case 'downloading':
        return t('Downloading update… {progress}%', { progress: status.progress })
      case 'installing':
        return t('Installing update and restarting…')
      case 'error':
        return t('Update error: {detail}', { detail: status.error || '' })
      default:
        return ''
    }
  }

  function openProfileFolder() {
    void send({ type: 'openProfileFolder' })
  }

  function openLogsFolder() {
    void send({ type: 'openLogsFolder' })
  }

  function openLicenses() {
    void send({ type: 'openLicenses' })
  }

  function copyText(text: string, done?: () => void) {
    const fallback = () => {
      try {
        const area = document.createElement('textarea')
        area.value = text
        area.setAttribute('readonly', '')
        area.style.position = 'fixed'
        area.style.opacity = '0'
        document.body.appendChild(area)
        area.select()
        const ok = document.execCommand('copy')
        document.body.removeChild(area)
        if (ok && done) done()
      } catch {
        /* ignore: text remains selectable */
      }
    }
    if (navigator.clipboard?.writeText) {
      navigator.clipboard.writeText(text).then(() => done?.()).catch(fallback)
    } else {
      fallback()
    }
  }

  function copyDiagnostics() {
    const lines = [
      `Bam 0.1${__BAM_DEV__ ? ' (pre-release)' : ''}`,
      ...(__BAM_DEV__
        ? [
            `Engine: Chromium 156 via CEF 156.7.0`,
            `Interface: Svelte 5 · Rust shell · adblock-rust`,
          ]
        : []),
      `Language: ${i18n.preference} (${i18n.code})`,
      `Ephemeral: ${ephemeral ? 'yes' : 'no'}`,
      `Shield: ${adblockEnabled ? 'on' : 'off'} · ${shieldConfig.lists.filter((l) => l.enabled).length}/${shieldConfig.lists.length} lists · ${shieldConfig.customLists.length} custom lists`,
      `Extensions: ${extensions.length}${extensions.length ? ` (${extensions.map((e) => e.name).join(', ')})` : ''}`,
      `Platform: ${navigator.platform || 'Windows'}`,
      `User agent: ${navigator.userAgent}`,
    ]
    copyText(lines.join('\n'), () => {
      diagnosticsCopied = true
      if (diagnosticsTimer) clearTimeout(diagnosticsTimer)
      diagnosticsTimer = setTimeout(() => (diagnosticsCopied = false), 1800)
    })
  }

  // ── Library pages (history / downloads) ──────────────────────────────

  const isBookmarked = $derived(
    !!activeTab && bookmarks.some((bookmark) => bookmark.url === activeTab!.url),
  )

  function dayKey(unix: number): string {
    const d = new Date(unix * 1000)
    return `${d.getFullYear()}-${d.getMonth() + 1}-${d.getDate()}`
  }

  function dayLabel(unix: number): string {
    const d = new Date(unix * 1000)
    const today = new Date()
    const yesterday = new Date(today.getFullYear(), today.getMonth(), today.getDate() - 1)
    if (dayKey(unix) === dayKey(Math.floor(today.getTime() / 1000))) return t('Today')
    if (dayKey(unix) === dayKey(Math.floor(yesterday.getTime() / 1000))) return t('Yesterday')
    return d.toLocaleDateString(uiLocaleTag(), { year: 'numeric', month: 'short', day: 'numeric' })
  }

  const groupedHistory = $derived.by(() => {
    const q = historySearch.trim().toLowerCase()
    const groups: { day: string; label: string; items: HistoryEntryInfo[] }[] = []
    for (const entry of historyEntries) {
      if (q && !`${entry.title} ${entry.url}`.toLowerCase().includes(q)) continue
      const key = dayKey(entry.visitedAt)
      const last = groups[groups.length - 1]
      if (last && last.day === key) last.items.push(entry)
      else groups.push({ day: key, label: dayLabel(entry.visitedAt), items: [entry] })
    }
    return groups
  })

  function clockOf(unix: number): string {
    return new Date(unix * 1000).toLocaleTimeString(uiLocaleTag(), { hour: '2-digit', minute: '2-digit' })
  }

  function formatBytes(value: number): string {
    if (!value || value <= 0) return '0 B'
    if (value < 1024) return `${value} B`
    if (value < 1024 * 1024) return `${(value / 1024).toFixed(1)} KB`
    if (value < 1024 * 1024 * 1024) return `${(value / (1024 * 1024)).toFixed(1)} MB`
    return `${(value / (1024 * 1024 * 1024)).toFixed(2)} GB`
  }

  function downloadStateLabel(state: DownloadInfo['state']): string {
    if (state === 'completed') return t('Completed')
    if (state === 'cancelled') return t('Cancelled')
    if (state === 'interrupted') return t('Interrupted')
    if (state === 'paused') return t('Paused')
    return t('Downloading')
  }

  function openPageFromShell(page: string) {
    if (page === 'history' || page === 'downloads' || page === 'extensions') {
      panel = page
      historySearch = ''
      menuOpen = false
    }
  }

  function openUrl(url: string) {
    closePanel()
    void send({ type: 'navigate', url })
  }

  function setDownloadsAsk(ask: boolean) {
    downloadsAsk = ask
    void send({ type: 'setDownloadsAsk', ask })
  }

  function formatTransferDate(unix: number): string {
    if (!unix) return ''
    return new Date(unix * 1000).toLocaleString(uiLocaleTag(), {
      year: 'numeric',
      month: 'short',
      day: 'numeric',
      hour: '2-digit',
      minute: '2-digit',
    })
  }

  function layoutLabel(layout: string): string {
    if (layout === 'top') return t('Tabs on top')
    if (layout === 'left') return t('Sidebar left')
    if (layout === 'right') return t('Sidebar right')
    return ''
  }

  function pickExportKey() {
    transferError = ''
    void send({ type: 'pickExportKey' })
  }

  function pickImportKey() {
    transferError = ''
    transferPreview = null
    void send({ type: 'pickImportKey' })
  }

  function applyKey() {
    if (!keyApplySettings && !keyOpenTabs && !keyApplyBookmarks) {
      transferError = t('Select at least one option to apply.')
      return
    }
    transferPreview = null
    transferError = ''
    void send({
      type: 'applyKey',
      applySettings: keyApplySettings,
      openTabs: keyOpenTabs,
      replaceTabs: keyOpenTabs && keyTabsMode === 'replace',
      applyBookmarks: keyApplyBookmarks,
    })
  }

  function cancelTransfer() {
    transferPreview = null
    transferError = ''
    snapshotUnlock = ''
    transferConfirmImport = false
    void send({ type: 'cancelTransfer' })
  }

  function pickExportSnapshot() {
    if (!snapshotPassword) {
      transferError = t('Enter the snapshot password.')
      return
    }
    transferError = ''
    void send({ type: 'pickExportSnapshot', password: snapshotPassword })
  }

  function pickImportSnapshot() {
    transferError = ''
    transferPreview = null
    snapshotUnlock = ''
    transferConfirmImport = false
    void send({ type: 'pickImportSnapshot' })
  }

  function unlockSnapshot() {
    if (!snapshotUnlock) {
      transferError = t('Enter the snapshot password.')
      return
    }
    transferError = ''
    void send({ type: 'decryptSnapshot', password: snapshotUnlock })
  }

  function confirmImportSnapshot() {
    if (!transferConfirmImport) {
      transferConfirmImport = true
      return
    }
    transferConfirmImport = false
    transferPreview = null
    void send({ type: 'confirmImportSnapshot' })
  }

  function dismissTransferStatus() {
    transferStatus = null
    void send({ type: 'clearTransferStatus' })
  }

  function applyEvent(event: ShellEvent) {
    if (event.type === 'transferPreview') {
      transferPreview = event.preview
      transferError = ''
      // Drop a transient error banner (e.g. "wrong password") once the file
      // preview finally succeeded; persisted success banners stay until closed.
      if (transferStatus && !transferStatus.ok) transferStatus = null
      snapshotUnlock = ''
      transferConfirmImport = false
      if (event.preview.kind === 'key') {
        keyApplySettings = true
        keyApplyBookmarks = true
        keyOpenTabs = true
        keyTabsMode = 'add'
      }
      return
    }
    if (event.type === 'transferStatus') {
      transferStatus = event.status
      if (event.status.ok) {
        transferError = ''
        if (transferPreview?.kind === 'key') transferPreview = null
      } else {
        transferError = localizeBackendMessage(event.status.message)
      }
      return
    }
    if (event.type === 'uiChanged') {
      // While the user is dragging the sidebar edge, ignore echoes carrying an
      // older width (snapshots in flight) so the edge never jumps back.
      ui =
        resizingSidebar && resizeCtx
          ? { ...event.ui, sidebarWidth: ui.sidebarWidth }
          : event.ui
      adblockEnabled = event.adblockEnabled
      thirdPartyCookies = event.thirdPartyCookies
      sendDnt = event.sendDnt
      searchEngine = event.searchEngine
      downloadsAsk = event.downloadsAsk
      if (event.language) applyLanguage(event.language)
      ephemeral = !!event.ephemeral
      return
    }
    if (event.type === 'bookmarksChanged') {
      bookmarks = event.bookmarks
      return
    }
    if (event.type === 'historyChanged') {
      historyEntries = event.entries
      return
    }
    if (event.type === 'downloadsChanged') {
      downloads = event.downloads
      return
    }
    if (event.type === 'shieldConfigChanged') {
      shieldConfig = event.config
      if (!customFiltersDirty) customFiltersDraft = event.config.customFilters
      return
    }
    if (event.type === 'extensionsChanged') {
      extensions = event.extensions
      return
    }
    if (event.type === 'extensionInstallPrompt') {
      installPrompt = event.prompt
      return
    }
    if (event.type === 'networkChanged') {
      network = event.network
      networkStatus = event.status
      networkError = ''
      if (document.activeElement?.getAttribute('data-doh-url') !== 'true') {
        dohUrlDraft = event.network.dohUrl
      }
      return
    }
    if (event.type === 'updateStatus') {
      updateStatus = event.status
      return
    }
    if (event.type !== 'tabsChanged') return
    const previousActive = activeId
    tabs = event.tabs
    activeId = event.active
    split = event.split
    if (event.split && !splitDragging) splitRatio = event.split.ratio
    if (!event.split) {
      splitRatio = 50
      splitCancel = false
    }
    if (tabMenu && !event.tabs.some((t) => t.id === tabMenu!.tabId)) tabMenu = null
    // The shell drops its overlay whenever the active tab changes (new tab,
    // popup link, ...): close the panel locally to stay in sync.
    if (panel !== 'none' && event.active !== previousActive) panel = 'none'
  }

  // ── Tabs drag & drop / context menu / split view (Zen-style) ─────────

  function onTabContextMenu(e: MouseEvent, tabId: number) {
    e.preventDefault()
    tabMenu = { tabId, x: Math.round(e.clientX), y: Math.round(e.clientY) }
  }

  function onNewTabContextMenu(e: MouseEvent) {
    e.preventDefault()
    newTabMenu = { x: Math.round(e.clientX), y: Math.round(e.clientY) }
  }

  function setNewTabBottom(bottom: boolean) {
    newTabMenu = null
    updateUi({ newTabButtonBottom: bottom })
  }

  function toggleShowNewTabButton() {
    newTabMenu = null
    updateUi({ showNewTabButton: !ui.showNewTabButton })
  }

  function tabMenuItems(tabId: number): { label: string; action: () => void }[] {
    const items: { label: string; action: () => void }[] = []
    if (split && (tabId === split.second || tabId === activeId)) {
      items.push({
        label: t('Remove from split'),
        action: () => void send({ type: 'unsplitTab', tabId }),
      })
    } else if (tabId !== activeId && activeId !== null && tabs.length > 1) {
      items.push({
        label: t('Split with this tab'),
        action: () => void send({ type: 'splitTab', tabId, targetTabId: activeId!, side: 'right' }),
      })
    }
    if (tabId !== activeId) {
      items.push({ label: t('Close tab'), action: () => closeTab(tabId) })
    }
    return items
  }

  function runTabMenu(item: { label: string; action: () => void }) {
    tabMenu = null
    item.action()
  }

  function onTabDragStart(e: DragEvent, tabId: number) {
    tabMenu = null
    dragTabId = tabId
    if (e.dataTransfer) {
      e.dataTransfer.effectAllowed = 'move'
      e.dataTransfer.setData('text/plain', String(tabId))
    }
  }

  function tabDropZone(e: DragEvent, el: HTMLElement): 'left' | 'right' | 'mid' {
    const rect = el.getBoundingClientRect()
    const rel = rect.width > 0 ? (e.clientX - rect.left) / rect.width : 0.5
    if (rel < 0.3) return 'left'
    if (rel > 0.7) return 'right'
    return 'mid'
  }

  function onTabDragOver(e: DragEvent, tabId: number) {
    if (dragTabId === null || dragTabId === tabId) return
    e.preventDefault()
    if (e.dataTransfer) e.dataTransfer.dropEffect = 'move'
    const el = e.currentTarget as HTMLElement
    const zone = tabDropZone(e, el)
    const rect = el.getBoundingClientRect()
    const before = e.clientX < rect.left + rect.width / 2
    stripDrop = false
    if (
      !dropTarget ||
      dropTarget.tabId !== tabId ||
      dropTarget.zone !== zone ||
      dropTarget.before !== before
    ) {
      dropTarget = { tabId, zone, before }
    }
  }

  function onTabDrop(e: DragEvent, tabId: number) {
    e.preventDefault()
    const dragged = dragTabId
    const target = dropTarget?.tabId === tabId ? dropTarget : null
    dragTabId = null
    dropTarget = null
    stripDrop = false
    if (dragged === null || dragged === tabId) return
    const zone = target?.zone ?? tabDropZone(e, e.currentTarget as HTMLElement)
    if (zone === 'left' || zone === 'right') {
      void send({ type: 'splitTab', tabId: dragged, targetTabId: tabId, side: zone })
      return
    }
    const draggedPos = tabs.findIndex((t) => t.id === dragged)
    let targetPos = tabs.findIndex((t) => t.id === tabId)
    if (draggedPos < 0 || targetPos < 0 || draggedPos === targetPos) return
    if (draggedPos < targetPos) targetPos -= 1
    const rect = (e.currentTarget as HTMLElement).getBoundingClientRect()
    const before = target?.before ?? e.clientX < rect.left + rect.width / 2
    const index = before ? targetPos : targetPos + 1
    void send({ type: 'moveTab', tabId: dragged, index })
  }

  function onTabDragEnd() {
    dragTabId = null
    dropTarget = null
    stripDrop = false
  }

  function onStripDragOver(e: DragEvent) {
    if (dragTabId === null) return
    const target = e.target as HTMLElement | null
    if (target?.closest('.tab')) return
    e.preventDefault()
    stripDrop = true
    dropTarget = null
  }

  function onStripDrop(e: DragEvent) {
    const target = e.target as HTMLElement | null
    if (target?.closest('.tab')) return
    e.preventDefault()
    const dragged = dragTabId
    dragTabId = null
    dropTarget = null
    stripDrop = false
    if (dragged === null) return
    // Dropping a split pane's tab back onto the strip removes it from the split.
    if (split && (dragged === split.second || dragged === activeId)) {
      void send({ type: 'unsplitTab', tabId: dragged })
      return
    }
    const index = Math.max(0, tabs.length - 1)
    void send({ type: 'moveTab', tabId: dragged, index })
  }

  function onSplitDown(e: PointerEvent) {
    if (!split || e.button !== 0) return
    e.preventDefault()
    const handle = e.currentTarget as HTMLElement
    const viewport = handle.parentElement
    if (!viewport) return
    try {
      handle.setPointerCapture(e.pointerId)
    } catch {
      // synthetic pointers (tests) have no capturable pointer id
    }
    const rect = viewport.getBoundingClientRect()
    splitDragging = true
    splitCancel = false
    const onMove = (ev: PointerEvent) => {
      if (rect.width <= 0) return
      const raw = ((ev.clientX - rect.left) / rect.width) * 100
      if (raw < 6 || raw > 94) {
        splitCancel = true
        splitRatio = raw < 6 ? 15 : 85
      } else {
        splitCancel = false
        splitRatio = Math.min(85, Math.max(15, raw))
      }
      if (!splitRaf) {
        splitRaf = requestAnimationFrame(() => {
          splitRaf = 0
          if (!splitCancel) void send({ type: 'setSplitRatio', ratio: Math.round(splitRatio) })
        })
      }
    }
    const onUp = () => {
      window.removeEventListener('pointermove', onMove)
      window.removeEventListener('pointerup', onUp)
      window.removeEventListener('pointercancel', onUp)
      if (splitRaf) {
        cancelAnimationFrame(splitRaf)
        splitRaf = 0
      }
      splitDragging = false
      if (splitCancel) {
        splitCancel = false
        void send({ type: 'unsplit' })
      } else {
        void send({ type: 'setSplitRatio', ratio: Math.round(splitRatio) })
      }
    }
    window.addEventListener('pointermove', onMove)
    window.addEventListener('pointerup', onUp)
    window.addEventListener('pointercancel', onUp)
  }

  function resetSplitRatio() {
    splitRatio = 50
    void send({ type: 'setSplitRatio', ratio: 50 })
  }

  function onWindowPointerDown(e: PointerEvent) {
    if (!tabMenu && !newTabMenu) return
    const target = e.target as HTMLElement | null
    if (!target?.closest('.tab-menu')) {
      tabMenu = null
      newTabMenu = null
    }
  }

  function control(action: WindowAction) {
    void send({ type: 'windowControl', action })
  }

  // Any tab-strip action first closes an open panel. Always tell the shell
  // too: e.g. clicking the already-active tab does not trigger a shell
  // activation, so without `setOverlay(false)` the content browser would stay
  // hidden behind the closed panel.
  function dismissPanel() {
    closePanel()
  }

  function selectTab(id: number) {
    dismissPanel()
    if (id !== activeId) void send({ type: 'activateTab', tabId: id })
  }

  function closeTab(id: number) {
    dismissPanel()
    void send({ type: 'closeTab', tabId: id })
  }

  function addTab() {
    dismissPanel()
    void send({ type: 'newTab' })
  }

  function toggleShield() {
    if (canToggleShield) void send({ type: 'toggleShield' })
  }

  function setShieldEnabled(enabled: boolean) {
    adblockEnabled = enabled
    void send({ type: 'setShieldEnabled', enabled })
  }

  function setPrivacy(cookies: boolean, dnt: boolean) {
    thirdPartyCookies = cookies
    sendDnt = dnt
    void send({ type: 'setPrivacy', thirdPartyCookies: cookies, sendDnt: dnt })
  }

  function updateUi(patch: Partial<UiState>) {
    ui = { ...ui, ...patch }
    void send({ type: 'updateUi', ui })
  }

  function resetUi() {
    updateUi({ ...DEFAULT_UI })
  }

  function openSupport() {
    supportCopied = ''
    dismissPanel()
    void send({ type: 'newTab', url: DONATE_URL })
  }

  function copySupportAddress(kind: 'btc' | 'eth') {
    const text = SUPPORT_ADDRESSES[kind]
    copyText(text, () => {
      supportCopied = kind
      if (supportCopiedTimer) clearTimeout(supportCopiedTimer)
      supportCopiedTimer = setTimeout(() => {
        if (supportCopied === kind) supportCopied = ''
      }, 1600)
    })
  }

  // The "⋮" button opens the menu popup (a separate small window anchored to
  // the button); Settings / Widgets / About in that menu open the Settings
  // dialog. Clicking "⋮" while the menu is open closes it (the popup loses
  // activation first, hence the short guard against re-opening on the click).
  function toggleMenu() {
    if (performance.now() - lastMenuClosedAt < 250) return
    const el = moreBtnEl
    if (!el) return
    const rect = el.getBoundingClientRect()
    menuOpen = true
    void send({
      type: 'toggleMenu',
      anchor: {
        x: Math.round(rect.left),
        y: Math.round(rect.top),
        width: Math.round(rect.width),
        height: Math.round(rect.height),
      },
    })
  }

  function bookmarksButtonRect(): DOMRect | null {
    for (const el of [bookmarksBtnEl, bookmarksToolBtnEl]) {
      if (!el) continue
      const rect = el.getBoundingClientRect()
      if (rect.width > 0 && rect.height > 0) return rect
    }
    return null
  }

  function toggleBookmarksPanel() {
    if (performance.now() - lastBookmarksClosedAt < 250) return
    const rect = bookmarksButtonRect()
    if (!rect) return
    bookmarksOpen = true
    void send({
      type: 'toggleBookmarksPanel',
      anchor: {
        x: Math.round(rect.left),
        y: Math.round(rect.top),
        width: Math.round(rect.width),
        height: Math.round(rect.height),
      },
    })
  }

  function toggleOn(id: SettingId | undefined): boolean {
    if (id === 'adblockEnabled') return adblockEnabled
    if (id === 'thirdPartyCookies') return thirdPartyCookies
    if (id === 'sendDnt') return sendDnt
    if (id === 'sidebarShieldWidget') return ui.sidebarShieldWidget
    if (id === 'showNewTabButton') return ui.showNewTabButton
    if (id === 'newTabButtonBottom') return ui.newTabButtonBottom
    if (id === 'alwaysShowTabClose') return ui.alwaysShowTabClose
    if (id === 'showSupportButton') return ui.showSupportButton
    return false
  }

  function toggleSetting(id: SettingId | undefined) {
    if (id === 'adblockEnabled') setShieldEnabled(!adblockEnabled)
    else if (id === 'thirdPartyCookies') setPrivacy(!thirdPartyCookies, sendDnt)
    else if (id === 'sendDnt') setPrivacy(thirdPartyCookies, !sendDnt)
    else if (id === 'sidebarShieldWidget') updateUi({ sidebarShieldWidget: !ui.sidebarShieldWidget })
    else if (id === 'showNewTabButton') updateUi({ showNewTabButton: !ui.showNewTabButton })
    else if (id === 'newTabButtonBottom') updateUi({ newTabButtonBottom: !ui.newTabButtonBottom })
    else if (id === 'alwaysShowTabClose') updateUi({ alwaysShowTabClose: !ui.alwaysShowTabClose })
    else if (id === 'showSupportButton') updateUi({ showSupportButton: !ui.showSupportButton })
  }

  function closePanel() {
    if (panel === 'none') return
    panel = 'none'
    void send({ type: 'setOverlay', visible: false })
  }

  function onOverlayDown(e: PointerEvent) {
    // Clicking the dimmed backdrop outside the dialog closes Settings.
    if (e.target === e.currentTarget) closePanel()
  }

  function pickSettingsTab(id: SettingsTab) {
    settingsTab = id
    settingsQuery = ''
  }

  function settingNumber(id: SettingId | undefined): number {
    if (id === 'sidebarWidth') return ui.sidebarWidth
    if (id === 'toolbarHeight') return ui.toolbarHeight
    if (id === 'tabHeight') return ui.tabHeight
    return 0
  }

  function setSettingNumber(id: SettingId | undefined, value: number) {
    if (id === 'sidebarWidth') updateUi({ sidebarWidth: value })
    else if (id === 'toolbarHeight') updateUi({ toolbarHeight: value })
    else if (id === 'tabHeight') updateUi({ tabHeight: value })
  }

  function onSettingsKeydown(e: KeyboardEvent) {
    if (e.key !== 'Escape') return
    e.stopPropagation()
    if (settingsQuery) settingsQuery = ''
    else closePanel()
  }

  function focusOmnibox() {
    omniboxEl?.focus()
    omniboxEl?.select()
  }

  function onOmniboxFocus(e: FocusEvent) {
    editing = true
    omniboxValue = activeTab && activeTab.url !== NEWTAB_URL && activeTab.url !== DONATE_URL ? activeTab.url : ''
    const input = e.currentTarget as HTMLInputElement
    queueMicrotask(() => input.select())
  }

  function onOmniboxInput(e: Event) {
    editing = true
    omniboxValue = (e.currentTarget as HTMLInputElement).value
  }

  function onOmniboxBlur() {
    editing = false
  }

  function onOmniboxKeydown(e: KeyboardEvent) {
    if (e.key === 'Escape') {
      editing = false
      ;(e.currentTarget as HTMLInputElement).blur()
    }
  }

  function submitOmnibox(e: SubmitEvent) {
    e.preventDefault()
    const value = (editing ? omniboxValue : (activeTab?.url ?? '')).trim()
    editing = false
    omniboxEl?.blur()
    dismissPanel()
    if (value) void send({ type: 'navigate', url: value })
  }

  // Drag regions: wait for a small pointer movement before handing the drag
  // to the native window-move loop, so plain clicks and double-clicks
  // (maximise) still work inside the web view.
  function startDrag(e: PointerEvent) {
    if (e.button !== 0) return
    const target = e.target as HTMLElement | null
    if (target?.closest('button, input, form, .tab, a, label')) return
    const startX = e.clientX
    const startY = e.clientY
    const onMove = (ev: PointerEvent) => {
      if (Math.hypot(ev.clientX - startX, ev.clientY - startY) < 5) return
      cleanup()
      control('dragStart')
    }
    const cleanup = () => {
      window.removeEventListener('pointermove', onMove)
      window.removeEventListener('pointerup', cleanup)
      window.removeEventListener('pointercancel', cleanup)
    }
    window.addEventListener('pointermove', onMove)
    window.addEventListener('pointerup', cleanup)
    window.addEventListener('pointercancel', cleanup)
  }

  function glyphFor(tab: TabInfo): string {
    if (tab.url === NEWTAB_URL) return '✦'
    if (tab.url === DONATE_URL) return '♥'
    const source = tab.title && tab.title !== tab.url ? tab.title : tab.url
    const ch = source.replace(/^https?:\/\/(www\.)?/, '').trim().charAt(0)
    return ch ? ch.toUpperCase() : '·'
  }

  function labelFor(tab: TabInfo): string {
    // The shell stores the built-in new-tab and support titles in English;
    // always show the localized label for the internal URLs.
    if (tab.url === NEWTAB_URL) return t('New tab')
    if (tab.url === DONATE_URL) return t('Support Bam')
    if (tab.title && tab.title !== tab.url && tab.title !== NEWTAB_URL) return tab.title
    return tab.url.replace(/^https?:\/\//, '').replace(/\/$/, '')
  }
</script>

{#snippet supportHeartIcon()}
  <svg viewBox="0 0 24 24" width="16" height="16" aria-hidden="true">
    <path d="M12 20.8c-.3 0-.6-.1-.8-.3C6.7 16.6 3.4 13.3 3.4 9.4 3.4 6.9 5.3 5 7.7 5c1.5 0 2.9.8 3.6 2 .7-1.2 2.1-2 3.6-2 2.4 0 4.3 1.9 4.3 4.4 0 3.9-3.3 7.2-7.8 11.1-.2.2-.5.3-.8.3z" fill="currentColor" />
    <path d="M7.6 6.8c-1.1.2-1.9 1.1-1.9 2.3 0 .3.2.5.5.5s.5-.2.5-.5c0-.7.5-1.2 1.1-1.3.3 0 .5-.3.4-.6-.1-.2-.3-.4-.6-.4z" fill="#ffffff" opacity="0.34" />
  </svg>
{/snippet}

{#snippet navIcon(name: string)}
  {#if name === 'general'}
    <svg viewBox="0 0 16 16" width="16" height="16" aria-hidden="true"><path d="M2 4.5h5M10.5 4.5h3.5M2 11.5h2.5M8 11.5h6" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" /><circle cx="8.8" cy="4.5" r="1.6" fill="none" stroke="currentColor" stroke-width="1.4" /><circle cx="6.2" cy="11.5" r="1.6" fill="none" stroke="currentColor" stroke-width="1.4" /></svg>
  {:else if name === 'appearance'}
    <svg viewBox="0 0 16 16" width="16" height="16" aria-hidden="true"><rect x="2" y="2.6" width="12" height="10.8" rx="2" fill="none" stroke="currentColor" stroke-width="1.4" /><path d="M2 6.1h12M5.9 6.1v7.3" stroke="currentColor" stroke-width="1.4" /></svg>
  {:else if name === 'widgets'}
    <svg viewBox="0 0 16 16" width="16" height="16" aria-hidden="true"><rect x="2" y="2" width="5" height="5" rx="1.4" fill="none" stroke="currentColor" stroke-width="1.4" /><rect x="9" y="2" width="5" height="5" rx="1.4" fill="none" stroke="currentColor" stroke-width="1.4" /><rect x="2" y="9" width="5" height="5" rx="1.4" fill="none" stroke="currentColor" stroke-width="1.4" /><rect x="9" y="9" width="5" height="5" rx="1.4" fill="none" stroke="currentColor" stroke-width="1.4" /></svg>
  {:else if name === 'transfer'}
    <svg viewBox="0 0 16 16" width="16" height="16" aria-hidden="true"><path d="M2.4 5.4h9.2M9 2.8l2.6 2.6L9 8M13.6 10.6H4.4M7 8l-2.6 2.6L7 13.2" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" /></svg>
  {:else if name === 'search'}
    <svg viewBox="0 0 16 16" width="16" height="16" aria-hidden="true"><circle cx="7.1" cy="7.1" r="4.3" fill="none" stroke="currentColor" stroke-width="1.4" /><path d="M10.4 10.4l3.2 3.2" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" /></svg>
  {:else if name === 'privacy'}
    <svg viewBox="0 0 16 16" width="16" height="16" aria-hidden="true"><rect x="3.4" y="7" width="9.2" height="6.6" rx="1.8" fill="none" stroke="currentColor" stroke-width="1.4" /><path d="M5.4 7V5.2a2.6 2.6 0 0 1 5.2 0V7" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" /></svg>
  {:else if name === 'shortcuts'}
    <svg viewBox="0 0 16 16" width="16" height="16" aria-hidden="true"><rect x="1.8" y="3.8" width="12.4" height="8.4" rx="2" fill="none" stroke="currentColor" stroke-width="1.4" /><path d="M4.4 6.5h1M7.5 6.5h1M10.6 6.5h1M5.2 9.6h5.6" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" /></svg>
  {:else if name === 'language'}
    <svg viewBox="0 0 16 16" width="16" height="16" aria-hidden="true"><circle cx="8" cy="8" r="6" fill="none" stroke="currentColor" stroke-width="1.4" /><path d="M2.4 8h11.2M8 2a9.5 9.5 0 0 1 0 12M8 2a9.5 9.5 0 0 0 0 12" fill="none" stroke="currentColor" stroke-width="1.3" /></svg>
  {:else if name === 'help'}
    <svg viewBox="0 0 16 16" width="16" height="16" aria-hidden="true"><path d="M3 2.8h7.4A2.6 2.6 0 0 1 13 5.4v7.8H5.2A2.2 2.2 0 0 0 3 15.4V2.8z" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linejoin="round" /><path d="M5.2 13.2H13" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" /></svg>
  {:else if name === 'about'}
    <svg viewBox="0 0 16 16" width="16" height="16" aria-hidden="true"><circle cx="8" cy="8" r="6" fill="none" stroke="currentColor" stroke-width="1.4" /><path d="M8 7.4v3.4M8 5.2h.01" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" /></svg>
  {/if}
{/snippet}

<div
  class="shell"
  class:side-right={sideRight}
  class:side-left={sideLeft}
  class:top={tabsOnTop}
  class:narrow={!tabsOnTop && ui.sidebarWidth < 240}
  class:resizing={resizingSidebar}
  class:always-close={ui.alwaysShowTabClose}
  class:fullscreen
  inert={welcomeOpen}
  style={shellStyle}
>
  <aside class="sidebar">
    <div
      class="brand-row"
      role="presentation"
      onpointerdown={startDrag}
      ondblclick={() => control('maximizeToggle')}
    >
      <div class="brand">
        <img class="brand-icon" src="./bam-icon.png" alt="" aria-hidden="true" draggable="false" />
        <span class="brand-name">Bam</span>
        {#if ephemeral}
          <span
            class="ephemeral-pill"
            title={t('Ephemeral profile — changes are discarded when Bam closes')}
          >{t('Ephemeral')}</span>
        {/if}
      </div>
    </div>

    {#if ui.showNewTabButton && (tabsOnTop || !ui.newTabButtonBottom)}
      <button class="new-tab" onclick={addTab} oncontextmenu={onNewTabContextMenu} title={t('New tab (Ctrl+T)')} aria-label={t('New tab')}>
        <svg viewBox="0 0 16 16" width="14" height="14"><path d="M8 3.2v9.6M3.2 8h9.6" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" /></svg>
        <span>{t('New tab')}</span>
        <kbd dir="ltr">Ctrl T</kbd>
      </button>
    {/if}

    <div class="section-label">{t('Tabs')}</div>

    <nav
      class="tabs"
      class:strip-drop={stripDrop}
      aria-label={t('Open tabs')}
      onpointerdown={startDrag}
      ondblclick={() => control('maximizeToggle')}
      ondragover={onStripDragOver}
      ondrop={onStripDrop}
    >
      {#each tabs as tab (tab.id)}
        <div
          class="tab"
          class:active={tab.id === activeId}
          class:suspended={tab.suspended}
          class:split-second={split?.second === tab.id}
          class:split-primary={!!split && tab.id === activeId}
          class:dragging={dragTabId === tab.id}
          class:drop-left={dropTarget?.tabId === tab.id && dropTarget.zone === 'left'}
          class:drop-right={dropTarget?.tabId === tab.id && dropTarget.zone === 'right'}
          class:drop-before={dropTarget?.tabId === tab.id &&
            dropTarget.zone === 'mid' &&
            dropTarget.before}
          class:drop-after={dropTarget?.tabId === tab.id &&
            dropTarget.zone === 'mid' &&
            !dropTarget.before}
          draggable="true"
          role="tab"
          aria-selected={tab.id === activeId}
          tabindex="0"
          onclick={() => selectTab(tab.id)}
          onkeydown={(e) => (e.key === 'Enter' || e.key === ' ') && selectTab(tab.id)}
          ondragstart={(e) => onTabDragStart(e, tab.id)}
          ondragover={(e) => onTabDragOver(e, tab.id)}
          ondrop={(e) => onTabDrop(e, tab.id)}
          ondragend={onTabDragEnd}
          oncontextmenu={(e) => onTabContextMenu(e, tab.id)}
        >
          <span class="tab-glyph" class:spinning={tab.loading} aria-hidden="true">{glyphFor(tab)}</span>
          <span class="tab-title">{labelFor(tab)}</span>
          <button
            class="tab-close"
            aria-label={t('Close {title}', { title: labelFor(tab) })}
            onclick={(e) => {
              e.stopPropagation()
              closeTab(tab.id)
            }}
          >
            <svg viewBox="0 0 12 12" width="10" height="10"><path d="M2.8 2.8l6.4 6.4M9.2 2.8L2.8 9.2" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" /></svg>
          </button>
        </div>
      {/each}
    </nav>

    <div class="sidebar-spacer" onpointerdown={startDrag} role="presentation"></div>

    {#if ui.showNewTabButton && !tabsOnTop && ui.newTabButtonBottom}
      <button class="new-tab new-tab-bottom" onclick={addTab} oncontextmenu={onNewTabContextMenu} title={t('New tab (Ctrl+T)')} aria-label={t('New tab')}>
        <svg viewBox="0 0 16 16" width="14" height="14"><path d="M8 3.2v9.6M3.2 8h9.6" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" /></svg>
        <span>{t('New tab')}</span>
        <kbd dir="ltr">Ctrl T</kbd>
      </button>
    {/if}

    {#if !tabsOnTop || ui.sidebarShieldWidget}
      <div class="sidebar-footer">
        {#if ui.sidebarShieldWidget}
          <button
            class="shield-card"
            class:off={!shieldOn}
            disabled={!canToggleShield}
            title={canToggleShield
              ? shieldOn
                ? t('Pause shield on this site')
                : t('Enable shield on this site')
              : t('Shield')}
            onclick={toggleShield}
          >
            <span class="shield-icon" aria-hidden="true">
              <svg viewBox="0 0 16 16" width="15" height="15"><path d="M8 1.6l5 1.9v4.3c0 3-2.1 5.2-5 6.6-2.9-1.4-5-3.6-5-6.6V3.5l5-1.9z" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linejoin="round" /></svg>
            </span>
            <span class="shield-text">
              <span class="shield-title">{t('Shield')}</span>
              <span class="shield-sub">
                {#if !adblockEnabled}
                  {t('Shield paused')}
                {:else if shieldOn}
                  {t('Blocked requests: {n}', { n: blocked })}
                {:else}
                  {t('Paused on this site')}
                {/if}
              </span>
            </span>
            <span class="switch" aria-hidden="true"><span class="switch-knob"></span></span>
          </button>
        {/if}
        {#if !tabsOnTop}
          <div class="sidebar-actions">
            <button
              bind:this={bookmarksBtnEl}
              class="bookmarks-corner-btn"
              class:active={bookmarksOpen}
              aria-label={t('Bookmarks')}
              aria-haspopup="dialog"
              aria-expanded={bookmarksOpen}
              title={t('Bookmarks (Ctrl+B)')}
              onclick={toggleBookmarksPanel}
            >
              <svg viewBox="0 0 16 16" width="16" height="16"><path d="M4 2.2h8a1 1 0 0 1 1 1v10.6l-5-3.1-5 3.1V3.2a1 1 0 0 1 1-1z" fill={bookmarksOpen ? 'currentColor' : 'none'} stroke="currentColor" stroke-width="1.4" stroke-linejoin="round" /></svg>
            </button>
            {#if ui.showSupportButton}
              <button
                class="support-corner-btn"
                aria-label={t('Support Bam')}
                title={t('Support Bam')}
                onclick={openSupport}
              >
                {@render supportHeartIcon()}
              </button>
            {/if}
          </div>
        {/if}
      </div>
    {/if}
  </aside>

  <!-- WAI-ARIA window splitter: a focusable separator with pointer + arrow-key resizing. -->
  <!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
  <div
    class="sidebar-resizer"
    class:active={resizingSidebar}
    role="separator"
    aria-orientation="vertical"
    aria-label={t('Resize sidebar')}
    aria-valuemin={UI_LIMITS.sidebarWidth.min}
    aria-valuemax={UI_LIMITS.sidebarWidth.max}
    aria-valuenow={ui.sidebarWidth}
    tabindex="0"
    title={t('Drag to resize the sidebar — double-click to reset')}
    onpointerdown={onSidebarResizeDown}
    onpointermove={onSidebarResizeMove}
    onpointerup={onSidebarResizeUp}
    onpointercancel={onSidebarResizeUp}
    ondblclick={resetSidebarWidth}
    onkeydown={onSidebarResizeKey}
  ></div>

  <section class="main">
    <header
      class="toolbar"
      role="presentation"
      onpointerdown={startDrag}
      ondblclick={() => control('maximizeToggle')}
    >
      <div class="nav-group">
        {#if tabsOnTop}
          <button
            bind:this={bookmarksToolBtnEl}
            class="nav-btn bookmarks-top-btn"
            class:active={bookmarksOpen}
            aria-label={t('Bookmarks')}
            aria-haspopup="dialog"
            aria-expanded={bookmarksOpen}
            title={t('Bookmarks (Ctrl+B)')}
            onclick={toggleBookmarksPanel}
          >
            <svg viewBox="0 0 16 16" width="15" height="15"><path d="M4 2.2h8a1 1 0 0 1 1 1v10.6l-5-3.1-5 3.1V3.2a1 1 0 0 1 1-1z" fill={bookmarksOpen ? 'currentColor' : 'none'} stroke="currentColor" stroke-width="1.4" stroke-linejoin="round" /></svg>
          </button>
          {#if ui.showSupportButton}
            <button
              class="nav-btn support-top-btn"
              aria-label={t('Support Bam')}
              title={t('Support Bam')}
              onclick={openSupport}
            >
              {@render supportHeartIcon()}
            </button>
          {/if}
        {/if}
        <button class="nav-btn" aria-label={t('Back')} disabled={isNewTab} onclick={() => send({ type: 'back' })}>
          <svg viewBox="0 0 16 16" width="15" height="15"><path d="M9.8 3.4L5.2 8l4.6 4.6" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" /></svg>
        </button>
        <button class="nav-btn" aria-label={t('Forward')} disabled={isNewTab} onclick={() => send({ type: 'forward' })}>
          <svg viewBox="0 0 16 16" width="15" height="15"><path d="M6.2 3.4L10.8 8l-4.6 4.6" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" /></svg>
        </button>
        {#if loading}
          <button class="nav-btn" aria-label={t('Stop')} onclick={() => send({ type: 'stop' })}>
            <svg viewBox="0 0 16 16" width="13" height="13"><path d="M4.2 4.2l7.6 7.6M11.8 4.2l-7.6 7.6" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" /></svg>
          </button>
        {:else}
          <button class="nav-btn" aria-label={t('Reload')} disabled={isNewTab} onclick={() => send({ type: 'reload' })}>
            <svg viewBox="0 0 16 16" width="14" height="14"><path d="M13 8a5 5 0 1 1-1.5-3.6M13 2.6v2.9h-2.9" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" /></svg>
          </button>
        {/if}
      </div>

      <form class="omnibox" role="search" onsubmit={submitOmnibox}>
        <span class="omni-dot" aria-hidden="true"></span>
        <input
          bind:this={omniboxEl}
          class="omni-input"
          type="text"
          aria-label={t('Address and search')}
          placeholder={t('Search or enter address')}
          spellcheck="false"
          autocomplete="off"
          value={inputValue}
          onfocus={onOmniboxFocus}
          oninput={onOmniboxInput}
          onblur={onOmniboxBlur}
          onkeydown={onOmniboxKeydown}
        />
        <span class="omni-key" dir="ltr">Ctrl L</span>
      </form>

      <div class="tool-group">
        <button
          class="tool-btn"
          class:on={isBookmarked}
          aria-label={t('Bookmark this page')}
          aria-pressed={isBookmarked}
          title={isBookmarked ? t('Remove bookmark') : t('Bookmark this page')}
          disabled={isNewTab}
          onclick={() => send({ type: 'toggleBookmark' })}
        >
          <svg viewBox="0 0 16 16" width="15" height="15"><path d="M8 1.9l1.9 3.9 4.3.6-3.1 3 .7 4.3L8 11.7l-3.8 2 .7-4.3-3.1-3 4.3-.6L8 1.9z" fill={isBookmarked ? 'currentColor' : 'none'} stroke="currentColor" stroke-width="1.3" stroke-linejoin="round" /></svg>
        </button>
        <button
          class="tool-btn"
          class:on={shieldOn}
          class:off={!shieldOn}
          aria-label={t('Shield')}
          title={t('Pause / enable the shield on this site')}
          onclick={toggleShield}
        >
          <svg viewBox="0 0 16 16" width="15" height="15"><path d="M8 1.6l5 1.9v4.3c0 3-2.1 5.2-5 6.6-2.9-1.4-5-3.6-5-6.6V3.5l5-1.9z" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linejoin="round" /></svg>
        </button>
        {#each extensions.filter((ext) => ext.enabled) as ext (ext.id)}
          <button
            class="tool-btn ext-tool-btn"
            aria-label={ext.name}
            title={ext.popup ? ext.name : t('{name} — manage extensions', { name: ext.name })}
            onclick={(e) => onExtensionIconClick(ext, e)}
          >
            {#if ext.icon}
              <img class="ext-tool-icon" src={ext.icon} alt="" draggable="false" />
            {:else}
              <span class="ext-tool-letter" aria-hidden="true">{extensionIconLetter(ext)}</span>
            {/if}
            {#if ext.badge}
              <span class="tool-badge ext-badge" aria-hidden="true">{ext.badge.slice(0, 4)}</span>
            {/if}
          </button>
        {/each}
        <button
          bind:this={moreBtnEl}
          class="tool-btn"
          class:active={menuOpen}
          aria-label={t('Menu')}
          aria-haspopup="menu"
          aria-expanded={menuOpen}
          title={t('Menu')}
          onclick={toggleMenu}
        >
          <svg viewBox="0 0 16 16" width="15" height="15"><circle cx="8" cy="3.6" r="1.3" fill="currentColor" /><circle cx="8" cy="8" r="1.3" fill="currentColor" /><circle cx="8" cy="12.4" r="1.3" fill="currentColor" /></svg>
          {#if blocked > 0 && !ui.sidebarShieldWidget}
            <span class="tool-badge" aria-hidden="true">{blocked > 99 ? '99+' : blocked}</span>
          {/if}
        </button>
      </div>
    </header>

    <main class="viewport">
      {#if panel === 'settings'}
        <div class="settings-overlay" role="presentation" onpointerdown={onOverlayDown}>
          <div class="settings-window" role="dialog" aria-modal="true" aria-label={t('Settings')}>
            <div class="settings-panel">
          <aside class="set-nav">
            <div class="set-search">
              <svg viewBox="0 0 16 16" width="15" height="15" aria-hidden="true"><circle cx="7.2" cy="7.2" r="4.2" fill="none" stroke="currentColor" stroke-width="1.4" /><path d="M10.4 10.4l3 3" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" /></svg>
              <input
                class="set-search-input"
                type="text"
                placeholder={t('Search settings')}
                aria-label={t('Search settings')}
                spellcheck="false"
                autocomplete="off"
                bind:value={settingsQuery}
                onkeydown={onSettingsKeydown}
              />
              {#if settingsQuery}
                <button class="set-search-clear" aria-label={t('Clear search')} onclick={() => (settingsQuery = '')}>×</button>
              {/if}
            </div>
            <nav class="set-nav-list" aria-label={t('Settings sections')}>
              {#each primaryNav as nav (nav.id)}
                <button
                  class="set-nav-item"
                  class:active={!searching && settingsTab === nav.id}
                  aria-current={!searching && settingsTab === nav.id ? 'page' : undefined}
                  onclick={() => pickSettingsTab(nav.id)}
                >
                  {@render navIcon(nav.icon)}
                  <span>{t(nav.label)}</span>
                </button>
              {/each}
              <div class="set-nav-sep" role="presentation"></div>
              {#each secondaryNav as nav (nav.id)}
                <button
                  class="set-nav-item"
                  class:active={!searching && settingsTab === nav.id}
                  aria-current={!searching && settingsTab === nav.id ? 'page' : undefined}
                  onclick={() => pickSettingsTab(nav.id)}
                >
                  {@render navIcon(nav.icon)}
                  <span>{t(nav.label)}</span>
                </button>
              {/each}
            </nav>
          </aside>

          <section class="set-content">
            <button class="panel-close set-close" aria-label={t('Close settings')} title={t('Close (Esc)')} onclick={closePanel}>
              <svg viewBox="0 0 16 16" width="14" height="14"><path d="M3.5 3.5l9 9M12.5 3.5l-9 9" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" /></svg>
            </button>
            <div class="set-scroll">
              <div class="set-inner">
                <h2 class="set-title">{settingsTitle}</h2>
                {#if !searching && settingsTab === 'transfer'}
                  {#if transferStatus}
                    <div class="transfer-banner" class:ok={transferStatus.ok} class:bad={!transferStatus.ok} role="status">
                      <span class="transfer-banner-text">{localizeBackendMessage(transferStatus.message)}</span>
                      {#if transferStatus.path}
                        <span class="transfer-banner-path" title={transferStatus.path}>{transferStatus.path}</span>
                      {/if}
                      <button class="transfer-banner-close" aria-label={t('Dismiss notification')} onclick={dismissTransferStatus}>×</button>
                    </div>
                  {/if}
                  {#if transferError}
                    <div class="transfer-error" role="alert">{transferError}</div>
                  {/if}

                  <h3 class="set-group">{t('Settings key')}</h3>
                  <div class="set-card">
                    <div class="transfer-block">
                      <div class="set-row-text">
                        <span class="set-row-label">{t('Light key — settings, layout, paused sites, bookmarks and open tabs')}</span>
                        <span class="set-row-hint">{t('A small .bam file without cookies or passwords. Applied immediately, no restart needed.')}</span>
                      </div>
                      <div class="widget-actions">
                        <button class="btn" onclick={pickExportKey}>{t('Export key…')}</button>
                        <button class="btn" onclick={pickImportKey}>{t('Import key…')}</button>
                      </div>
                    </div>
                    {#if transferPreview && transferPreview.kind === 'key'}
                      <div class="transfer-preview">
                        <div class="transfer-preview-head">
                          <span class="transfer-file" title={transferPreview.path}>{transferPreview.fileName}</span>
                          <span class="set-status ok">{t('Bam {version}', { version: transferPreview.appVersion })}</span>
                        </div>
                        <div class="transfer-meta">
                          <span>{formatTransferDate(transferPreview.createdAt)}</span>
                          <span>{t('Tabs: {n}', { n: transferPreview.counts.tabs })}</span>
                          <span>{t('Paused sites: {n}', { n: transferPreview.counts.pausedSites })}</span>
                          {#if transferPreview.contents.includes('bookmarks')}
                            <span>{t('bookmarks')}</span>
                          {/if}
                          {#if layoutLabel(transferPreview.layout)}
                            <span>{layoutLabel(transferPreview.layout)}</span>
                          {/if}
                        </div>
                        {#if transferPreview.tabTitles.length}
                          <div class="transfer-tabs">
                            {#each transferPreview.tabTitles as title, index (index)}
                              <span class="transfer-tab" title={title}>{title}</span>
                            {/each}
                          </div>
                        {/if}
                        <div class="transfer-options">
                          <label class="transfer-check">
                            <input type="checkbox" bind:checked={keyApplySettings} />
                            {t('Apply settings, layout and Shield')}
                          </label>
                          {#if transferPreview.contents.includes('bookmarks')}
                            <label class="transfer-check">
                              <input type="checkbox" bind:checked={keyApplyBookmarks} />
                              {t("Replace bookmarks with the key's bookmarks")}
                            </label>
                          {/if}
                          <label class="transfer-check">
                            <input type="checkbox" bind:checked={keyOpenTabs} />
                            {t('Open tabs from the key')}
                          </label>
                          <div class="transfer-radio" class:disabled={!keyOpenTabs}>
                            <label class="transfer-check">
                              <input type="radio" name="key-tabs-mode" value="add" bind:group={keyTabsMode} disabled={!keyOpenTabs} />
                              {t('Add to current tabs')}
                            </label>
                            <label class="transfer-check">
                              <input type="radio" name="key-tabs-mode" value="replace" bind:group={keyTabsMode} disabled={!keyOpenTabs} />
                              {t('Replace all current tabs')}
                            </label>
                          </div>
                        </div>
                        <div class="widget-actions">
                          <button class="btn primary" onclick={applyKey}>{t('Apply key')}</button>
                          <button class="btn" onclick={cancelTransfer}>{t('Cancel')}</button>
                        </div>
                      </div>
                    {/if}
                  </div>

                  <h3 class="set-group">{t('Full snapshot')}</h3>
                  <div class="set-card">
                    <div class="transfer-block">
                      <div class="set-row-text">
                        <span class="set-row-label">{t('Everything: settings, tabs, cookies, site storage, history, bookmarks and downloads')}</span>
                        <span class="set-row-hint">
                          {t('The browser closes and reopens to write a consistent snapshot. Cookies contain site logins — the file is always encrypted with the password you enter.')}
                        </span>
                      </div>
                      <div class="transfer-password-row">
                        <input
                          class="transfer-input"
                          type="password"
                          placeholder={t('Password')}
                          aria-label={t('Snapshot password')}
                          autocomplete="off"
                          bind:value={snapshotPassword}
                        />
                      </div>
                      <div class="widget-actions">
                        <button class="btn" onclick={pickExportSnapshot}>{t('Export snapshot…')}</button>
                        <button class="btn" onclick={pickImportSnapshot}>{t('Import snapshot…')}</button>
                      </div>
                    </div>
                    {#if transferPreview && transferPreview.kind === 'snapshot'}
                      <div class="transfer-preview">
                        {#if transferPreview.needsPassword}
                          <div class="transfer-preview-head">
                            <span class="transfer-file" title={transferPreview.path}>{transferPreview.fileName}</span>
                            <span class="set-status">{t('encrypted')}</span>
                          </div>
                          <div class="transfer-meta">
                            <span>{formatTransferDate(transferPreview.createdAt)}</span>
                            <span>{t('Bam {version}', { version: transferPreview.appVersion })}</span>
                            <span>{t('Tabs: {n}', { n: transferPreview.counts.tabs })}</span>
                            <span>{t('Cookies: {n}', { n: transferPreview.counts.cookies })}</span>
                            <span>{t('Storage files: {n}', { n: transferPreview.counts.storageFiles })}</span>
                          </div>
                          <div class="transfer-password-row">
                            <input
                              class="transfer-input"
                              type="password"
                              placeholder={t('Snapshot password')}
                              aria-label={t('Snapshot password')}
                              autocomplete="off"
                              bind:value={snapshotUnlock}
                              onkeydown={(e) => e.key === 'Enter' && unlockSnapshot()}
                            />
                            <button class="btn primary" onclick={unlockSnapshot}>{t('Unlock')}</button>
                            <button class="btn" onclick={cancelTransfer}>{t('Cancel')}</button>
                          </div>
                        {:else}
                          <div class="transfer-preview-head">
                            <span class="transfer-file" title={transferPreview.path}>{transferPreview.fileName}</span>
                            <span class="set-status ok">{t('Bam {version}', { version: transferPreview.appVersion })}</span>
                          </div>
                          <div class="transfer-meta">
                            <span>{formatTransferDate(transferPreview.createdAt)}</span>
                            <span>{t('Tabs: {n}', { n: transferPreview.counts.tabs })}</span>
                            <span>{t('Cookies: {n}', { n: transferPreview.counts.cookies })}</span>
                            <span>{t('Storage files: {n}', { n: transferPreview.counts.storageFiles })}</span>
                            {#if transferPreview.counts.history}
                              <span>{t('history')}</span>
                            {/if}
                            {#if transferPreview.contents.includes('library')}
                              <span>{t('bookmarks, history & downloads')}</span>
                            {/if}
                            {#if layoutLabel(transferPreview.layout)}
                              <span>{layoutLabel(transferPreview.layout)}</span>
                            {/if}
                          </div>
                          {#if transferPreview.tabTitles.length}
                            <div class="transfer-tabs">
                              {#each transferPreview.tabTitles as title, index (index)}
                                <span class="transfer-tab" title={title}>{title}</span>
                              {/each}
                            </div>
                          {/if}
                          <p class="transfer-note">
                            {t("The current profile is backed up to {path} and then replaced by the snapshot. The browser closes and reopens.", { path: 'backups/before-import-…' })}
                          </p>
                          <div class="widget-actions">
                            <button
                              class="btn"
                              class:primary={!transferConfirmImport}
                              class:danger={transferConfirmImport}
                              onclick={confirmImportSnapshot}
                            >
                              {transferConfirmImport ? t('Confirm: replace profile & restart') : t('Import & restart')}
                            </button>
                            <button class="btn" onclick={cancelTransfer}>{t('Cancel')}</button>
                          </div>
                        {/if}
                      </div>
                    {/if}
                  </div>
                {:else if !searching && settingsTab === 'about'}
                  <div class="about-hero">
                    <div class="about-logo">
                      <img src="./bam-logo.png" alt="Bam" draggable="false" />
                    </div>
                    <div class="about-hero-text">
                      <h3>Bam</h3>
                      <span class="about-version">0.1{#if __BAM_DEV__} · Pre-release{/if}</span>
                      <p>{t('Bam is free software built with care. No account, no telemetry, no cloud.')}</p>
                    </div>
                  </div>
                  <div class="set-card about-facts">
                    {#if __BAM_DEV__}
                      <div class="set-row">
                        <div class="set-row-text">
                          <span class="set-row-label">Web engine</span>
                          <span class="set-row-hint">Chromium 156 via CEF 156.7.0</span>
                        </div>
                        <span class="set-status">CEF 156</span>
                      </div>
                    {/if}
                    <div class="set-row">
                      <div class="set-row-text">
                        <span class="set-row-label">{t('Profile')}</span>
                      </div>
                      <div class="about-inline-actions">
                        <button class="btn" onclick={openProfileFolder}>{t('Open profile folder')}</button>
                        <button class="btn" onclick={openLogsFolder}>{t('Open logs folder')}</button>
                      </div>
                    </div>
                  </div>
                  <div class="widget-actions about-actions">
                    <button class="btn" onclick={copyDiagnostics}>{diagnosticsCopied ? t('Diagnostics copied') : t('Copy diagnostics')}</button>
                    <button class="btn" onclick={() => pickSettingsTab('help')}>{t('Help & Guide')}</button>
                    <button class="btn" onclick={() => pickSettingsTab('general')}>{t('Language')}</button>
                    <button class="btn" onclick={openLicenses}>{t('Open-source licenses')}</button>
                  </div>
                  <div class="set-card about-updates">
                    <div class="set-row">
                      <div class="set-row-text">
                        <span class="set-row-label">{t('Updates')}</span>
                        <span class="set-row-hint">{updateStatusText()}</span>
                      </div>
                      <div class="about-inline-actions">
                        {#if updateCanInstall()}
                          <button class="btn primary" onclick={() => send({ type: 'installUpdate' })} disabled={updateBusy()}>{t('Download and install')}</button>
                        {:else}
                          <button class="btn" onclick={() => send({ type: 'checkForUpdates' })} disabled={updateBusy()}>{t('Check for updates')}</button>
                        {/if}
                      </div>
                    </div>
                    {#if updateCanInstall() && updateStatus?.notes}
                      <p class="update-notes">{updateStatus.notes}</p>
                    {/if}
                  </div>
                {:else if !searching && settingsTab === 'help'}
                  <p class="help-intro">{t('docs.intro')}</p>
                  <div class="help-index">
                    {#each HELP_SECTIONS as section (section.id)}
                      <button
                        class="help-chip"
                        onclick={() =>
                          document
                            .getElementById(`help-${section.id}`)
                            ?.scrollIntoView({ behavior: 'smooth', block: 'start' })}
                      >{t(section.titleKey)}</button>
                    {/each}
                  </div>
                  {#each HELP_SECTIONS as section (section.id)}
                    <section class="help-section" id={`help-${section.id}`}>
                      <h3 class="set-group">{t(section.titleKey)}</h3>
                      <div class="set-card help-card">
                        {#each section.blocks as block, i (i)}
                          {#if block.kind === 'p'}
                            <p>{t(block.key)}</p>
                          {:else if block.kind === 'note'}
                            <p class="help-note">{t(block.key)}</p>
                          {:else if block.kind === 'h'}
                            <h4>{t(block.key)}</h4>
                          {:else if block.kind === 'ul'}
                            <ul>
                              {#each block.items as itemKey (itemKey)}
                                <li>{t(itemKey)}</li>
                              {/each}
                            </ul>
                          {/if}
                        {/each}
                      </div>
                    </section>
                  {/each}
                {:else}
                {#if searching && visibleGroups.length === 0}
                  <p class="set-empty">{t('No settings match “{query}”.', { query: settingsQuery.trim() })}</p>
                {/if}
                {#each visibleGroups as group (group.key)}
                  <h3 class="set-group">{t(group.name)}</h3>
                  <div class="set-card">
                    {#each group.items as item (item.label)}
                      {#if item.kind === 'shield'}
                        <div class="shield-widget" class:off={!shieldOn || !adblockEnabled}>
                          <div class="shield-widget-head">
                            <span class="widget-icon" aria-hidden="true">
                              <svg viewBox="0 0 16 16" width="17" height="17"><path d="M8 1.6l5 1.9v4.3c0 3-2.1 5.2-5 6.6-2.9-1.4-5-3.6-5-6.6V3.5l5-1.9z" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linejoin="round" /></svg>
                            </span>
                            <div class="shield-widget-text">
                              <span class="set-row-label">{t(item.label)}</span>
                              <span class="set-row-hint">
                                {#if !adblockEnabled}
                                  {t('Shield is paused everywhere')}
                                {:else if shieldOn}
                                  {t('Blocked requests: {n}', { n: blocked })}
                                {:else}
                                  {t('Paused on this site')}
                                {/if}
                              </span>
                            </div>
                            <span class="pill" class:ok={shieldOn && adblockEnabled}>
                              {#if !adblockEnabled}{t('paused everywhere')}{:else if shieldOn}{t('active')}{:else}{t('paused here')}{/if}
                            </span>
                          </div>
                          <div class="widget-actions">
                            <button class="btn" disabled={!canToggleShield} onclick={toggleShield}>
                              {shieldOn ? t('Pause on this site') : t('Enable on this site')}
                            </button>
                            <button class="btn" onclick={() => setShieldEnabled(!adblockEnabled)}>
                              {adblockEnabled ? t('Pause everywhere') : t('Enable everywhere')}
                            </button>
                            <button class="btn" onclick={pickElement} title={t('Pick an element on the page to hide it (adds a rule to My filters)')}>
                              {t('Block element…')}
                            </button>
                          </div>
                        </div>
                      {:else if item.kind === 'layout'}
                        <div class="layout-picker">
                          <div class="set-row-text">
                            <span class="set-row-label">{t(item.label)}</span>
                            {#if item.hint}
                              <span class="set-row-hint">{t(item.hint)}</span>
                            {/if}
                          </div>
                          <div class="layout-cards" role="radiogroup" aria-label={t(item.label)}>
                            {#each LAYOUT_OPTIONS as option (option.id)}
                              <button
                                type="button"
                                class="layout-card"
                                class:active={ui.sidebarSide === option.id}
                                role="radio"
                                aria-checked={ui.sidebarSide === option.id}
                                onclick={() => updateUi({ sidebarSide: option.id })}
                              >
                                <span class="layout-thumb {option.id}">
                                  <span class="lt-side">
                                    <span class="lt-pill on"></span>
                                    <span class="lt-pill"></span>
                                    <span class="lt-pill short"></span>
                                  </span>
                                  <span class="lt-tool"></span>
                                </span>
                                <span class="layout-card-label">{t(option.label)}</span>
                              </button>
                            {/each}
                          </div>
                        </div>
                      {:else if item.kind === 'theme'}
                        <div class="theme-picker">
                          <div class="set-row-text">
                            <span class="set-row-label">{t(item.label)}</span>
                            {#if item.hint}
                              <span class="set-row-hint">{t(item.hint)}</span>
                            {/if}
                          </div>
                          <div class="theme-line">
                            <span class="theme-caption">{t('Accent color')}</span>
                            <div class="swatches" role="group" aria-label={t('Accent color')}>
                              {#each ACCENT_PRESETS as color (color)}
                                <button
                                  type="button"
                                  class="swatch"
                                  class:active={ui.accentColor.toLowerCase() === color}
                                  style={`--swatch:${color}`}
                                  aria-label={t('Accent {color}', { color })}
                                  aria-pressed={ui.accentColor.toLowerCase() === color}
                                  onclick={() => updateUi({ accentColor: color })}
                                ></button>
                              {/each}
                              <label class="swatch swatch-custom" style={`--swatch:${ui.accentColor}`} title={t('Custom color')}>
                                <input
                                  type="color"
                                  value={ui.accentColor}
                                  aria-label={t('Custom accent color')}
                                  oninput={(e) => updateUi({ accentColor: e.currentTarget.value })}
                                />
                                <span class="swatch-plus" aria-hidden="true">+</span>
                              </label>
                              <code class="theme-hex">{ui.accentColor}</code>
                            </div>
                          </div>
                          <div class="theme-line">
                            <span class="theme-caption">{t('Surface finish')}</span>
                            <div class="finish-cards" role="radiogroup" aria-label={t('Surface finish')}>
                              {#each FINISH_OPTIONS as option (option.id)}
                                <button
                                  type="button"
                                  class="finish-card"
                                  class:active={ui.surfaceStyle === option.id}
                                  role="radio"
                                  aria-checked={ui.surfaceStyle === option.id}
                                  onclick={() => updateUi({ surfaceStyle: option.id })}
                                >
                                  <span class="finish-thumb {option.id}"></span>
                                  <span class="finish-label">{t(option.label)}</span>
                                </button>
                              {/each}
                            </div>
                          </div>
                          {#if ui.surfaceStyle === 'pastel'}
                            <div class="theme-line">
                              <span class="theme-caption">{t('Pastel base')}</span>
                              <div class="segmented theme-seg" role="group" aria-label={t('Pastel base')}>
                                <button class:active={ui.pastelMode === 'light'} onclick={() => updateUi({ pastelMode: 'light' })}>{t('Light')}</button>
                                <button class:active={ui.pastelMode === 'dark'} onclick={() => updateUi({ pastelMode: 'dark' })}>{t('Dark')}</button>
                              </div>
                            </div>
                          {/if}
                        </div>
                      {:else if item.kind === 'search'}
                        <div class="search-picker">
                          <div class="set-row-text">
                            <span class="set-row-label">{t(item.label)}</span>
                            {#if item.hint}
                              <span class="set-row-hint">{t(item.hint)}</span>
                            {/if}
                          </div>
                          <div class="engine-grid" role="radiogroup" aria-label={t(item.label)}>
                            {#each SEARCH_ENGINES as engine (engine.id)}
                              <button
                                type="button"
                                class="engine-card"
                                class:active={searchEngine === engine.id}
                                role="radio"
                                aria-checked={searchEngine === engine.id}
                                onclick={() => chooseSearchEngine(engine.id)}
                              >
                                <span class="engine-badge" aria-hidden="true">{engine.name.charAt(0)}</span>
                                <span class="engine-text">
                                  <span class="engine-name">{engine.name}</span>
                                  <span class="engine-hint">{t(engine.hint)}</span>
                                  <span class="engine-site">{engine.site}</span>
                                </span>
                                <span class="engine-radio" aria-hidden="true"></span>
                              </button>
                            {/each}
                          </div>
                        </div>
                      {:else if item.kind === 'shieldConfig'}
                        <div class="shield-config">
                          <div class="set-row-text">
                            <span class="set-row-label">{t(item.label)}</span>
                            {#if item.hint}
                              <span class="set-row-hint">{t(item.hint)}</span>
                            {/if}
                          </div>
                          {#if shieldConfig.lists.length}
                            <div class="shield-lists" role="group" aria-label={t('Filter lists')}>
                              {#each shieldConfig.lists as list (list.file)}
                                <div class="shield-list-row">
                                  <div class="set-row-text">
                                    <span class="shield-list-title">{t(list.title)}</span>
                                    <span class="set-row-hint">{t(list.hint)}</span>
                                  </div>
                                  <button
                                    class="toggle"
                                    class:on={list.enabled}
                                    role="switch"
                                    aria-checked={list.enabled}
                                    aria-label={t('Enable {title}', { title: list.title })}
                                    onclick={() => toggleShieldList(list.file, !list.enabled)}
                                  >
                                    <span class="toggle-knob"></span>
                                  </button>
                                </div>
                              {/each}
                            </div>
                          {/if}
                          <div class="shield-section">
                            <div class="shield-section-head">
                              <span class="shield-section-title">{t('My filters')}</span>
                              <button class="btn primary" disabled={!customFiltersDirty} onclick={saveCustomFilters}>{t('Save rules')}</button>
                            </div>
                            <textarea
                              class="shield-textarea"
                              rows="6"
                              spellcheck="false"
                              autocomplete="off"
                              placeholder={'||ads.example^\nexample.com##.ad-banner\nexample.com##+js(set-constant, adsEnabled, false)'}
                              aria-label={t('My filters')}
                              bind:value={customFiltersDraft}
                              oninput={() => (customFiltersDirty = customFiltersDraft !== shieldConfig.customFilters)}
                            ></textarea>
                            <span class="set-row-hint">
                              {t('uBlock/AdBlock-compatible rules: network filters ($redirect, $removeparam), cosmetic selectors, procedural filters (:has-text, :upward, :style, :remove) and ##+js(...) scriptlets. Reload a page to apply changes there.')}
                            </span>
                          </div>
                          <div class="shield-section">
                            <div class="shield-section-head">
                              <span class="shield-section-title">{t('Custom filter lists')}</span>
                              <button class="btn" onclick={refreshCustomLists}>{t('Refresh lists')}</button>
                            </div>
                            {#if shieldConfig.customLists.length === 0}
                              <span class="set-row-hint">{t('No custom lists. Add the URL of a filter list (.txt) to load extra rules.')}</span>
                            {:else}
                              <div class="shield-lists" role="group" aria-label={t('Custom filter lists')}>
                                {#each shieldConfig.customLists as list, index (`${list.url}:${index}`)}
                                  <div class="shield-list-row">
                                    <div class="set-row-text">
                                      <span class="shield-list-title shield-list-url" title={list.url}>{list.url}</span>
                                    </div>
                                    <button
                                      class="toggle"
                                      class:on={list.enabled}
                                      role="switch"
                                      aria-checked={list.enabled}
                                      aria-label={t('Enable {url}', { url: list.url })}
                                      onclick={() => toggleCustomList(list.url, !list.enabled)}
                                    >
                                      <span class="toggle-knob"></span>
                                    </button>
                                    <button class="lib-btn danger" title={t('Remove list')} aria-label={t('Remove list')} onclick={() => removeCustomList(list.url)}>×</button>
                                  </div>
                                {/each}
                              </div>
                            {/if}
                            <div class="shield-add-row">
                              <input
                                class="transfer-input shield-url-input"
                                type="url"
                                placeholder="https://example.com/filters.txt"
                                aria-label={t('Custom list URL')}
                                spellcheck="false"
                                autocomplete="off"
                                bind:value={newListUrl}
                                onkeydown={(e) => e.key === 'Enter' && addCustomList()}
                              />
                              <button class="btn" onclick={addCustomList}>{t('Add list')}</button>
                            </div>
                          </div>
                          <div class="shield-section shield-picker-row">
                            <div class="set-row-text">
                              <span class="shield-section-title">{t('Element picker')}</span>
                              <span class="set-row-hint">{t('Click an element on the active page to hide it and add a cosmetic rule to My filters.')}</span>
                            </div>
                            <button class="btn" onclick={pickElement}>{t('Block element…')}</button>
                          </div>
                        </div>
                      {:else if item.kind === 'network'}
                        <div class="network-card">
                          <div class="network-head">
                            <div class="set-row-text">
                              <span class="set-row-label">{t(item.label)}</span>
                              {#if item.hint}
                                <span class="set-row-hint">{t(item.hint)}</span>
                              {/if}
                            </div>
                            <button
                              class="toggle"
                              class:on={network.dohEnabled}
                              role="switch"
                              aria-checked={network.dohEnabled}
                              aria-label={t(item.label)}
                              onclick={() => updateNetwork({ dohEnabled: !network.dohEnabled })}
                            >
                              <span class="toggle-knob"></span>
                            </button>
                          </div>
                          <div class="network-grid">
                            <label class="network-field">
                              <span class="network-caption">{t('DNS-over-HTTPS provider')}</span>
                              <select
                                class="transfer-input network-select"
                                aria-label={t('DNS-over-HTTPS provider')}
                                value={network.dohProvider}
                                disabled={!network.dohEnabled}
                                onchange={(e) => updateNetwork({ dohProvider: e.currentTarget.value as DohProvider })}
                              >
                                <option value="quad9">Quad9</option>
                                <option value="cloudflare">Cloudflare</option>
                                <option value="google">Google</option>
                                <option value="custom">{t('Custom URL')}</option>
                              </select>
                            </label>
                            {#if network.dohEnabled && network.dohProvider === 'custom'}
                              <label class="network-field network-field-wide">
                                <span class="network-caption">{t('Custom DoH URL')}</span>
                                <input
                                  class="transfer-input"
                                  type="url"
                                  data-doh-url="true"
                                  placeholder="https://dns.example/dns-query"
                                  aria-label={t('Custom DoH URL')}
                                  spellcheck="false"
                                  autocomplete="off"
                                  bind:value={dohUrlDraft}
                                  onchange={commitDohUrl}
                                  onblur={commitDohUrl}
                                  onkeydown={(e) => e.key === 'Enter' && commitDohUrl()}
                                />
                              </label>
                            {/if}
                          </div>
                          {#if network.dohEnabled}
                            <label class="transfer-check network-strict">
                              <input type="checkbox" checked={network.dohStrict} onchange={(e) => updateNetwork({ dohStrict: e.currentTarget.checked })} />
                              {t('Strict mode (never fall back to system DNS)')}
                            </label>
                          {/if}
                          {#if networkError}
                            <span class="network-error" role="alert">{networkError}</span>
                          {/if}
                          <div class="network-status" class:ok={network.dohEnabled && networkStatus?.mode === 'doh'} class:bad={networkError !== '' || networkStatus?.mode === 'error'} class:warn={networkStatus?.mode === 'fallback'} role="status">
                            <span class="network-dot" aria-hidden="true"></span>
                            {networkStatusText()}
                          </div>
                          <div class="tor-row">
                            <div class="set-row-text">
                              <span class="set-row-label">{t('Hide my IP with Tor')}</span>
                              <span class="set-row-hint">{t('Route all browser traffic through the Tor network. Slower; sites see a Tor exit IP instead of yours.')}</span>
                            </div>
                            <button
                              class="toggle"
                              class:on={network.torEnabled}
                              role="switch"
                              aria-checked={network.torEnabled}
                              aria-label={t('Hide my IP with Tor')}
                              onclick={() => updateNetwork({ torEnabled: !network.torEnabled })}
                            >
                              <span class="toggle-knob"></span>
                            </button>
                          </div>
                          {#if network.torEnabled}
                            <div class="network-status" class:ok={networkStatus?.torState === 'ready'} class:bad={networkStatus?.torState === 'error'} class:warn={networkStatus?.torState === 'starting'} role="status">
                              <span class="network-dot" aria-hidden="true"></span>
                              {torStatusText()}
                            </div>
                          {/if}
                        </div>
                      {:else if item.kind === 'language'}
                        <div class="language-picker">
                          <div class="set-row-text">
                            <span class="set-row-label">{t(item.label)}</span>
                            {#if item.hint}
                              <span class="set-row-hint">{t(item.hint)}</span>
                            {/if}
                          </div>
                          <div class="language-line">
                            <select
                              class="transfer-input language-select"
                              aria-label={t('Language')}
                              value={i18n.preference}
                              onchange={(e) => chooseLanguage(e.currentTarget.value)}
                            >
                              <option value="system">{t('System default')}</option>
                              {#each LOCALES as locale (locale.code)}
                                <option value={locale.code}>{locale.name}</option>
                              {/each}
                            </select>
                            <span class="language-current">{LOCALES.find((l) => l.code === i18n.code)?.name ?? 'English'}</span>
                          </div>
                        </div>
                      {:else}
                      <div class="set-row">
                        <div class="set-row-text">
                          <span class="set-row-label">{t(item.label)}</span>
                          {#if item.hint}
                            <span class="set-row-hint">{t(item.hint)}</span>
                          {/if}
                        </div>
                        <div class="set-row-control">
                          {#if item.kind === 'range'}
                            <input
                              class="set-range"
                              type="range"
                              aria-label={t(item.label)}
                              min={item.min}
                              max={item.max}
                              step={item.step}
                              value={settingNumber(item.id)}
                              oninput={(e) => setSettingNumber(item.id, Number(e.currentTarget.value))}
                            />
                            <b class="set-value">{settingNumber(item.id)}px</b>
                          {:else if item.kind === 'toggle'}
                            <button
                              class="toggle"
                              class:on={toggleOn(item.id)}
                              role="switch"
                              aria-checked={toggleOn(item.id)}
                              aria-label={t(item.label)}
                              onclick={() => toggleSetting(item.id)}
                            >
                              <span class="toggle-knob"></span>
                            </button>
                          {:else if item.kind === 'status'}
                            <span class="set-status" class:ok={item.tone === 'ok'}>{t(item.status ?? '')}</span>
                          {:else if item.kind === 'action'}
                            <button class="btn" onclick={resetUi}>{t('Reset to defaults')}</button>
                          {:else if item.kind === 'keys'}
                            <span class="keys" dir="ltr">
                              {#each item.keys ?? [] as key (key)}
                                <kbd class="key">{key}</kbd>
                              {/each}
                            </span>
                          {/if}
                        </div>
                      </div>
                      {/if}
                    {/each}
                  </div>
                {/each}
                {#if !searching && settingsTab === 'privacy'}
                  <h3 class="set-group">{t('privacy.summaryTitle')}</h3>
                  <div class="set-card privacy-card">
                    {#if ephemeral}
                      <p class="privacy-ephemeral" role="status">{t('privacy.ephemeralBanner')}</p>
                    {/if}
                    <p class="privacy-lead">{t('privacy.summaryLead')}</p>
                    <div class="privacy-cols">
                      <div>
                        <h4>{t('What Bam does')}</h4>
                        <ul>
                          <li>{t('Shield blocks ads and trackers using bundled filter lists and your own rules.')}</li>
                          <li>{t('Third-party cookies are blocked and tracking opt-out signals (DNT and Global Privacy Control) are sent with requests.')}</li>
                          <li>{t('WebRTC is restricted to proxied/relay candidates so websites cannot read your local or public IP addresses.')}</li>
                          <li>{t('Camera, microphone, geolocation and notification requests are denied by default.')}</li>
                        </ul>
                      </div>
                      <div>
                        <h4>{t('What Bam does not do')}</h4>
                        <ul>
                          <li>{t('No account, no telemetry, no crash reports and no cloud sync.')}</li>
                          <li>{t('No remote favicons: bookmark icons are fetched once and cached locally.')}</li>
                          <li>{t('Bam never uploads your history, bookmarks, downloads or filter rules anywhere.')}</li>
                        </ul>
                      </div>
                    </div>
                    <p class="privacy-limit">{t("DNS-over-HTTPS is handled by Bam's local router (Quad9 by default). It protects DNS queries but does not hide your IP address.")}</p>
                  </div>
                {/if}
                {/if}
              </div>
            </div>
          </section>
            </div>
          </div>
        </div>
      {:else if panel === 'history' || panel === 'downloads'}
        <div class="settings-overlay" role="presentation" onpointerdown={onOverlayDown}>
          <div class="settings-window library-window" role="dialog" aria-modal="true" aria-label={t(panel === 'history' ? 'History' : 'Downloads')}>
            <div class="library-head">
              <h2 class="library-title">
                {panel === 'history' ? t('History') : t('Downloads')}
              </h2>
              <button class="panel-close" aria-label={t('Close')} title={t('Close (Esc)')} onclick={closePanel}>
                <svg viewBox="0 0 16 16" width="14" height="14"><path d="M3.5 3.5l9 9M12.5 3.5l-9 9" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" /></svg>
              </button>
            </div>
            <div class="library-scroll">
              {#if panel === 'history'}
                <div class="library-bar">
                  <input class="library-search" type="text" placeholder={t('Search history')} aria-label={t('Search history')} spellcheck="false" autocomplete="off" bind:value={historySearch} />
                  <span class="library-count">{t('Visits: {n}', { n: historyEntries.length })}</span>
                  <button class="btn" onclick={() => send({ type: 'clearHistory' })}>{t('Clear all')}</button>
                </div>
                {#if groupedHistory.length === 0}
                  <div class="library-empty">
                    <p>{historyEntries.length === 0 ? t('History is empty.') : t('Nothing matches your search.')}</p>
                  </div>
                {:else}
                  {#each groupedHistory as group (group.day)}
                    <div class="lib-group">{group.label}</div>
                    {#each group.items as entry, index (`${entry.visitedAt}:${entry.url}:${index}`)}
                      <div class="lib-row compact">
                        <span class="lib-time">{clockOf(entry.visitedAt)}</span>
                        <button class="lib-main" title={entry.url} onclick={() => openUrl(entry.url)}>
                          <span class="lib-title">{entry.title}</span>
                          <span class="lib-url">{entry.url}</span>
                        </button>
                        <button class="lib-btn danger" title={t('Remove from history')} aria-label={t('Remove from history')} onclick={() => send({ type: 'removeHistoryEntry', url: entry.url, visitedAt: entry.visitedAt })}>×</button>
                      </div>
                    {/each}
                  {/each}
                {/if}
              {:else}
                <div class="library-bar">
                  <label class="transfer-check">
                    <input type="checkbox" checked={downloadsAsk} onchange={(e) => setDownloadsAsk(e.currentTarget.checked)} />
                    {t('Always ask where to save files')}
                  </label>
                  <span class="library-grow"></span>
                  <button class="btn" onclick={() => send({ type: 'clearFinishedDownloads' })}>{t('Clear finished')}</button>
                </div>
                {#if downloads.length === 0}
                  <div class="library-empty">
                    <p>{t('No downloads yet.')}</p>
                    <p class="library-empty-sub">{t('Files you download appear here with progress and quick actions.')}</p>
                  </div>
                {:else}
                  {#each downloads as item (item.id)}
                    <div class="download-row">
                      <span class="lib-badge" aria-hidden="true">{item.filename.trim().charAt(0).toUpperCase() || '↓'}</span>
                      <div class="download-info">
                        <div class="download-top">
                          <span class="lib-title">{item.filename}</span>
                          <span class="download-state" class:ok={item.state === 'completed'} class:bad={item.state === 'cancelled' || item.state === 'interrupted'}>{downloadStateLabel(item.state)}</span>
                        </div>
                        <div class="download-bar">
                          <span class="download-fill" class:done={item.state === 'completed'} class:bad={item.state === 'cancelled' || item.state === 'interrupted'} style={`width:${item.percent}%`}></span>
                        </div>
                        <div class="download-meta">
                          {formatBytes(item.receivedBytes)}{#if item.totalBytes > 0} / {formatBytes(item.totalBytes)}{/if}
                          {#if item.state === 'progress'} · {item.percent}%{/if}
                          · <span class="lib-url">{item.path || item.url}</span>
                        </div>
                      </div>
                      <div class="download-actions">
                        {#if item.state === 'progress'}
                          <button class="lib-btn" title={t('Pause')} aria-label={t('Pause download')} onclick={() => send({ type: 'pauseDownload', id: item.id })}>⏸</button>
                          <button class="lib-btn danger" title={t('Cancel')} aria-label={t('Cancel download')} onclick={() => send({ type: 'cancelDownload', id: item.id })}>×</button>
                        {:else if item.state === 'paused'}
                          <button class="lib-btn" title={t('Resume download')} aria-label={t('Resume download')} onclick={() => send({ type: 'resumeDownload', id: item.id })}>▶</button>
                          <button class="lib-btn danger" title={t('Cancel')} aria-label={t('Cancel download')} onclick={() => send({ type: 'cancelDownload', id: item.id })}>×</button>
                        {:else}
                          {#if item.state === 'completed'}
                            <button class="lib-btn primary" onclick={() => send({ type: 'openDownload', id: item.id })}>{t('Open')}</button>
                          {:else}
                            <button class="lib-btn" title={t('Retry')} onclick={() => send({ type: 'retryDownload', id: item.id })}>{t('Retry')}</button>
                          {/if}
                          {#if item.path}
                            <button class="lib-btn" title={t('Show in folder')} aria-label={t('Show in folder')} onclick={() => send({ type: 'showDownloadInFolder', id: item.id })}>{t('Folder')}</button>
                          {/if}
                          <button class="lib-btn danger" title={t('Remove from list')} aria-label={t('Remove from list')} onclick={() => send({ type: 'removeDownload', id: item.id })}>×</button>
                        {/if}
                      </div>
                    </div>
                  {/each}
                {/if}
              {/if}
            </div>
          </div>
        </div>
      {:else if panel === 'extensions'}
        <div class="settings-overlay" role="presentation" onpointerdown={onOverlayDown}>
          <div class="settings-window library-window extensions-window" role="dialog" aria-modal="true" aria-label={t('Extensions')}>
            <div class="library-head">
              <h2 class="library-title">{t('Extensions')}</h2>
              <div class="ext-head-actions">
                <button class="btn" onclick={() => send({ type: 'loadUnpackedExtension' })}>{t('Load unpacked…')}</button>
                <button class="btn" onclick={() => send({ type: 'installExtensionFile' })}>{t('Install from file…')}</button>
              </div>
              <button class="panel-close" aria-label={t('Close')} title={t('Close (Esc)')} onclick={closePanel}>
                <svg viewBox="0 0 16 16" width="14" height="14"><path d="M3.5 3.5l9 9M12.5 3.5l-9 9" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" /></svg>
              </button>
            </div>
            <div class="ext-note">
              <span>{t('Bam runs simple extensions with a built-in compatibility layer: content scripts, popups, background pages and storage. Heavy Chrome APIs are not available.')}</span>
              <button class="btn" onclick={openHelp}>{t('Extensions & limitations')}</button>
            </div>
            <div class="library-scroll">
              {#if extensions.length === 0}
                <div class="library-empty">
                  <p>{t('No extensions installed.')}</p>
                  <p class="library-empty-sub">
                    {t('Open chromewebstore.google.com and press “Install in Bam”, or load an unpacked folder / .crx / .zip file. Ad blocking is handled by the built-in Shield.')}
                  </p>
                </div>
              {:else}
                {#each extensions as ext (ext.id)}
                  <div class="ext-row" class:disabled={!ext.enabled}>
                    <span class="ext-icon" aria-hidden="true">
                      {#if ext.icon}
                        <img src={ext.icon} alt="" draggable="false" />
                      {:else}
                        {extensionIconLetter(ext)}
                      {/if}
                    </span>
                    <div class="ext-info">
                      <div class="ext-top">
                        <span class="lib-title">{ext.name}</span>
                        {#if ext.version}<span class="ext-version">v{ext.version}</span>{/if}
                        <span class="ext-source">{extensionSourceLabel(ext.source)}</span>
                      </div>
                      {#if ext.description}
                        <span class="ext-desc">{ext.description}</span>
                      {/if}
                      <span class="ext-meta">
                        {#if ext.popup}popup{/if}{#if ext.popup && ext.background} · {/if}{#if ext.background}background{/if}{#if (ext.popup || ext.background) && ext.permissions.length} · {/if}{#if ext.permissions.length}{ext.permissions.join(', ')}{/if}
                      </span>
                      {#if ext.errors.length}
                        <span class="ext-error">{ext.errors.join(' · ')}</span>
                      {/if}
                    </div>
                    <div class="download-actions">
                      {#if ext.popup && ext.enabled}
                        <button class="lib-btn" onclick={() => openExtensionPopupFromPage(ext)}>{t('Open')}</button>
                      {/if}
                      <button class="lib-btn" title={t('Reload')} aria-label={t('Reload extension')} onclick={() => send({ type: 'reloadExtension', id: ext.id })}>⟳</button>
                      <button class="lib-btn danger" title={t('Remove')} aria-label={t('Remove extension')} onclick={() => send({ type: 'removeExtension', id: ext.id })}>×</button>
                      <button
                        class="toggle"
                        class:on={ext.enabled}
                        role="switch"
                        aria-checked={ext.enabled}
                        aria-label={t('Enable {name}', { name: ext.name })}
                        onclick={() => send({ type: 'setExtensionEnabled', id: ext.id, enabled: !ext.enabled })}
                      >
                        <span class="toggle-knob"></span>
                      </button>
                    </div>
                  </div>
                {/each}
              {/if}
            </div>
          </div>
        </div>
      {:else if isDonate}
        <div class="donate-page">
          <div class="donate-inner">
            <div class="support-head">
              <span class="support-head-icon" aria-hidden="true">{@render supportHeartIcon()}</span>
              <h2 class="support-title">{t('Support Bam')}</h2>
            </div>
            <p class="support-lead">
              {t('Bam is free and built with care. If you would like to support its development, you can send Bitcoin or Ethereum to one of the addresses below.')}
            </p>
            <div class="support-grid">
              <div class="support-card">
                <div class="support-card-head">
                  <span class="support-coin btc" aria-hidden="true">₿</span>
                  <span class="support-coin-name">Bitcoin</span>
                  <span class="support-ticker">BTC</span>
                </div>
                <img
                  class="support-qr"
                  src="./support/bitcoin-qr.png"
                  alt={t('Bitcoin address QR code')}
                  width="160"
                  height="160"
                  draggable="false"
                />
                <code class="support-address">{SUPPORT_ADDRESSES.btc}</code>
                <button
                  class="btn support-copy"
                  class:copied={supportCopied === 'btc'}
                  onclick={() => copySupportAddress('btc')}
                >
                  {supportCopied === 'btc' ? t('Copied') : t('Copy address')}
                </button>
              </div>
              <div class="support-card">
                <div class="support-card-head">
                  <span class="support-coin eth" aria-hidden="true">Ξ</span>
                  <span class="support-coin-name">Ethereum</span>
                  <span class="support-ticker">ETH</span>
                </div>
                <img
                  class="support-qr"
                  src="./support/ethereum-qr.png"
                  alt={t('Ethereum address QR code')}
                  width="160"
                  height="160"
                  draggable="false"
                />
                <code class="support-address">{SUPPORT_ADDRESSES.eth}</code>
                <button
                  class="btn support-copy"
                  class:copied={supportCopied === 'eth'}
                  onclick={() => copySupportAddress('eth')}
                >
                  {supportCopied === 'eth' ? t('Copied') : t('Copy address')}
                </button>
              </div>
            </div>
          </div>
        </div>
      {:else if isNewTab}
        <div class="backdrop">
          <div class="backdrop-inner">
            <div class="backdrop-halo" aria-hidden="true"></div>
            <img class="backdrop-icon" src="./bam-icon.png" alt="" draggable="false" />
            <h1 class="backdrop-title">Bam</h1>
            <p class="backdrop-tagline">{t('a quiet browser')}</p>
          </div>
          {#if __BAM_DEV__}
            <div class="backdrop-foot">CEF 156 · Svelte 5 · Rust shell</div>
          {/if}
        </div>
      {/if}
      {#if split && panel === 'none'}
        <!-- Split-view separator drawn in the 6px gap between the two content
             browsers; drag to resize, double-click for 50/50, drag past the
             edge to close. -->
        <div
          class="split-handle"
          class:dragging={splitDragging}
          class:closing={splitCancel}
          role="separator"
          aria-orientation="vertical"
          aria-label={t('Resize split panes')}
          aria-valuemin={15}
          aria-valuemax={85}
          aria-valuenow={Math.round(splitRatio)}
          style={`left: calc((100% - 6px) * ${splitRatio / 100})`}
          title={t('Drag to resize — double-click for 50/50, drag to the edge to close')}
          onpointerdown={onSplitDown}
          ondblclick={resetSplitRatio}
        >
          <span class="split-grip" aria-hidden="true"></span>
        </div>
      {/if}
    </main>
  </section>

  {#if tabMenu}
    <div class="tab-menu" role="menu" style={`left:${tabMenu.x}px; top:${tabMenu.y}px`}>
      {#each tabMenuItems(tabMenu.tabId) as item (item.label)}
        <button type="button" class="tab-menu-item" role="menuitem" onclick={() => runTabMenu(item)}>
          {item.label}
        </button>
      {/each}
    </div>
  {/if}

  {#if newTabMenu}
    <div class="tab-menu" role="menu" style={`left:${newTabMenu.x}px; top:${newTabMenu.y}px`}>
      {#if !tabsOnTop}
        <button
          type="button"
          class="tab-menu-item"
          role="menuitemcheckbox"
          aria-checked={ui.newTabButtonBottom}
          onclick={() => setNewTabBottom(!ui.newTabButtonBottom)}
        >
          <span class="tab-menu-check" aria-hidden="true">{ui.newTabButtonBottom ? '✓' : ''}</span>
          {t('New tab button at the bottom')}
        </button>
      {/if}
      <button
        type="button"
        class="tab-menu-item"
        role="menuitemcheckbox"
        aria-checked={ui.showNewTabButton}
        onclick={toggleShowNewTabButton}
      >
        <span class="tab-menu-check" aria-hidden="true">{ui.showNewTabButton ? '✓' : ''}</span>
        {t('Show new tab button')}
      </button>
    </div>
  {/if}

  {#if installPrompt}
    <div class="install-overlay" role="presentation" onpointerdown={(e) => e.target === e.currentTarget && cancelInstall()}>
      <div class="install-modal" role="dialog" aria-modal="true" aria-label={installPrompt.id ? t('Install extension') : t('Extension error')}>
        {#if installPrompt.id}
          <div class="install-head">
            {#if installPrompt.icon}
              <img class="install-icon" src={installPrompt.icon} alt="" />
            {:else}
              <span class="install-icon install-icon-letter">{installPrompt.name.trim().charAt(0).toUpperCase() || '?'}</span>
            {/if}
            <div class="install-head-text">
              <span class="install-title">{installPrompt.name}</span>
              {#if installPrompt.version}<span class="install-version">v{installPrompt.version}</span>{/if}
            </div>
          </div>
          {#if installPrompt.description}
            <p class="install-desc">{installPrompt.description}</p>
          {/if}
          {#if installPrompt.permissions.length || installPrompt.hosts.length}
            <div class="install-perms">
              <span class="install-perms-title">{t('Permissions')}</span>
              <div class="install-chips">
                {#each installPrompt.permissions as perm, index (`${perm}:${index}`)}
                  <span class="install-chip">{perm}</span>
                {/each}
                {#each installPrompt.hosts as host, index (`${host}:${index}`)}
                  <span class="install-chip host">{host}</span>
                {/each}
              </div>
            </div>
            <p class="install-note">
              {t('Bam runs simple extensions with a built-in compatibility layer: content scripts, popups, background pages and storage. Heavy Chrome APIs are not available.')}
            </p>
          {/if}
          <div class="install-actions">
            <button class="btn" onclick={cancelInstall}>{t('Cancel')}</button>
            <button class="btn primary" onclick={confirmInstall}>{t('Add extension')}</button>
          </div>
        {:else}
          <div class="install-head">
            <div class="install-head-text">
              <span class="install-title">{installPrompt.name || t('Cannot load extension')}</span>
            </div>
          </div>
          <p class="install-desc">{localizeBackendMessage(installPrompt.description)}</p>
          <div class="install-actions">
            <button class="btn primary" onclick={cancelInstall}>{t('Close')}</button>
          </div>
        {/if}
      </div>
    </div>
  {/if}

  <div class="window-controls" role="presentation" onpointerdown={startDrag} ondblclick={() => control('maximizeToggle')}>
    <button class="win-btn" aria-label={t('Minimize')} title={t('Minimize')} onclick={() => control('minimize')}>
      <svg viewBox="0 0 12 12" width="12" height="12"><path d="M2 6h8" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" /></svg>
    </button>
    <button class="win-btn" aria-label={t('Maximize')} title={t('Maximize')} onclick={() => control('maximizeToggle')}>
      <svg viewBox="0 0 12 12" width="12" height="12"><rect x="2.2" y="2.2" width="7.6" height="7.6" rx="1.4" fill="none" stroke="currentColor" stroke-width="1.3" /></svg>
    </button>
    <button class="win-btn close" aria-label={t('Close')} title={t('Close')} onclick={() => control('close')}>
      <svg viewBox="0 0 12 12" width="12" height="12"><path d="M2.6 2.6l6.8 6.8M9.4 2.6L2.6 9.4" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" /></svg>
    </button>
  </div>
</div>

{#if welcomeOpen}
  <div class="welcome-overlay">
    <div class="welcome-card" role="dialog" aria-modal="true" aria-labelledby="welcome-title">
      <div class="welcome-hero">
        <div class="welcome-glow" aria-hidden="true"></div>
        <img class="welcome-logo" src="./bam-logo.png" alt="Bam" draggable="false" />
      </div>
      <h1 class="welcome-title" id="welcome-title">{t('Welcome to Bam')}</h1>
      <p class="welcome-lead">{t('Bam is a quiet, fast browser with privacy on by default: no account, no telemetry and no cloud sync.')}</p>
      <div class="welcome-features">
        <div class="welcome-feature">
          <span class="welcome-feature-icon" aria-hidden="true">
            <svg viewBox="0 0 16 16" width="17" height="17"><path d="M8 1.6l5 1.9v4.3c0 3-2.1 5.2-5 6.6-2.9-1.4-5-3.6-5-6.6V3.5l5-1.9z" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linejoin="round" /></svg>
          </span>
          <strong>{t('Built-in Shield')}</strong>
          <span>{t('Blocks ads and trackers with bundled filter lists and your own rules.')}</span>
        </div>
        <div class="welcome-feature">
          <span class="welcome-feature-icon" aria-hidden="true">
            <svg viewBox="0 0 16 16" width="17" height="17"><rect x="3.4" y="7" width="9.2" height="6.6" rx="1.8" fill="none" stroke="currentColor" stroke-width="1.4" /><path d="M5.4 7V5.2a2.6 2.6 0 0 1 5.2 0V7" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" /></svg>
          </span>
          <strong>{t('Private by default')}</strong>
          <span>{t('Third-party cookies are blocked, opt-out signals are sent and permissions are denied by default.')}</span>
        </div>
        <div class="welcome-feature">
          <span class="welcome-feature-icon" aria-hidden="true">
            <svg viewBox="0 0 16 16" width="17" height="17"><path d="M8 2.2c1.2 1.5 1.8 3 1.8 4.6 0 1.1-.4 1.9-1.1 2.6.4-.9.4-1.9-.1-2.9C7.4 8.3 6.4 10 6.4 12c0 .9.3 1.7.8 2.3-2.4-.4-4.2-2.4-4.2-4.9 0-2.9 2.2-5.4 5-7.2z" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linejoin="round" /></svg>
          </span>
          <strong>{t('Quiet design')}</strong>
          <span>{t('Zen-style sidebar, split view, soft themes and 30 languages.')}</span>
        </div>
      </div>
      {#if __BAM_DEV__}
        <p class="welcome-note">This is a pre-release build. Some browser features are intentionally limited.</p>
      {/if}
      <div class="welcome-actions">
        <button class="btn" type="button" onclick={openHelp}>{t('Open Help & Guide')}</button>
        <button class="btn primary" type="button" bind:this={welcomeBtnEl} onclick={closeWelcome}>{t('Get started')}</button>
      </div>
    </div>
  </div>
{/if}

<style>
  .shell {
    position: relative;
    display: grid;
    grid-template-columns: var(--sidebar-w) 1fr;
    height: 100%;
    background: var(--bg);
  }

  .shell.side-right {
    grid-template-columns: 1fr var(--sidebar-w);
  }

  .shell.side-right .sidebar {
    order: 2;
    border-right: none;
    border-left: 1px solid var(--border);
  }

  .shell.side-right .main {
    order: 1;
  }

  /* Zen-style unified chrome panel in sidebar layouts: the sidebar, toolbar
     and optional bookmarks bar share one surface (tinted by the active theme
     accent), and the page is a rounded card inset by the content gap. The
     gap/radius mirror bam-shell CONTENT_GAP / CONTENT_RADIUS. */
  .shell.side-left,
  .shell.side-right {
    background: var(--chrome-panel);
  }

  .shell.side-left .sidebar,
  .shell.side-right .sidebar {
    background: transparent;
    border-right: none;
    border-left: none;
  }

  .shell.side-left .toolbar,
  .shell.side-right .toolbar {
    background: transparent;
    border-bottom: none;
  }

  .shell.side-left .bm-bar,
  .shell.side-right .bm-bar {
    background: transparent;
    border-bottom: none;
  }

  .shell.side-left .viewport,
  .shell.side-right .viewport {
    margin: var(--content-gap);
    border-radius: var(--content-radius);
    background: var(--bg);
    box-shadow: var(--content-ring);
  }

  /* The sidebar resize grip has no permanent divider line on the unified
     panel; it lights up in the accent color on hover/drag. */
  .shell.side-left .sidebar-resizer:not(:hover):not(.active):not(:focus-visible)::after,
  .shell.side-right .sidebar-resizer:not(:hover):not(.active):not(:focus-visible)::after {
    background: transparent;
    box-shadow: none;
  }

  /* F11 fullscreen: the content browser covers the whole window, the chrome
     stays hidden until fullscreen is left. */
  .shell.fullscreen {
    display: block;
    background: var(--bg);
  }

  .shell.fullscreen .viewport {
    margin: 0;
    border-radius: 0;
    box-shadow: none;
  }

  .shell.fullscreen .sidebar,
  .shell.fullscreen .toolbar,
  .shell.fullscreen .window-controls,
  .shell.fullscreen .sidebar-resizer {
    display: none;
  }

  .shell.fullscreen .main {
    height: 100%;
  }

  /* ── Classic mode: horizontal tab strip across the top ─────────────── */

  .shell.top {
    display: flex;
    flex-direction: column;
  }

  .shell.top .sidebar {
    flex-direction: row;
    align-items: center;
    gap: 6px;
    flex: none;
    width: 100%;
    height: var(--tab-h);
    padding: 0 142px 0 4px;
    border-right: none;
    border-bottom: 1px solid var(--border);
    background: var(--sidebar-grad);
    overflow: hidden;
  }

  .shell.top .main {
    flex: 1;
    min-height: 0;
  }

  /* Classic window buttons sit in the top-right corner of the tab strip. */
  .shell.top .window-controls {
    height: var(--tab-h);
  }

  .shell.top .brand-row {
    flex: none;
    height: auto;
    padding: 0 2px 0 8px;
  }

  .shell.top .brand-name {
    display: none;
  }

  .shell.top .brand-icon {
    width: 23px;
    height: 23px;
  }

  .shell.top .new-tab {
    flex: none;
    justify-content: center;
    width: calc(var(--tab-h) - 10px);
    height: calc(var(--tab-h) - 10px);
    margin: 0;
    padding: 0;
    border-radius: 11px;
  }

  .shell.top .new-tab span,
  .shell.top .new-tab kbd,
  .shell.top .section-label,
  .shell.top .sidebar-spacer {
    display: none;
  }

  .shell.top .tabs {
    flex-direction: row;
    align-items: center;
    gap: 3px;
    flex: 1;
    min-width: 0;
    min-height: 0;
    padding: 0 2px;
    overflow-x: auto;
    overflow-y: hidden;
    scrollbar-width: none;
  }

  .shell.top .tabs::-webkit-scrollbar {
    display: none;
  }

  .shell.top .tab {
    flex: 0 1 190px;
    min-width: 92px;
    height: calc(var(--tab-h) - 10px);
    padding: 0 6px 0 9px;
    gap: 7px;
    border-radius: 11px;
    font-size: 12.5px;
  }

  .shell.top .tab.active::before {
    top: 5px;
    bottom: 5px;
  }

  .shell.top .tab-glyph {
    width: 16px;
    height: 16px;
    border-radius: 8px;
    font-size: 10px;
  }

  .shell.top .tab-close {
    width: 20px;
    height: 20px;
  }

  .shell.top .sidebar-resizer {
    display: none;
  }

  /* Pinned shield widget becomes a compact icon + switch in the tab strip. */
  .shell.top .sidebar-footer {
    flex-direction: row;
    align-items: center;
    flex: none;
    gap: 4px;
    padding: 0;
  }

  .shell.top .shield-card {
    width: auto;
    height: 28px;
    padding: 0 6px;
    gap: 6px;
    border-radius: 11px;
    background: transparent;
    border-color: transparent;
  }

  .shell.top .shield-card:hover:not(:disabled) {
    background: var(--surface-hover);
    border-color: var(--border);
  }

  .shell.top .shield-text {
    display: none;
  }

  .shell.top .shield-icon {
    width: 22px;
    height: 22px;
    border-radius: 10px;
  }

  /* Drag handle on the sidebar's inner edge. It lives entirely inside the
     sidebar strip (the content browser window starts at the boundary), so
     the whole handle stays reachable. */
  .sidebar-resizer {
    position: absolute;
    top: 0;
    bottom: 0;
    width: 8px;
    z-index: 18;
    margin: 0;
    padding: 0;
    border: 0;
    background: transparent;
    cursor: col-resize;
    touch-action: none;
    outline: none;
  }

  .shell:not(.side-right) .sidebar-resizer {
    left: calc(var(--sidebar-w) - 8px);
  }

  .shell.side-right .sidebar-resizer {
    right: calc(var(--sidebar-w) - 8px);
  }

  .sidebar-resizer::after {
    content: '';
    position: absolute;
    top: 0;
    bottom: 0;
    width: 1px;
    background: var(--border);
    transition: background 120ms ease, box-shadow 120ms ease;
  }

  .shell:not(.side-right) .sidebar-resizer::after {
    right: 0;
  }

  .shell.side-right .sidebar-resizer::after {
    left: 0;
  }

  .sidebar-resizer:hover::after,
  .sidebar-resizer:focus-visible::after,
  .sidebar-resizer.active::after {
    background: var(--accent);
    box-shadow: 0 0 8px color-mix(in srgb, var(--accent) 55%, transparent);
  }

  .sidebar-resizer:focus-visible {
    background: color-mix(in srgb, var(--accent) 8%, transparent);
  }

  .shell.resizing {
    cursor: col-resize;
  }

  /* ── Sidebar ─────────────────────────────────────────── */

  .sidebar {
    display: flex;
    flex-direction: column;
    min-width: 0;
    background: var(--sidebar-grad);
    border-right: 1px solid var(--border);
  }

  .brand-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    flex: none;
    height: var(--toolbar-h);
    padding: 0 14px;
  }

  .shell.side-right .brand-row {
    padding-right: 142px;
  }

  /* Narrow sidebar: the classic window buttons (138 px) sit inside the
     sidebar's top row when it is on the right — keep only the logo and give
     the controls their full room. */
  .shell.side-right.narrow .brand-row {
    padding: 0 142px 0 10px;
  }

  .shell.side-right.narrow .brand-name {
    display: none;
  }

  .shell.narrow .new-tab kbd {
    display: none;
  }

  .brand {
    display: flex;
    align-items: center;
    gap: 9px;
    min-width: 0;
  }

  .brand-icon {
    width: 26px;
    height: 26px;
    object-fit: contain;
    filter: drop-shadow(0 2px 6px rgba(0, 0, 0, 0.45));
    pointer-events: none;
  }

  .brand-name {
    font-size: 15px;
    font-weight: 700;
    letter-spacing: 0.01em;
    color: var(--text);
  }

  .new-tab {
    display: flex;
    align-items: center;
    gap: 9px;
    flex: none;
    margin: 4px 10px 2px;
    padding: 8px 10px;
    border-radius: 13px;
    border: 1px dashed var(--border-strong);
    color: var(--text-soft);
    font-size: 12.5px;
    transition: background 120ms ease, border-color 120ms ease, color 120ms ease;
  }

  .new-tab:hover {
    background: var(--surface);
    border-color: color-mix(in srgb, var(--accent) 35%, transparent);
    color: var(--text);
  }

  .new-tab-bottom {
    margin: 2px 10px 0;
  }

  .new-tab kbd {
    margin-left: auto;
    font-family: inherit;
    font-size: 10.5px;
    color: var(--muted);
    letter-spacing: 0.02em;
  }

  .section-label {
    padding: 14px 18px 6px;
    font-size: 10.5px;
    font-weight: 600;
    letter-spacing: 0.12em;
    text-transform: uppercase;
    color: var(--muted);
  }

  .tabs {
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 0 8px;
    min-height: 60px;
    overflow-y: auto;
  }

  .tab {
    position: relative;
    display: flex;
    align-items: center;
    gap: 10px;
    flex: none;
    height: var(--tab-h);
    padding: 0 8px 0 9px;
    border-radius: 13px;
    color: var(--text-soft);
    font-size: 13px;
    outline: none;
    transition: background 120ms ease, color 120ms ease;
  }

  .tab:hover {
    background: color-mix(in srgb, var(--text) 4%, transparent);
    color: var(--text);
  }

  .tab.active {
    background: var(--surface-active);
    color: var(--text);
    box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--accent) 16%, transparent);
  }

  .tab.active::before {
    content: '';
    position: absolute;
    left: 0;
    top: max(4px, calc((var(--tab-h) - 18px) / 2));
    bottom: max(4px, calc((var(--tab-h) - 18px) / 2));
    width: 2.5px;
    border-radius: 4px;
    background: var(--accent);
  }

  .tab-glyph {
    display: grid;
    place-items: center;
    flex: none;
    width: 18px;
    height: 18px;
    border-radius: 9px;
    background: color-mix(in srgb, var(--text) 6%, transparent);
    color: var(--muted);
    font-size: 10.5px;
    font-weight: 600;
  }

  .tab.active .tab-glyph {
    background: var(--accent-soft);
    color: var(--accent-text);
  }

  .tab-glyph.spinning {
    animation: glyph-pulse 1.2s ease-in-out infinite;
  }

  @keyframes glyph-pulse {
    0%,
    100% {
      opacity: 1;
    }
    50% {
      opacity: 0.45;
    }
  }

  .tab-title {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }

  .tab.suspended .tab-glyph {
    opacity: 0.5;
  }

  .tab.suspended:not(.active) .tab-title {
    color: var(--muted);
  }

  .tab-close {
    display: grid;
    place-items: center;
    flex: none;
    width: 22px;
    height: 22px;
    border-radius: 9px;
    color: var(--muted);
    opacity: 0;
    transition: opacity 120ms ease, background 120ms ease, color 120ms ease;
  }

  .tab:hover .tab-close,
  .tab.active .tab-close,
  .shell.always-close .tab-close {
    opacity: 1;
  }

  .tab-close:hover {
    background: color-mix(in srgb, var(--text) 8%, transparent);
    color: var(--text);
  }

  .sidebar-spacer {
    flex: 1;
    min-height: 16px;
  }

  .sidebar-footer {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 8px 10px 10px;
  }

  /* Optional pinned Shield widget */
  .shield-card {
    display: flex;
    align-items: center;
    gap: 10px;
    width: 100%;
    padding: 9px 10px;
    border-radius: 15px;
    background: color-mix(in srgb, var(--text) 3%, transparent);
    border: 1px solid var(--border);
    text-align: left;
    transition: background 120ms ease, border-color 120ms ease;
  }

  .shield-card:hover:not(:disabled) {
    background: color-mix(in srgb, var(--text) 5.5%, transparent);
    border-color: var(--border-strong);
  }

  .shield-card:disabled {
    opacity: 0.85;
  }

  .shield-card.off .shield-icon {
    background: color-mix(in srgb, var(--text) 6%, transparent);
    color: var(--muted);
  }

  .shield-icon {
    display: grid;
    place-items: center;
    flex: none;
    width: 28px;
    height: 28px;
    border-radius: 12px;
    background: var(--accent-soft);
    color: var(--accent-text);
  }

  .shield-text {
    display: flex;
    flex-direction: column;
    gap: 1px;
    min-width: 0;
  }

  .shield-title {
    font-size: 12px;
    font-weight: 600;
    color: var(--text);
  }

  .shield-sub {
    font-size: 11px;
    color: var(--muted);
    white-space: nowrap;
  }

  .switch {
    position: relative;
    flex: none;
    width: 26px;
    height: 15px;
    margin-left: auto;
    border-radius: 999px;
    background: var(--accent);
    opacity: 0.9;
    transition: background 120ms ease;
  }

  .switch-knob {
    position: absolute;
    top: 2px;
    left: 13px;
    width: 11px;
    height: 11px;
    border-radius: 50%;
    background: #0f1220;
    transition: left 120ms ease, background 120ms ease;
  }

  .shield-card.off .switch {
    background: color-mix(in srgb, var(--text) 14%, transparent);
  }

  .shield-card.off .switch-knob {
    left: 2px;
    background: var(--muted);
  }

  /* ── Main column ─────────────────────────────────────── */

  .main {
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
  }

  .toolbar {
    display: flex;
    align-items: center;
    gap: 8px;
    height: var(--toolbar-h);
    flex: none;
    padding: 0 8px;
    background: var(--bg);
    border-bottom: 1px solid var(--border);
  }

  /* Classic window buttons sit at the window's top-right corner; keep the
     toolbar tools clear of them when a left sidebar puts the toolbar in that
     corner (in Top mode the buttons live in the tab strip, and a right sidebar
     puts the toolbar on the left). */
  .shell.side-left .toolbar {
    padding-right: 142px;
  }

  .nav-group,
  .tool-group {
    display: flex;
    align-items: center;
    gap: 2px;
  }

  .nav-btn,
  .tool-btn {
    position: relative;
    display: grid;
    place-items: center;
    width: 30px;
    height: 30px;
    border-radius: 12px;
    color: var(--text-soft);
    transition: background 120ms ease, color 120ms ease;
  }

  .nav-btn:hover:not(:disabled),
  .tool-btn:hover {
    background: var(--surface-hover);
    color: var(--text);
  }

  .nav-btn:disabled {
    color: color-mix(in srgb, var(--muted) 42%, transparent);
  }

  .tool-btn.on {
    color: var(--accent-text);
  }

  .tool-btn.off {
    color: var(--muted);
  }

  .tool-btn.active {
    background: var(--surface-active);
    color: var(--accent-text);
    box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--accent) 16%, transparent);
  }

  .tool-badge {
    position: absolute;
    top: -1px;
    right: -2px;
    display: grid;
    place-items: center;
    min-width: 14px;
    height: 14px;
    padding: 0 3px;
    border-radius: 10px;
    background: var(--accent);
    color: var(--accent-ink, #0f1220);
    font-size: 9px;
    font-weight: 700;
    line-height: 1;
    pointer-events: none;
  }

  .omnibox {
    display: flex;
    align-items: center;
    gap: 9px;
    flex: 1;
    min-width: 0;
    height: min(30px, calc(var(--toolbar-h) - 8px));
    padding: 0 8px 0 11px;
    border-radius: 13px;
    background: var(--surface);
    border: 1px solid var(--border);
    transition: border-color 120ms ease, background 120ms ease;
  }

  .omnibox:hover {
    background: var(--surface-hover);
    border-color: var(--border-strong);
  }

  .omnibox:focus-within {
    background: var(--surface-hover);
    border-color: color-mix(in srgb, var(--accent) 45%, transparent);
  }

  .omni-dot {
    flex: none;
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: var(--accent);
    box-shadow: 0 0 0 3px var(--accent-soft);
  }

  .omni-input {
    flex: 1;
    min-width: 0;
    height: 100%;
    padding: 0;
    border: 0;
    outline: none;
    background: transparent;
    color: var(--text-soft);
    font: inherit;
    font-size: 13px;
    letter-spacing: 0.005em;
    user-select: text;
    -webkit-user-select: text;
    cursor: text;
  }

  .omni-input::placeholder {
    color: color-mix(in srgb, var(--muted) 80%, transparent);
  }

  .omni-input:focus {
    color: var(--text);
  }

  .omni-key {
    flex: none;
    padding: 2px 6px;
    border-radius: 8px;
    background: color-mix(in srgb, var(--text) 4%, transparent);
    font-size: 10.5px;
    color: var(--muted);
  }

  /* ── Classic window buttons (top-right corner of the window) ── */

  .window-controls {
    position: absolute;
    top: 0;
    right: 0;
    z-index: 20;
    display: flex;
    height: var(--toolbar-h);
  }

  .win-btn {
    display: grid;
    place-items: center;
    width: 46px;
    height: 100%;
    border-radius: 0;
    color: var(--text-soft);
    transition: background 100ms ease, color 100ms ease;
  }

  .win-btn:hover {
    background: color-mix(in srgb, var(--text) 8%, transparent);
    color: var(--text);
  }

  .win-btn.close:hover {
    background: #e81123;
    color: #ffffff;
  }

  /* ── Viewport: backdrop + panels ─────────────────────── */

  .viewport {
    position: relative;
    flex: 1;
    min-height: 0;
    overflow: hidden;
  }

  .backdrop {
    position: absolute;
    inset: 0;
    display: grid;
    place-items: center;
    background: var(--bg);
  }

  .backdrop-inner {
    position: relative;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 4px;
  }

  /* One soft glow centred on the bunny instead of the corner light spots. */
  .backdrop-halo {
    position: absolute;
    top: 60px;
    left: 50%;
    width: 340px;
    height: 340px;
    transform: translate(-50%, -50%);
    border-radius: 50%;
    background: radial-gradient(
      circle,
      color-mix(in srgb, var(--accent) 30%, transparent) 0%,
      color-mix(in srgb, var(--accent) 11%, transparent) 36%,
      transparent 68%
    );
    filter: blur(12px);
    pointer-events: none;
  }

  .backdrop-icon {
    position: relative;
    z-index: 1;
    width: 118px;
    height: 118px;
    margin-bottom: 4px;
    object-fit: contain;
    pointer-events: none;
  }

  .backdrop-title {
    position: relative;
    z-index: 1;
    margin: 0;
    font-size: 38px;
    font-weight: 600;
    letter-spacing: 0.04em;
    color: var(--text);
  }

  .backdrop-tagline {
    position: relative;
    z-index: 1;
    margin: 6px 0 0;
    font-size: 13px;
    letter-spacing: 0.08em;
    color: var(--muted);
  }

  /* The bunny marks are white PNGs; on light pastel they would vanish into
     the cream surfaces, so render them as dark silhouettes there. */
  :root[data-surface='pastel'][data-pastel='light'] .backdrop-icon,
  :root[data-surface='pastel'][data-pastel='light'] .brand-icon {
    filter: brightness(0) saturate(100%) opacity(0.82);
  }

  .backdrop-foot {
    position: absolute;
    bottom: 18px;
    left: 0;
    right: 0;
    text-align: center;
    font-size: 11px;
    letter-spacing: 0.06em;
    color: var(--muted);
  }

  /* ── Support / donate page (opened as a tab) ───────────────────────── */
  .donate-page {
    position: absolute;
    inset: 0;
    overflow-y: auto;
    background: var(--backdrop-grad);
    scrollbar-gutter: stable;
  }

  .donate-inner {
    box-sizing: border-box;
    width: min(760px, 100%);
    margin: 0 auto;
    padding: 44px 28px 48px;
    display: flex;
    flex-direction: column;
    color: var(--text);
  }

  .donate-page .support-head {
    padding: 0;
    margin-bottom: 8px;
    justify-content: center;
  }

  .donate-page .support-title {
    flex: none;
  }

  .donate-page .support-lead {
    max-width: 560px;
    margin: 0 auto 22px;
    text-align: center;
  }

  /* ── Settings dialog (modal window over the whole browser) ─────────── */

  .settings-overlay {
    position: fixed;
    inset: 0;
    z-index: 60;
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 30px;
    background: color-mix(in srgb, #06080e 58%, transparent);
    animation: settings-fade 120ms ease;
  }

  @keyframes settings-fade {
    from {
      opacity: 0;
    }
    to {
      opacity: 1;
    }
  }

  .settings-window {
    display: flex;
    width: min(1040px, 100%);
    height: min(700px, 100%);
    border-radius: 20px;
    overflow: hidden;
    border: 1px solid var(--window-border);
    background: var(--panel-grad);
    box-shadow: var(--shadow-strong);
    animation: settings-pop 140ms ease;
  }

  @keyframes settings-pop {
    from {
      opacity: 0;
      transform: translateY(6px) scale(0.985);
    }
    to {
      opacity: 1;
      transform: none;
    }
  }

  .panel-close {
    display: grid;
    place-items: center;
    flex: none;
    width: 32px;
    height: 32px;
    border-radius: 12px;
    color: var(--muted);
    transition: background 120ms ease, color 120ms ease;
  }

  .panel-close:hover {
    background: var(--surface-hover);
    color: var(--text);
  }

  /* Shield widget card inside Settings → Widgets */
  .shield-widget {
    display: flex;
    flex-direction: column;
    gap: 14px;
    padding: 16px;
  }

  .shield-widget-head {
    display: flex;
    align-items: center;
    gap: 12px;
  }

  .shield-widget-text {
    display: flex;
    flex-direction: column;
    gap: 2px;
    flex: 1;
    min-width: 0;
  }

  .widget-icon {
    display: grid;
    place-items: center;
    flex: none;
    width: 36px;
    height: 36px;
    border-radius: 14px;
    background: var(--accent-soft);
    color: var(--accent-text);
  }

  .shield-widget.off .widget-icon {
    background: color-mix(in srgb, var(--text) 6%, transparent);
    color: var(--muted);
  }

  .pill {
    margin-left: auto;
    padding: 3px 9px;
    border-radius: 999px;
    background: color-mix(in srgb, var(--text) 7%, transparent);
    color: var(--muted);
    font-size: 11px;
    font-weight: 600;
    white-space: nowrap;
  }

  .pill.ok {
    background: var(--accent-soft);
    color: var(--accent-text);
  }

  .widget-actions {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }

  .btn {
    padding: 7px 12px;
    border-radius: 12px;
    background: var(--surface);
    border: 1px solid var(--border);
    color: var(--text-soft);
    font-size: 12.5px;
    transition: background 120ms ease, border-color 120ms ease, color 120ms ease;
  }

  .btn:hover:not(:disabled) {
    background: var(--surface-hover);
    border-color: var(--border-strong);
    color: var(--text);
  }

  .btn:disabled {
    opacity: 0.45;
  }

  /* ── Settings dialog internals (nav rail + section cards) ──────────── */

  .settings-panel {
    display: flex;
    flex: 1;
    min-width: 0;
    min-height: 0;
    padding: 0;
    overflow: hidden;
  }

  /* ── Transfer & Backup page ────────────────────────────────────────── */

  .transfer-banner {
    display: flex;
    align-items: center;
    gap: 10px;
    margin: 0 0 18px;
    padding: 10px 12px;
    border-radius: 13px;
    border: 1px solid var(--border);
    background: color-mix(in srgb, var(--text) 4%, transparent);
    font-size: 12.5px;
    color: var(--text-soft);
  }

  .transfer-banner.ok {
    border-color: color-mix(in srgb, var(--accent) 28%, transparent);
    background: color-mix(in srgb, var(--accent) 8%, transparent);
  }

  .transfer-banner.bad {
    border-color: rgba(255, 138, 138, 0.35);
    background: rgba(255, 138, 138, 0.08);
  }

  .transfer-banner-text {
    flex: 1;
    min-width: 0;
  }

  .transfer-banner-path {
    flex: 0 1 auto;
    max-width: 230px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--muted);
    font-size: 11.5px;
  }

  .transfer-banner-close {
    display: grid;
    place-items: center;
    flex: none;
    width: 22px;
    height: 22px;
    border-radius: 9px;
    color: var(--muted);
    font-size: 15px;
    line-height: 1;
  }

  .transfer-banner-close:hover {
    background: color-mix(in srgb, var(--text) 8%, transparent);
    color: var(--text);
  }

  .transfer-error {
    margin: 0 0 16px;
    padding: 9px 12px;
    border-radius: 13px;
    border: 1px solid rgba(255, 138, 138, 0.35);
    background: rgba(255, 138, 138, 0.08);
    color: #ffb3b3;
    font-size: 12.5px;
  }

  .transfer-block {
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding: 14px 16px 16px;
  }

  .transfer-preview {
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 14px 16px 16px;
    border-top: 1px solid var(--border);
    background: color-mix(in srgb, var(--text) 1.8%, transparent);
  }

  .transfer-preview-head {
    display: flex;
    align-items: center;
    gap: 10px;
  }

  .transfer-file {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 13px;
    font-weight: 600;
    color: var(--text);
  }

  .transfer-meta {
    display: flex;
    flex-wrap: wrap;
    gap: 6px 14px;
    font-size: 12px;
    color: var(--muted);
  }

  .transfer-tabs {
    display: flex;
    flex-wrap: wrap;
    gap: 5px;
    max-height: 74px;
    overflow-y: auto;
  }

  .transfer-tab {
    max-width: 210px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    padding: 2px 9px;
    border-radius: 999px;
    background: color-mix(in srgb, var(--text) 5.5%, transparent);
    border: 1px solid var(--border);
    font-size: 11.5px;
    color: var(--text-soft);
  }

  .transfer-options {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 10px 12px;
    border-radius: 13px;
    background: color-mix(in srgb, var(--text) 2.5%, transparent);
    border: 1px solid var(--border);
  }

  .transfer-radio {
    display: flex;
    flex-wrap: wrap;
    gap: 6px 18px;
    padding-left: 22px;
  }

  .transfer-radio.disabled {
    opacity: 0.45;
  }

  .transfer-check {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 12.5px;
    color: var(--text-soft);
  }

  .transfer-check input {
    width: 14px;
    height: 14px;
    margin: 0;
    accent-color: var(--accent);
  }

  .transfer-password-row {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 10px;
  }

  .transfer-input {
    width: 210px;
    height: 30px;
    padding: 0 10px;
    border-radius: 11px;
    border: 1px solid var(--border-strong);
    background: var(--surface);
    color: var(--text);
    font: inherit;
    font-size: 12.5px;
    outline: none;
    user-select: text;
    -webkit-user-select: text;
  }

  .transfer-input::placeholder {
    color: color-mix(in srgb, var(--muted) 85%, transparent);
  }

  .transfer-input:focus {
    border-color: color-mix(in srgb, var(--accent) 45%, transparent);
    background: var(--surface-hover);
  }

  .transfer-note {
    margin: 0;
    font-size: 12px;
    line-height: 1.55;
    color: var(--muted);
  }

  .btn.primary {
    background: var(--accent);
    border-color: var(--accent);
    color: var(--accent-ink, #10121a);
    font-weight: 600;
  }

  .btn.primary:hover:not(:disabled) {
    background: color-mix(in srgb, var(--accent) 86%, #ffffff);
    border-color: color-mix(in srgb, var(--accent) 86%, #ffffff);
    color: var(--accent-ink, #10121a);
  }

  .btn.danger {
    background: #e81123;
    border-color: #e81123;
    color: #ffffff;
    font-weight: 600;
  }

  .btn.danger:hover:not(:disabled) {
    background: #ff3b4a;
    border-color: #ff3b4a;
    color: #ffffff;
  }

  /* Layout chooser: three miniature window previews (like Zen's Appearance
     → Layout picker). */
  .layout-picker {
    display: flex;
    flex-direction: column;
    gap: 14px;
    padding: 16px;
  }

  .layout-cards {
    display: flex;
    flex-wrap: wrap;
    gap: 10px;
  }

  .layout-card {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 8px;
    padding: 6px 6px 8px;
    border-radius: 14px;
    border: 1px solid transparent;
    transition: background 120ms ease, border-color 120ms ease;
  }

  .layout-card:hover {
    background: color-mix(in srgb, var(--text) 3.5%, transparent);
  }

  .layout-card.active {
    background: color-mix(in srgb, var(--accent) 7%, transparent);
    border-color: color-mix(in srgb, var(--accent) 35%, transparent);
  }

  .layout-card-label {
    font-size: 12px;
    color: var(--muted);
    white-space: nowrap;
  }

  .layout-card.active .layout-card-label {
    color: var(--text);
  }

  /* ── Theme picker (accent color + surface finish) ──────────────────── */

  .theme-picker {
    display: flex;
    flex-direction: column;
    gap: 16px;
    padding: 16px;
  }

  .theme-line {
    display: flex;
    flex-direction: column;
    gap: 9px;
  }

  .theme-caption {
    font-size: 12px;
    color: var(--muted);
  }

  .swatches {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 9px;
  }

  .swatch {
    position: relative;
    width: 24px;
    height: 24px;
    border-radius: 50%;
    background: var(--swatch);
    border: 2px solid var(--surface);
    box-shadow: 0 0 0 1px var(--border-strong);
    transition: transform 120ms ease, box-shadow 120ms ease;
  }

  .swatch:hover {
    transform: scale(1.08);
  }

  .swatch.active {
    box-shadow:
      0 0 0 2px var(--bg),
      0 0 0 4px var(--swatch);
  }

  .swatch-custom {
    display: grid;
    place-items: center;
    overflow: hidden;
    background: conic-gradient(from 200deg, #ffa8bd, #ffc9a8, #f5e6a6, #a9e2c4, #a6d8ee, #bcb0ff, #ffa8bd);
  }

  .swatch-custom input {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    padding: 0;
    border: 0;
    opacity: 0;
    cursor: pointer;
  }

  .swatch-plus {
    display: grid;
    place-items: center;
    width: 14px;
    height: 14px;
    border-radius: 50%;
    background: #12131a;
    color: #ffffff;
    font-size: 12px;
    font-weight: 700;
    line-height: 1;
    pointer-events: none;
  }

  .theme-hex {
    margin-left: 4px;
    padding: 3px 8px;
    border-radius: 9px;
    background: color-mix(in srgb, var(--text) 6%, transparent);
    font-family: inherit;
    font-size: 11.5px;
    color: var(--text-soft);
  }

  .finish-cards {
    display: flex;
    flex-wrap: wrap;
    gap: 10px;
  }

  .finish-card {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 7px;
    padding: 6px 6px 7px;
    border-radius: 14px;
    border: 1px solid transparent;
    transition: background 120ms ease, border-color 120ms ease;
  }

  .finish-card:hover {
    background: color-mix(in srgb, var(--text) 4%, transparent);
  }

  .finish-card.active {
    background: color-mix(in srgb, var(--accent) 9%, transparent);
    border-color: color-mix(in srgb, var(--accent) 38%, transparent);
  }

  .finish-thumb {
    display: block;
    width: 92px;
    height: 56px;
    border-radius: 11px;
    border: 1px solid var(--border-strong);
    overflow: hidden;
    transition: border-color 120ms ease, box-shadow 120ms ease;
  }

  .finish-card.active .finish-thumb {
    border-color: var(--accent);
    box-shadow: 0 0 0 2px var(--accent-soft);
  }

  .finish-thumb.matte {
    background:
      linear-gradient(180deg, #242938 0%, #1e2231 26%, #191c29 58%, #141620 100%);
  }

  .finish-thumb.glass {
    background:
      radial-gradient(44px 32px at 28% 36%, rgba(150, 186, 255, 0.42) 0%, rgba(150, 186, 255, 0.12) 45%, transparent 78%),
      radial-gradient(46px 36px at 76% 68%, rgba(196, 154, 255, 0.36) 0%, rgba(196, 154, 255, 0.1) 48%, transparent 78%),
      linear-gradient(140deg, rgba(124, 154, 224, 0.30) 0%, rgba(78, 92, 142, 0.34) 52%, rgba(40, 48, 80, 0.42) 100%);
    box-shadow: inset 0 1px 0 rgba(255, 255, 255, 0.32);
  }

  .finish-thumb.pastel {
    background:
      radial-gradient(52px 34px at 72% 26%, rgba(255, 255, 255, 0.62) 0%, transparent 78%),
      linear-gradient(140deg, #fbe2ee 0%, #ebe1fb 38%, #e0f1ea 72%, #fff0e4 100%);
    border-color: rgba(120, 86, 112, 0.20);
  }

  .finish-thumb.ribbed {
    background:
      repeating-linear-gradient(0deg, rgba(255, 255, 255, 0.06) 0 1px, transparent 1px 5px),
      linear-gradient(180deg, #202432 0%, #1a1d29 55%, #151720 100%);
  }

  .finish-label {
    font-size: 12px;
    color: var(--muted);
  }

  .finish-card.active .finish-label {
    color: var(--text);
  }

  .segmented {
    display: inline-flex;
    gap: 3px;
    padding: 3px;
    border-radius: 13px;
    background: var(--surface);
    border: 1px solid var(--border);
  }

  .segmented button {
    padding: 5px 18px;
    border-radius: 10px;
    font-size: 12.5px;
    color: var(--text-soft);
    transition: background 120ms ease, color 120ms ease;
  }

  .segmented button:hover {
    color: var(--text);
  }

  .segmented button.active {
    background: var(--surface-active);
    color: var(--text);
    box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--accent) 32%, transparent);
  }

  .theme-seg {
    align-self: flex-start;
  }

  /* ── Search engine picker ──────────────────────────────────────────── */

  .search-picker {
    display: flex;
    flex-direction: column;
    gap: 14px;
    padding: 16px;
  }

  .engine-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(280px, 1fr));
    gap: 10px;
  }

  .engine-card {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 12px 14px;
    border-radius: 15px;
    border: 1px solid var(--border);
    background: color-mix(in srgb, var(--text) 3%, transparent);
    text-align: left;
    transition: background 120ms ease, border-color 120ms ease;
  }

  .engine-card:hover {
    background: color-mix(in srgb, var(--text) 6%, transparent);
  }

  .engine-card.active {
    border-color: color-mix(in srgb, var(--accent) 55%, transparent);
    background: color-mix(in srgb, var(--accent) 9%, transparent);
  }

  .engine-badge {
    display: grid;
    place-items: center;
    flex: none;
    width: 34px;
    height: 34px;
    border-radius: 13px;
    background: color-mix(in srgb, var(--text) 7%, transparent);
    color: var(--text-soft);
    font-size: 15px;
    font-weight: 700;
  }

  .engine-card.active .engine-badge {
    background: var(--accent-soft);
    color: var(--accent-text);
  }

  .engine-text {
    display: flex;
    flex-direction: column;
    gap: 2px;
    flex: 1;
    min-width: 0;
  }

  .engine-name {
    font-size: 13px;
    font-weight: 600;
    color: var(--text);
  }

  .engine-hint {
    font-size: 11.5px;
    color: var(--muted);
  }

  .engine-site {
    font-size: 11px;
    color: var(--muted);
    opacity: 0.8;
  }

  .engine-radio {
    position: relative;
    flex: none;
    width: 16px;
    height: 16px;
    border-radius: 50%;
    border: 1.5px solid var(--border-strong);
  }

  .engine-card.active .engine-radio {
    border-color: var(--accent);
  }

  .engine-card.active .engine-radio::after {
    content: '';
    position: absolute;
    inset: 3px;
    border-radius: 50%;
    background: var(--accent);
  }

  /* Miniature window previews. All inner geometry uses whole pixels on a
     108×68 box (1 px border → 106×66 interior) so every edge stays crisp:
     the tab strip / sidebar is the same dark tone, the toolbar is a slightly
     lighter band, and both separators share one 1 px colour. */
  .layout-thumb {
    position: relative;
    display: block;
    width: 108px;
    height: 68px;
    border-radius: 13px;
    overflow: hidden;
    border: 1px solid var(--border-strong);
    background:
      radial-gradient(84px 52px at 70% 28%, color-mix(in srgb, var(--accent) 28%, transparent) 0%, color-mix(in srgb, var(--accent) 8%, transparent) 42%, transparent 78%),
      linear-gradient(160deg, #2f3a5c 0%, #343b61 38%, #2b3150 68%, #242a45 100%);
    transition: border-color 120ms ease, box-shadow 120ms ease;
  }

  .layout-card.active .layout-thumb {
    border-color: var(--accent);
    box-shadow: 0 0 0 2px color-mix(in srgb, var(--accent) 22%, transparent);
  }

  .lt-side,
  .lt-tool {
    position: absolute;
    display: flex;
    box-sizing: border-box;
    margin: 0;
  }

  .lt-side {
    background: #10131d;
  }

  .lt-tool {
    background: #191d2b;
    border-bottom: 1px solid color-mix(in srgb, var(--text) 8%, transparent);
  }

  .lt-pill {
    display: block;
    flex: none;
    width: 12px;
    height: 4px;
    border-radius: 3px;
    background: color-mix(in srgb, var(--text) 16%, transparent);
  }

  .lt-pill.on {
    width: 16px;
    height: 5px;
    border-radius: 3.5px;
    background: var(--accent);
  }

  .lt-pill.short {
    width: 10px;
  }

  /* Top tabs: full-width strip on top, toolbar directly below it. */
  .layout-thumb.top .lt-side {
    left: 0;
    right: 0;
    top: 0;
    height: 15px;
    flex-direction: row;
    align-items: center;
    gap: 4px;
    padding: 0 6px;
    border-bottom: 1px solid color-mix(in srgb, var(--text) 8%, transparent);
  }

  .layout-thumb.top .lt-pill {
    width: 14px;
    height: 6px;
    border-radius: 4px;
  }

  .layout-thumb.top .lt-pill.on {
    width: 30px;
    height: 6px;
    border-radius: 4px;
  }

  .layout-thumb.top .lt-pill.short {
    width: 10px;
  }

  .layout-thumb.top .lt-tool {
    left: 0;
    right: 0;
    top: 15px;
    height: 10px;
  }

  /* Left sidebar: full-height column on the left (1 px inner border), the
     toolbar starts exactly at the column's right edge. */
  .layout-thumb.left .lt-side {
    left: 0;
    top: 0;
    bottom: 0;
    width: 29px;
    flex-direction: column;
    align-items: center;
    gap: 4px;
    padding-top: 9px;
    border-right: 1px solid color-mix(in srgb, var(--text) 8%, transparent);
  }

  .layout-thumb.left .lt-tool {
    left: 29px;
    right: 0;
    top: 0;
    height: 11px;
  }

  /* Right sidebar: exact mirror of the left one. */
  .layout-thumb.right .lt-side {
    right: 0;
    top: 0;
    bottom: 0;
    width: 29px;
    flex-direction: column;
    align-items: center;
    gap: 4px;
    padding-top: 9px;
    border-left: 1px solid color-mix(in srgb, var(--text) 8%, transparent);
  }

  .layout-thumb.right .lt-tool {
    left: 0;
    right: 29px;
    top: 0;
    height: 11px;
  }

  .set-nav {
    display: flex;
    flex-direction: column;
    gap: 10px;
    flex: none;
    width: 218px;
    padding: 14px 10px;
    border-right: 1px solid var(--border);
    background: color-mix(in srgb, var(--bg) 55%, transparent);
    overflow-y: auto;
  }

  .set-search {
    display: flex;
    align-items: center;
    gap: 8px;
    flex: none;
    height: 34px;
    padding: 0 8px 0 10px;
    border-radius: 12px;
    background: var(--surface);
    border: 1px solid var(--border-strong);
    color: var(--muted);
    transition: border-color 120ms ease, background 120ms ease, color 120ms ease;
  }

  .set-search:focus-within {
    border-color: color-mix(in srgb, var(--accent) 45%, transparent);
    background: var(--surface-hover);
    color: var(--text-soft);
  }

  .set-search-input {
    flex: 1;
    min-width: 0;
    height: 100%;
    padding: 0;
    border: 0;
    outline: none;
    background: transparent;
    color: var(--text);
    font: inherit;
    font-size: 13px;
    user-select: text;
    -webkit-user-select: text;
  }

  .set-search-input::placeholder {
    color: color-mix(in srgb, var(--muted) 85%, transparent);
  }

  .set-search-clear {
    display: grid;
    place-items: center;
    flex: none;
    width: 20px;
    height: 20px;
    border-radius: 9px;
    color: var(--muted);
    font-size: 15px;
    line-height: 1;
  }

  .set-search-clear:hover {
    background: color-mix(in srgb, var(--text) 8%, transparent);
    color: var(--text);
  }

  .set-nav-list {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .set-nav-item {
    display: flex;
    align-items: center;
    gap: 10px;
    width: 100%;
    padding: 8px 10px;
    border-radius: 12px;
    color: var(--text-soft);
    font-size: 13px;
    text-align: start;
    transition: background 120ms ease, color 120ms ease;
  }

  .set-nav-item svg {
    flex: none;
    color: var(--muted);
    transition: color 120ms ease;
  }

  .set-nav-item:hover {
    background: var(--surface-hover);
    color: var(--text);
  }

  .set-nav-item:hover svg {
    color: var(--text-soft);
  }

  .set-nav-item.active {
    background: var(--surface-active);
    color: var(--text);
    box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--accent) 14%, transparent);
  }

  .set-nav-item.active svg {
    color: var(--accent-text);
  }

  .set-nav-sep {
    height: 1px;
    margin: 8px 6px;
    background: var(--border);
  }

  .set-content {
    position: relative;
    display: flex;
    flex-direction: column;
    flex: 1;
    min-width: 0;
  }

  .set-close {
    position: absolute;
    top: 14px;
    right: 16px;
    z-index: 2;
  }

  .set-scroll {
    flex: 1;
    overflow-y: auto;
    padding: 28px 36px 44px;
  }

  .set-inner {
    max-width: 720px;
    margin: 0 auto;
  }

  .set-title {
    margin: 0 44px 22px 0;
    font-size: 26px;
    font-weight: 600;
    letter-spacing: 0.005em;
    color: var(--text);
  }

  .set-group {
    margin: 0 0 9px 2px;
    font-size: 13.5px;
    font-weight: 600;
    color: var(--text-soft);
  }

  .set-card {
    margin-bottom: 22px;
    border-radius: 15px;
    background: color-mix(in srgb, var(--text) 3.5%, transparent);
    border: 1px solid var(--border);
    overflow: hidden;
  }

  .set-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 20px;
    min-height: 54px;
    padding: 10px 16px;
  }

  .set-row + .set-row {
    border-top: 1px solid var(--border);
  }

  .set-row-text {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }

  .set-row-label {
    font-size: 13.5px;
    color: var(--text);
  }

  .set-row-hint {
    font-size: 11.5px;
    color: var(--muted);
  }

  .set-row-control {
    display: flex;
    align-items: center;
    gap: 10px;
    flex: none;
  }

  .set-range {
    width: 190px;
    margin: 0;
    accent-color: var(--accent);
  }

  .set-value {
    width: 44px;
    font-size: 12.5px;
    font-weight: 600;
    color: var(--text);
    font-variant-numeric: tabular-nums;
    text-align: right;
  }

  .set-status {
    padding: 3px 9px;
    border-radius: 999px;
    background: color-mix(in srgb, var(--text) 6%, transparent);
    color: var(--muted);
    font-size: 11.5px;
    font-weight: 600;
    white-space: nowrap;
  }

  .set-status.ok {
    background: var(--accent-soft);
    color: var(--accent-text);
  }

  .set-empty {
    margin: 4px 0 0;
    font-size: 13px;
    color: var(--muted);
  }

  .keys {
    display: flex;
    align-items: center;
    gap: 4px;
  }

  .key {
    padding: 2px 7px;
    border-radius: 9px;
    background: color-mix(in srgb, var(--text) 5.5%, transparent);
    border: 1px solid var(--border);
    font-family: inherit;
    font-size: 11px;
    color: var(--text-soft);
    white-space: nowrap;
  }

  /* Pill switch (on = accent track, dark knob; off = gray track) */
  .toggle {
    position: relative;
    flex: none;
    width: 38px;
    height: 22px;
    border-radius: 999px;
    background: color-mix(in srgb, var(--text) 12%, transparent);
    box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--text) 6%, transparent);
    transition: background 140ms ease;
  }

  .toggle:hover {
    background: color-mix(in srgb, var(--text) 17%, transparent);
  }

  .toggle-knob {
    position: absolute;
    top: 3px;
    left: 3px;
    width: 16px;
    height: 16px;
    border-radius: 50%;
    background: #aab2c7;
    transition: transform 140ms ease, background 140ms ease;
  }

  .toggle.on {
    background: var(--accent);
    box-shadow: none;
  }

  .toggle.on:hover {
    background: var(--accent-hover);
  }

  .toggle.on .toggle-knob {
    transform: translateX(16px);
    background: #10121a;
  }

  /* ── Library pages: Bookmarks / History / Downloads ─────────────────── */

  .library-window {
    flex-direction: column;
    width: min(860px, 100%);
    height: min(680px, 100%);
    background: var(--panel-grad);
  }

  .library-head {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 18px 20px 14px 24px;
    border-bottom: 1px solid var(--border);
  }

  .library-title {
    flex: 1;
    margin: 0;
    font-size: 19px;
    font-weight: 650;
    letter-spacing: -0.01em;
    color: var(--text);
  }

  .library-scroll {
    display: flex;
    flex-direction: column;
    gap: 8px;
    flex: 1;
    min-height: 0;
    padding: 16px 20px 20px;
    overflow-y: auto;
  }

  .library-bar {
    display: flex;
    align-items: center;
    gap: 10px;
    margin-bottom: 4px;
  }

  .library-grow {
    flex: 1;
  }

  .library-search {
    flex: 1;
    min-width: 0;
    height: 34px;
    padding: 0 12px;
    border-radius: 12px;
    border: 1px solid var(--border);
    background: var(--surface);
    color: var(--text);
    font-size: 13px;
    outline: none;
  }

  .library-search:focus {
    border-color: color-mix(in srgb, var(--accent) 55%, transparent);
  }

  .library-count {
    color: var(--muted);
    font-size: 12px;
    white-space: nowrap;
  }

  .library-empty {
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 6px;
    flex: 1;
    padding: 40px 16px;
    text-align: center;
    color: var(--muted);
    font-size: 14px;
  }

  .library-empty p {
    margin: 0;
  }

  .library-empty-sub {
    font-size: 12px;
    opacity: 0.8;
  }

  .lib-group {
    margin: 10px 2px 2px;
    font-size: 11px;
    font-weight: 650;
    letter-spacing: 0.07em;
    text-transform: uppercase;
    color: var(--muted);
  }

  .lib-row,
  .download-row {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 8px 10px;
    border-radius: 14px;
    border: 1px solid transparent;
    background: color-mix(in srgb, var(--surface) 55%, transparent);
    transition: background 120ms ease, border-color 120ms ease;
  }

  .lib-row:hover,
  .download-row:hover {
    background: var(--surface-hover);
    border-color: var(--border);
  }

  .lib-badge {
    display: grid;
    place-items: center;
    flex: none;
    width: 32px;
    height: 32px;
    border-radius: 12px;
    background: var(--accent-soft);
    color: var(--accent-text);
    font-size: 13px;
    font-weight: 700;
  }

  .lib-time {
    flex: none;
    width: 46px;
    color: var(--muted);
    font-size: 11px;
    font-variant-numeric: tabular-nums;
    text-align: right;
  }

  .lib-main {
    display: flex;
    flex-direction: column;
    gap: 1px;
    flex: 1;
    min-width: 0;
    padding: 0;
    text-align: left;
    color: inherit;
  }

  .lib-title {
    overflow: hidden;
    color: var(--text);
    font-size: 13px;
    font-weight: 550;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .lib-main:hover .lib-title {
    color: var(--accent-text);
  }

  .lib-url {
    overflow: hidden;
    color: var(--muted);
    font-size: 11px;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .lib-rename {
    flex: 1;
    min-width: 0;
    height: 30px;
    padding: 0 10px;
    border-radius: 11px;
    border: 1px solid color-mix(in srgb, var(--accent) 55%, transparent);
    background: var(--surface);
    color: var(--text);
    font-size: 13px;
    outline: none;
  }

  .lib-btn {
    flex: none;
    display: grid;
    place-items: center;
    min-width: 28px;
    height: 28px;
    padding: 0 8px;
    border-radius: 11px;
    color: var(--muted);
    font-size: 12px;
    font-weight: 600;
    transition: background 120ms ease, color 120ms ease;
  }

  .lib-btn:hover {
    background: var(--surface-active);
    color: var(--text);
  }

  .lib-btn.primary {
    background: var(--accent-soft);
    color: var(--accent-text);
  }

  .lib-btn.danger:hover {
    background: color-mix(in srgb, var(--danger) 18%, transparent);
    color: var(--danger);
  }

  .download-row {
    align-items: flex-start;
    padding: 10px 12px;
  }

  .download-info {
    display: flex;
    flex-direction: column;
    gap: 5px;
    flex: 1;
    min-width: 0;
  }

  .download-top {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .download-state {
    flex: none;
    padding: 2px 8px;
    border-radius: 999px;
    background: color-mix(in srgb, var(--text) 8%, transparent);
    color: var(--muted);
    font-size: 11px;
    font-weight: 600;
  }

  .download-state.ok {
    background: color-mix(in srgb, #5fd38d 16%, transparent);
    color: #7fe0a5;
  }

  .download-state.bad {
    background: color-mix(in srgb, var(--danger) 16%, transparent);
    color: var(--danger);
  }

  .download-bar {
    height: 5px;
    border-radius: 999px;
    background: color-mix(in srgb, var(--text) 10%, transparent);
    overflow: hidden;
  }

  .download-fill {
    display: block;
    height: 100%;
    max-width: 100%;
    border-radius: inherit;
    background: var(--accent);
    transition: width 180ms ease;
  }

  .download-fill.done {
    background: #5fd38d;
  }

  .download-fill.bad {
    background: var(--danger);
  }

  .download-meta {
    overflow: hidden;
    color: var(--muted);
    font-size: 11px;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .download-actions {
    display: flex;
    align-items: center;
    gap: 4px;
    flex: none;
    padding-top: 2px;
  }

  /* ── Split view (Zen-style separator) ─────────────────────────────── */

  .split-handle {
    position: absolute;
    top: 0;
    bottom: 0;
    width: 6px;
    z-index: 8;
    display: flex;
    align-items: center;
    justify-content: center;
    cursor: col-resize;
    touch-action: none;
    background: transparent;
    transition: background 140ms ease;
  }

  .split-handle:hover,
  .split-handle.dragging {
    background: color-mix(in srgb, var(--accent) 30%, transparent);
  }

  .split-handle.closing {
    background: color-mix(in srgb, var(--danger) 45%, transparent);
  }

  .split-grip {
    width: 6px;
    height: 46px;
    border-radius: 999px;
    background-color: var(--surface-active);
    background-image: radial-gradient(circle, var(--muted) 1px, transparent 1.3px);
    background-size: 4px 7px;
    background-position: center;
    box-shadow: 0 0 0 1px var(--border-strong), 0 4px 12px rgba(0, 0, 0, 0.35);
    opacity: 0.6;
    transition: opacity 140ms ease, background-color 140ms ease;
    pointer-events: none;
  }

  .split-handle:hover .split-grip,
  .split-handle.dragging .split-grip {
    opacity: 1;
    background-color: var(--accent-soft);
  }

  .split-handle.closing .split-grip {
    background-color: color-mix(in srgb, var(--danger) 30%, transparent);
  }

  /* ── Tabs: drag & drop, split markers, context menu ───────────────── */

  .tab.dragging {
    opacity: 0.45;
  }

  .tab.split-primary {
    box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--accent) 45%, transparent);
  }

  .tab.split-second {
    background: color-mix(in srgb, var(--accent) 8%, transparent);
    box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--accent) 26%, transparent);
  }

  .tab.drop-left {
    background: color-mix(in srgb, var(--accent) 16%, transparent);
    box-shadow: inset 3px 0 0 0 var(--accent), inset 0 0 0 1px color-mix(in srgb, var(--accent) 45%, transparent);
  }

  .tab.drop-right {
    background: color-mix(in srgb, var(--accent) 16%, transparent);
    box-shadow: inset -3px 0 0 0 var(--accent), inset 0 0 0 1px color-mix(in srgb, var(--accent) 45%, transparent);
  }

  .tab.drop-before::after,
  .tab.drop-after::after {
    content: '';
    position: absolute;
    left: 4px;
    right: 4px;
    height: 2px;
    border-radius: 3px;
    background: var(--accent);
    pointer-events: none;
  }

  .tab.drop-before::after {
    top: -2px;
  }

  .tab.drop-after::after {
    bottom: -2px;
  }

  .shell.top .tab.drop-before::after,
  .shell.top .tab.drop-after::after {
    left: auto;
    right: auto;
    top: 4px;
    bottom: 4px;
    width: 2px;
    height: auto;
  }

  .shell.top .tab.drop-before::after {
    left: -2px;
  }

  .shell.top .tab.drop-after::after {
    right: -2px;
  }

  .tabs.strip-drop {
    border-radius: 15px;
    outline: 1px dashed color-mix(in srgb, var(--accent) 45%, transparent);
    outline-offset: -3px;
  }

  .tab-menu {
    position: fixed;
    z-index: 90;
    display: flex;
    flex-direction: column;
    min-width: 184px;
    padding: 5px;
    border-radius: 14px;
    border: 1px solid var(--border-strong);
    background: var(--sidebar-grad);
    box-shadow: var(--shadow-strong);
  }

  .tab-menu-item {
    display: flex;
    align-items: center;
    height: 30px;
    padding: 0 10px;
    border-radius: 10px;
    color: var(--text);
    font-size: 12.5px;
    text-align: left;
    white-space: nowrap;
    transition: background 100ms ease;
  }

  .tab-menu-item:hover {
    background: var(--surface-hover);
  }

  .tab-menu-check {
    display: inline-block;
    width: 16px;
    margin-right: 2px;
    text-align: center;
    flex: none;
    color: var(--accent-text);
  }

  /* ── Optional bookmarks bar (under the toolbar) ───────────────────── */

  .bm-bar {
    display: flex;
    align-items: center;
    gap: 4px;
    flex: none;
    height: 30px;
    padding: 0 10px;
    overflow-x: auto;
    overflow-y: hidden;
    border-bottom: 1px solid var(--border);
    background: var(--panel-grad);
    scrollbar-width: none;
  }

  .bm-item {
    display: flex;
    align-items: center;
    gap: 6px;
    flex: none;
    max-width: 200px;
    height: 22px;
    padding: 0 8px 0 4px;
    border-radius: 10px;
    color: var(--text-soft);
    font-size: 12px;
    transition: background 110ms ease, color 110ms ease;
  }

  .bm-item:hover {
    background: var(--surface-hover);
    color: var(--text);
  }

  .bm-dot {
    display: grid;
    place-items: center;
    flex: none;
    width: 16px;
    height: 16px;
    border-radius: 8px;
    background: var(--accent-soft);
    color: var(--accent-text);
    font-size: 9px;
    font-weight: 700;
  }

  .bm-label {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .bm-empty {
    padding: 0 4px;
    color: var(--muted);
    font-size: 11.5px;
    white-space: nowrap;
  }

  .shell.fullscreen .bm-bar {
    display: none;
  }

  /* ── Shield filter configuration (Settings → Privacy) ─────────────── */

  .shield-config {
    display: flex;
    flex-direction: column;
    gap: 14px;
    padding: 16px;
  }

  .shield-lists {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .shield-list-row {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 8px 10px;
    border-radius: 13px;
    border: 1px solid var(--border);
    background: color-mix(in srgb, var(--surface) 55%, transparent);
  }

  .shield-list-row .set-row-text {
    flex: 1;
    min-width: 0;
  }

  .shield-list-title {
    color: var(--text);
    font-size: 13px;
    font-weight: 550;
  }

  .shield-list-url {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 12px;
    font-weight: 500;
  }

  .shield-section {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .shield-section-head {
    display: flex;
    align-items: center;
    gap: 10px;
  }

  .shield-section-title {
    flex: 1;
    color: var(--text);
    font-size: 12.5px;
    font-weight: 600;
    letter-spacing: 0.01em;
  }

  .shield-textarea {
    width: 100%;
    min-height: 108px;
    padding: 10px 12px;
    border-radius: 13px;
    border: 1px solid var(--border);
    background: var(--surface);
    color: var(--text);
    font-family: 'Cascadia Code', Consolas, monospace;
    font-size: 12px;
    line-height: 1.5;
    resize: vertical;
    outline: none;
    user-select: text;
    -webkit-user-select: text;
  }

  .shield-textarea:focus {
    border-color: color-mix(in srgb, var(--accent) 55%, transparent);
  }

  .shield-textarea::placeholder {
    color: var(--muted);
  }

  .shield-add-row {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .shield-url-input {
    flex: 1;
    min-width: 0;
    height: 34px;
  }

  .shield-picker-row {
    flex-direction: row;
    align-items: center;
    gap: 12px;
  }

  .shield-picker-row .set-row-text {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  /* ── Bam Extensions ─────────────────────────────────────────────────── */

  .ext-tool-btn {
    overflow: visible;
  }

  .ext-tool-icon {
    width: 17px;
    height: 17px;
    object-fit: contain;
    pointer-events: none;
    border-radius: 6px;
  }

  .ext-tool-letter {
    display: grid;
    place-items: center;
    width: 17px;
    height: 17px;
    border-radius: 8px;
    background: color-mix(in srgb, var(--accent) 30%, transparent);
    color: var(--text);
    font-size: 10.5px;
    font-weight: 700;
    line-height: 1;
    pointer-events: none;
  }

  .ext-badge {
    max-width: 28px;
    overflow: hidden;
    white-space: nowrap;
  }

  .extensions-window {
    width: min(760px, 100%);
    height: min(620px, 100%);
  }

  .ext-head-actions {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .ext-row {
    display: flex;
    align-items: flex-start;
    gap: 12px;
    padding: 12px 12px;
    border-radius: 15px;
    border: 1px solid var(--border);
    background: var(--surface);
  }

  .ext-row.disabled {
    opacity: 0.62;
  }

  .ext-icon {
    display: grid;
    place-items: center;
    flex: none;
    width: 36px;
    height: 36px;
    border-radius: 13px;
    background: color-mix(in srgb, var(--accent) 24%, transparent);
    color: var(--text);
    font-size: 15px;
    font-weight: 700;
    overflow: hidden;
  }

  .ext-icon img {
    width: 100%;
    height: 100%;
    object-fit: contain;
  }

  .ext-info {
    display: flex;
    flex-direction: column;
    gap: 3px;
    flex: 1;
    min-width: 0;
  }

  .ext-top {
    display: flex;
    align-items: baseline;
    gap: 8px;
    min-width: 0;
  }

  .ext-top .lib-title {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .ext-version {
    flex: none;
    font-size: 11px;
    color: var(--muted);
  }

  .ext-source {
    flex: none;
    padding: 1px 7px;
    border-radius: 999px;
    border: 1px solid var(--border);
    font-size: 10.5px;
    color: var(--muted);
  }

  .ext-desc {
    font-size: 12.5px;
    color: var(--text-soft, var(--text));
    overflow: hidden;
    text-overflow: ellipsis;
    display: -webkit-box;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    -webkit-box-orient: vertical;
  }

  .ext-meta {
    font-size: 11px;
    color: var(--muted);
    overflow-wrap: anywhere;
  }

  .ext-error {
    font-size: 11.5px;
    color: #ff9a9a;
    overflow-wrap: anywhere;
  }

  .ext-row .download-actions {
    flex: none;
    align-items: center;
  }

  /* Extension install confirmation modal */

  .install-overlay {
    position: fixed;
    inset: 0;
    z-index: 200;
    display: grid;
    place-items: center;
    padding: 24px;
    background: rgba(6, 8, 14, 0.52);
    backdrop-filter: blur(3px);
  }

  .install-modal {
    display: flex;
    flex-direction: column;
    gap: 12px;
    width: min(440px, 100%);
    padding: 20px;
    border-radius: 20px;
    border: 1px solid var(--border);
    background: var(--panel-grad, var(--sidebar));
    color: var(--text);
    box-shadow: 0 24px 70px rgba(0, 0, 0, 0.5);
  }

  .install-head {
    display: flex;
    align-items: center;
    gap: 12px;
  }

  .install-icon {
    display: grid;
    place-items: center;
    flex: none;
    width: 44px;
    height: 44px;
    border-radius: 15px;
    object-fit: contain;
    background: color-mix(in srgb, var(--accent) 24%, transparent);
    font-size: 18px;
    font-weight: 700;
  }

  .install-icon-letter {
    color: var(--text);
  }

  .install-head-text {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }

  .install-title {
    font-size: 16px;
    font-weight: 650;
    letter-spacing: -0.01em;
  }

  .install-version {
    font-size: 12px;
    color: var(--muted);
  }

  .install-desc {
    margin: 0;
    font-size: 13px;
    line-height: 1.45;
    color: var(--text-soft, var(--text));
    overflow-wrap: anywhere;
  }

  .install-perms {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .install-perms-title {
    font-size: 11.5px;
    font-weight: 600;
    color: var(--muted);
    text-transform: uppercase;
    letter-spacing: 0.04em;
  }

  .install-chips {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    max-height: 120px;
    overflow-y: auto;
  }

  .install-chip {
    padding: 3px 8px;
    border-radius: 10px;
    border: 1px solid var(--border);
    background: var(--surface);
    font-size: 11.5px;
    color: var(--text);
    overflow-wrap: anywhere;
  }

  .install-chip.host {
    color: var(--muted);
  }

  .install-note {
    margin: 0;
    font-size: 11.5px;
    line-height: 1.4;
    color: var(--muted);
  }

  .install-actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    margin-top: 4px;
  }

  /* ── Bookmarks popup button (bottom-left corner / Top toolbar) ─────── */

  .sidebar-actions {
    display: flex;
    align-items: center;
    justify-content: space-between;
    width: 100%;
    gap: 8px;
  }

  .bookmarks-corner-btn {
    align-self: flex-start;
    display: grid;
    place-items: center;
    width: 34px;
    height: 34px;
    border-radius: 13px;
    border: 1px solid var(--border);
    background: color-mix(in srgb, var(--text) 4%, transparent);
    color: var(--text-soft);
    transition: background 120ms ease, border-color 120ms ease, color 120ms ease;
  }

  .support-corner-btn {
    display: grid;
    place-items: center;
    width: 34px;
    height: 34px;
    border-radius: 13px;
    border: 1px solid color-mix(in srgb, var(--support-heart) 36%, var(--border));
    background: color-mix(in srgb, var(--support-heart) 10%, transparent);
    color: var(--support-heart);
    transition: background 120ms ease, border-color 120ms ease, color 120ms ease, transform 120ms ease;
  }

  .support-corner-btn:hover {
    background: color-mix(in srgb, var(--support-heart) 18%, transparent);
    border-color: color-mix(in srgb, var(--support-heart) 56%, transparent);
    color: var(--support-heart-strong);
    transform: translateY(-1px);
  }

  .support-top-btn {
    color: var(--support-heart);
  }

  .support-top-btn:hover:not(:disabled) {
    background: color-mix(in srgb, var(--support-heart) 14%, transparent);
    color: var(--support-heart-strong);
  }

  .support-corner-btn:focus-visible,
  .support-top-btn:focus-visible {
    outline: 2px solid color-mix(in srgb, var(--support-heart) 55%, transparent);
    outline-offset: 2px;
  }

  /* Support / donate page */
  .support-head {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 18px 20px 10px;
  }

  .support-head-icon {
    display: grid;
    place-items: center;
    width: 34px;
    height: 34px;
    border-radius: 12px;
    background: color-mix(in srgb, var(--support-heart) 14%, transparent);
    color: var(--support-heart);
    flex: none;
  }

  .support-head-icon svg {
    width: 20px;
    height: 20px;
  }

  .support-title {
    margin: 0;
    flex: 1;
    font-size: 18px;
    font-weight: 650;
    letter-spacing: -0.01em;
  }

  .support-lead {
    margin: 0 0 14px;
    color: var(--text-soft);
    font-size: 13px;
    line-height: 1.5;
  }

  .support-grid {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 12px;
  }

  .support-card {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 10px;
    min-width: 0;
    padding: 14px;
    border-radius: 16px;
    border: 1px solid var(--border);
    background: color-mix(in srgb, var(--text) 4%, transparent);
  }

  .support-card-head {
    display: flex;
    align-items: center;
    gap: 7px;
    width: 100%;
  }

  .support-coin {
    display: grid;
    place-items: center;
    width: 24px;
    height: 24px;
    border-radius: 8px;
    color: #ffffff;
    font-size: 14px;
    font-weight: 700;
    line-height: 1;
  }

  .support-coin.btc {
    background: #f7931a;
  }

  .support-coin.eth {
    background: #627eea;
  }

  .support-coin-name {
    font-size: 13.5px;
    font-weight: 600;
  }

  .support-ticker {
    margin-left: auto;
    color: var(--muted);
    font-size: 10.5px;
    letter-spacing: 0.08em;
  }

  .support-qr {
    display: block;
    width: 160px;
    height: 160px;
    padding: 8px;
    border-radius: 16px;
    background: #ffffff;
    object-fit: contain;
    box-shadow: 0 0 0 1px var(--border);
    user-select: none;
  }

  .support-address {
    display: block;
    box-sizing: border-box;
    width: 100%;
    padding: 8px 10px;
    border-radius: 10px;
    background: color-mix(in srgb, var(--text) 5%, transparent);
    color: var(--text-soft);
    font-family: ui-monospace, 'Cascadia Mono', Consolas, monospace;
    font-size: 10.5px;
    line-height: 1.45;
    text-align: center;
    overflow-wrap: anywhere;
    user-select: text;
    -webkit-user-select: text;
  }

  .support-copy {
    width: 100%;
  }

  .support-copy.copied {
    border-color: color-mix(in srgb, var(--success) 45%, transparent);
    color: var(--success);
  }

  @media (max-width: 680px) {
    .support-grid {
      grid-template-columns: 1fr;
    }
  }

  .bookmarks-corner-btn:hover {
    background: var(--surface-hover);
    border-color: var(--border-strong);
    color: var(--text);
  }

  .bookmarks-corner-btn.active {
    background: var(--accent-soft);
    border-color: color-mix(in srgb, var(--accent) 35%, transparent);
    color: var(--accent-text);
  }

  .bookmarks-top-btn.active {
    background: var(--surface-active);
    color: var(--accent-text);
    box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--accent) 16%, transparent);
  }

  /* ── Ephemeral badge ─────────────────────────────────────────────── */
  .ephemeral-pill {
    padding: 2px 7px;
    border-radius: 999px;
    border: 1px solid color-mix(in srgb, var(--accent) 34%, transparent);
    background: var(--accent-soft);
    color: var(--accent-text);
    font-size: 9.5px;
    font-weight: 600;
    letter-spacing: 0.02em;
    white-space: nowrap;
    max-width: 120px;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  /* ── Settings: About / Help / Privacy / Language ─────────────────── */
  .about-hero {
    display: flex;
    align-items: center;
    gap: 18px;
    padding: 18px;
    margin-bottom: 14px;
    border-radius: 18px;
    border: 1px solid var(--border);
    background:
      radial-gradient(520px 260px at 12% 0%, color-mix(in srgb, var(--accent) 18%, transparent) 0%, transparent 72%),
      var(--surface);
  }

  .about-logo {
    flex: none;
    display: grid;
    place-items: center;
    width: 150px;
    height: 82px;
    padding: 8px 14px;
    border-radius: 16px;
    background: linear-gradient(145deg, #2a2340 0%, #1b1830 55%, #141322 100%);
    box-shadow: inset 0 0 0 1px rgba(255, 255, 255, 0.1), 0 10px 26px rgba(0, 0, 0, 0.28);
  }

  .about-logo img {
    width: 100%;
    height: 100%;
    object-fit: contain;
    pointer-events: none;
  }

  .about-hero-text h3 {
    margin: 0 0 3px;
    font-size: 20px;
    font-weight: 700;
  }

  .about-hero-text p {
    margin: 7px 0 0;
    color: var(--muted);
    font-size: 12.5px;
    line-height: 1.45;
  }

  .about-version {
    color: var(--accent-text);
    font-size: 12px;
    font-weight: 600;
  }

  .about-inline-actions,
  .about-actions {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }

  .about-actions {
    margin: 12px 0 4px;
  }

  .about-updates {
    margin-top: 8px;
  }

  .update-notes {
    margin: 8px 0 0;
    white-space: pre-wrap;
    color: var(--text-soft);
    font-size: 12px;
    line-height: 1.5;
  }

  .tor-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    margin-top: 10px;
    padding-top: 12px;
    border-top: 1px solid var(--border);
  }


  .help-intro {
    margin: 0 0 12px;
    color: var(--text-soft);
    font-size: 13px;
    line-height: 1.5;
  }

  .help-index {
    display: flex;
    flex-wrap: wrap;
    gap: 7px;
    margin-bottom: 8px;
  }

  .help-chip {
    padding: 5px 11px;
    border-radius: 999px;
    border: 1px solid var(--border);
    background: var(--surface);
    color: var(--text-soft);
    font-size: 11.5px;
    transition: background 110ms ease, color 110ms ease, border-color 110ms ease;
  }

  .help-chip:hover,
  .help-chip:focus-visible {
    background: var(--accent-soft);
    border-color: color-mix(in srgb, var(--accent) 36%, transparent);
    color: var(--accent-text);
    outline: none;
  }

  .help-section {
    scroll-margin-top: 10px;
  }

  .help-card {
    display: flex;
    flex-direction: column;
    gap: 9px;
    padding: 14px 16px;
  }

  .help-card p {
    margin: 0;
    color: var(--text-soft);
    font-size: 12.5px;
    line-height: 1.55;
  }

  .help-card h4 {
    margin: 6px 0 0;
    color: var(--text);
    font-size: 12.5px;
    font-weight: 650;
  }

  .help-card ul {
    margin: 0;
    padding-inline-start: 18px;
    display: flex;
    flex-direction: column;
    gap: 5px;
    color: var(--text-soft);
    font-size: 12.5px;
    line-height: 1.5;
  }

  .help-note {
    padding: 9px 11px;
    border-radius: 11px;
    background: color-mix(in srgb, var(--accent) 10%, transparent);
    border: 1px solid color-mix(in srgb, var(--accent) 22%, transparent);
    color: var(--text) !important;
  }

  .privacy-card {
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding: 14px 16px;
  }

  .privacy-lead {
    margin: 0;
    color: var(--text);
    font-size: 12.5px;
    line-height: 1.5;
  }

  .privacy-cols {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 16px;
  }

  .privacy-cols h4 {
    margin: 0 0 6px;
    font-size: 12px;
    font-weight: 650;
    color: var(--text);
  }

  .privacy-cols ul {
    margin: 0;
    padding-inline-start: 17px;
    display: flex;
    flex-direction: column;
    gap: 5px;
    color: var(--text-soft);
    font-size: 12px;
    line-height: 1.5;
  }

  .privacy-limit {
    margin: 0;
    color: var(--muted);
    font-size: 11.5px;
    line-height: 1.45;
  }

  .privacy-ephemeral {
    margin: 0;
    padding: 9px 11px;
    border-radius: 11px;
    border: 1px solid color-mix(in srgb, var(--accent) 32%, transparent);
    background: var(--accent-soft);
    color: var(--accent-text);
    font-size: 12px;
    line-height: 1.45;
  }

  .network-card {
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding: 14px 16px;
  }

  .network-head {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: 16px;
  }

  .network-grid {
    display: flex;
    flex-wrap: wrap;
    align-items: flex-end;
    gap: 10px;
  }

  .network-field {
    display: flex;
    flex-direction: column;
    gap: 5px;
    min-width: 190px;
    flex: 0 1 220px;
  }

  .network-field-wide {
    flex: 1 1 280px;
  }

  .network-caption {
    color: var(--muted);
    font-size: 11px;
    font-weight: 600;
    letter-spacing: 0.02em;
  }

  .network-select {
    cursor: pointer;
  }

  .network-strict {
    margin: 0;
    font-size: 12px;
  }

  .network-error {
    color: var(--danger);
    font-size: 12px;
  }

  .network-status {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 8px 10px;
    border-radius: 11px;
    border: 1px solid var(--border);
    background: var(--surface);
    color: var(--text-soft);
    font-size: 12px;
    line-height: 1.4;
    overflow-wrap: anywhere;
  }

  .network-dot {
    flex: none;
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: var(--muted);
  }

  .network-status.ok {
    border-color: color-mix(in srgb, var(--success) 35%, transparent);
    background: color-mix(in srgb, var(--success) 9%, transparent);
    color: var(--text);
  }

  .network-status.ok .network-dot {
    background: var(--success);
    box-shadow: 0 0 8px color-mix(in srgb, var(--success) 55%, transparent);
  }

  .network-status.warn {
    border-color: color-mix(in srgb, #ffcb6b 38%, transparent);
    background: color-mix(in srgb, #ffcb6b 9%, transparent);
    color: var(--text);
  }

  .network-status.warn .network-dot {
    background: #ffcb6b;
  }

  .network-status.bad {
    border-color: color-mix(in srgb, var(--danger) 38%, transparent);
    background: color-mix(in srgb, var(--danger) 9%, transparent);
    color: var(--text);
  }

  .network-status.bad .network-dot {
    background: var(--danger);
  }

  .language-picker {
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding: 14px 16px;
  }

  .language-line {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 10px;
  }

  .language-select {
    min-width: 240px;
    max-width: 100%;
    cursor: pointer;
  }

  .language-current {
    color: var(--muted);
    font-size: 12px;
  }

  .ext-note {
    display: flex;
    align-items: center;
    gap: 12px;
    margin: 0 16px 10px;
    padding: 9px 11px;
    border-radius: 12px;
    border: 1px solid var(--border);
    background: var(--surface);
    color: var(--text-soft);
    font-size: 11.5px;
    line-height: 1.45;
  }

  .ext-note .btn {
    flex: none;
  }

  /* ── Welcome overlay ─────────────────────────────────────────────── */
  .welcome-overlay {
    position: fixed;
    inset: 0;
    z-index: 90;
    display: grid;
    place-items: center;
    padding: 22px;
    background: var(--backdrop-grad);
    overflow: auto;
  }

  .welcome-card {
    display: flex;
    flex-direction: column;
    align-items: center;
    width: min(680px, 100%);
    max-height: calc(100vh - 44px);
    overflow: auto;
    padding: 26px 30px 24px;
    border-radius: 24px;
    border: 1px solid var(--window-border);
    background: var(--panel-grad);
    box-shadow: var(--shadow-strong);
    text-align: center;
    animation: welcome-pop 220ms ease;
  }

  @keyframes welcome-pop {
    from {
      opacity: 0;
      transform: translateY(10px) scale(0.985);
    }
    to {
      opacity: 1;
      transform: none;
    }
  }

  .welcome-hero {
    position: relative;
    display: grid;
    place-items: center;
    width: min(430px, 100%);
    height: 152px;
    margin-bottom: 16px;
    border-radius: 22px;
    overflow: hidden;
    background:
      radial-gradient(circle at 50% 42%, rgba(255, 140, 156, 0.24) 0%, transparent 64%),
      linear-gradient(145deg, #2c2444 0%, #1c1832 56%, #141322 100%);
    box-shadow: inset 0 0 0 1px rgba(255, 255, 255, 0.1), 0 16px 40px rgba(0, 0, 0, 0.26);
  }

  .welcome-glow {
    position: absolute;
    width: 300px;
    height: 300px;
    border-radius: 50%;
    background: radial-gradient(
      circle,
      color-mix(in srgb, var(--accent) 30%, transparent) 0%,
      color-mix(in srgb, var(--accent) 8%, transparent) 46%,
      transparent 72%
    );
    filter: blur(6px);
    pointer-events: none;
  }

  .welcome-logo {
    position: relative;
    width: min(340px, 80%);
    max-height: 112px;
    object-fit: contain;
    pointer-events: none;
  }

  .welcome-title {
    margin: 0;
    font-size: 25px;
    font-weight: 700;
    letter-spacing: -0.02em;
  }

  .welcome-lead {
    margin: 8px 0 16px;
    max-width: 540px;
    color: var(--text-soft);
    font-size: 13.5px;
    line-height: 1.55;
  }

  .welcome-features {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: 10px;
    width: 100%;
    margin-bottom: 14px;
  }

  .welcome-feature {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 6px;
    padding: 13px;
    border-radius: 16px;
    border: 1px solid var(--border);
    background: var(--surface);
    text-align: start;
  }

  .welcome-feature-icon {
    display: grid;
    place-items: center;
    width: 30px;
    height: 30px;
    border-radius: 10px;
    background: var(--accent-soft);
    color: var(--accent-text);
  }

  .welcome-feature strong {
    font-size: 12.5px;
    font-weight: 650;
  }

  .welcome-feature span:last-child {
    color: var(--muted);
    font-size: 11.5px;
    line-height: 1.45;
  }

  .welcome-note {
    margin: 0 0 16px;
    color: var(--muted);
    font-size: 11.5px;
  }

  .welcome-actions {
    display: flex;
    justify-content: center;
    flex-wrap: wrap;
    gap: 9px;
  }

  @media (max-width: 620px) {
    .welcome-features,
    .privacy-cols {
      grid-template-columns: 1fr;
    }

    .about-hero {
      flex-direction: column;
      align-items: flex-start;
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .welcome-card {
      animation: none;
    }
  }

  /* ── RTL layout mirrors ─────────────────────────────────────────── */
  :global([dir='rtl']) .shell.side-left .brand-row {
    padding-right: 142px;
    padding-left: 14px;
  }

  :global([dir='rtl']) .shell.side-right .brand-row {
    padding-right: 14px;
    padding-left: 14px;
  }

  /* In RTL the side layouts swap sides, so the window buttons sit over the
     left sidebar instead of the right one: reserve their space in whichever
     bar is actually under them. */
  :global([dir='rtl']) .shell.side-left .toolbar {
    padding-right: 8px;
  }

  :global([dir='rtl']) .shell.side-right .toolbar {
    padding-right: 142px;
  }

  :global([dir='rtl']) .shell:not(.side-right) .sidebar-resizer {
    left: auto;
    right: calc(var(--sidebar-w) - 8px);
  }

  :global([dir='rtl']) .shell.side-right .sidebar-resizer {
    right: auto;
    left: calc(var(--sidebar-w) - 8px);
  }
</style>
