<script lang="ts">
  import { onMount } from 'svelte'
  import { NEWTAB_URL, send, type ShellEvent, type TabInfo, type WindowAction } from './lib/bridge'

  let tabs = $state<TabInfo[]>([])
  let activeId = $state<number | null>(null)
  let omniboxValue = $state('')
  let editing = $state(false)
  let omniboxEl: HTMLInputElement | undefined = $state()

  const activeTab = $derived(tabs.find((t) => t.id === activeId) ?? null)
  const isNewTab = $derived(!activeTab || activeTab.url === NEWTAB_URL)
  const inputValue = $derived(editing ? omniboxValue : (activeTab?.url ?? ''))
  const loading = $derived(activeTab?.loading ?? false)
  const blocked = $derived(activeTab?.blocked ?? 0)
  const shieldOn = $derived(activeTab?.shieldEnabled ?? true)
  const canToggleShield = $derived(!!activeTab && activeTab.url !== NEWTAB_URL)

  onMount(() => {
    window.__bamEmit = (event: ShellEvent) => applyEvent(event)
    window.__bamFocusOmnibox = () => focusOmnibox()
    void send({ type: 'sync' })
    return () => {
      window.__bamEmit = undefined
      window.__bamFocusOmnibox = undefined
    }
  })

  function applyEvent(event: ShellEvent) {
    if (event.type !== 'tabsChanged') return
    tabs = event.tabs
    activeId = event.active
  }

  function control(action: WindowAction) {
    void send({ type: 'windowControl', action })
  }

  function selectTab(id: number) {
    if (id !== activeId) void send({ type: 'activateTab', tabId: id })
  }

  function closeTab(id: number) {
    void send({ type: 'closeTab', tabId: id })
  }

  function addTab() {
    void send({ type: 'newTab' })
  }

  function toggleShield() {
    if (canToggleShield) void send({ type: 'toggleShield' })
  }

  function focusOmnibox() {
    omniboxEl?.focus()
    omniboxEl?.select()
  }

  function onOmniboxFocus(e: FocusEvent) {
    editing = true
    omniboxValue = activeTab && activeTab.url !== NEWTAB_URL ? activeTab.url : ''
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
    if (value) void send({ type: 'navigate', url: value })
  }

  // Drag regions: wait for a small pointer movement before handing the drag
  // to the native window-move loop, so plain clicks and double-clicks
  // (maximise) still work inside the web view.
  function startDrag(e: PointerEvent) {
    if (e.button !== 0) return
    const target = e.target as HTMLElement | null
    if (target?.closest('button, input, form, .tab, a')) return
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
    const source = tab.title && tab.title !== tab.url ? tab.title : tab.url
    const ch = source.replace(/^https?:\/\/(www\.)?/, '').trim().charAt(0)
    return ch ? ch.toUpperCase() : '·'
  }

  function labelFor(tab: TabInfo): string {
    if (tab.title && tab.title !== tab.url && tab.title !== NEWTAB_URL) return tab.title
    if (tab.url === NEWTAB_URL) return 'New tab'
    return tab.url.replace(/^https?:\/\//, '').replace(/\/$/, '')
  }
</script>

<div class="shell">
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
      </div>
      <div class="window-controls">
        <button class="win-btn" aria-label="Minimize" onclick={() => control('minimize')}>
          <svg viewBox="0 0 12 12" width="12" height="12"><path d="M2 6h8" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" /></svg>
        </button>
        <button class="win-btn" aria-label="Maximize" onclick={() => control('maximizeToggle')}>
          <svg viewBox="0 0 12 12" width="12" height="12"><rect x="2.2" y="2.2" width="7.6" height="7.6" rx="1.4" fill="none" stroke="currentColor" stroke-width="1.3" /></svg>
        </button>
        <button class="win-btn close" aria-label="Close" onclick={() => control('close')}>
          <svg viewBox="0 0 12 12" width="12" height="12"><path d="M2.6 2.6l6.8 6.8M9.4 2.6L2.6 9.4" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" /></svg>
        </button>
      </div>
    </div>

    <button class="new-tab" onclick={addTab}>
      <svg viewBox="0 0 16 16" width="14" height="14"><path d="M8 3.2v9.6M3.2 8h9.6" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" /></svg>
      <span>New tab</span>
      <kbd>Ctrl T</kbd>
    </button>

    <div class="section-label">Tabs</div>

    <nav
      class="tabs"
      aria-label="Open tabs"
      onpointerdown={startDrag}
      ondblclick={() => control('maximizeToggle')}
    >
      {#each tabs as tab (tab.id)}
        <div
          class="tab"
          class:active={tab.id === activeId}
          class:suspended={tab.suspended}
          role="tab"
          aria-selected={tab.id === activeId}
          tabindex="0"
          onclick={() => selectTab(tab.id)}
          onkeydown={(e) => (e.key === 'Enter' || e.key === ' ') && selectTab(tab.id)}
        >
          <span class="tab-glyph" class:spinning={tab.loading} aria-hidden="true">{glyphFor(tab)}</span>
          <span class="tab-title">{labelFor(tab)}</span>
          <button
            class="tab-close"
            aria-label={`Close ${labelFor(tab)}`}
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

    <div class="sidebar-footer">
      <button
        class="shield-card"
        class:off={!shieldOn}
        disabled={!canToggleShield}
        title={canToggleShield
          ? shieldOn
            ? 'Pause shield on this site'
            : 'Enable shield on this site'
          : 'Shield'}
        onclick={toggleShield}
      >
        <span class="shield-icon" aria-hidden="true">
          <svg viewBox="0 0 16 16" width="15" height="15"><path d="M8 1.6l5 1.9v4.3c0 3-2.1 5.2-5 6.6-2.9-1.4-5-3.6-5-6.6V3.5l5-1.9z" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linejoin="round" /></svg>
        </span>
        <span class="shield-text">
          <span class="shield-title">Shield</span>
          <span class="shield-sub">
            {#if shieldOn}
              {blocked} {blocked === 1 ? 'request' : 'requests'} blocked
            {:else}
              Paused on this site
            {/if}
          </span>
        </span>
        <span class="switch" aria-hidden="true"><span class="switch-knob"></span></span>
      </button>
    </div>
  </aside>

  <section class="main">
    <header
      class="toolbar"
      role="presentation"
      onpointerdown={startDrag}
      ondblclick={() => control('maximizeToggle')}
    >
      <div class="nav-group">
        <button class="nav-btn" aria-label="Back" disabled={isNewTab} onclick={() => send({ type: 'back' })}>
          <svg viewBox="0 0 16 16" width="15" height="15"><path d="M9.8 3.4L5.2 8l4.6 4.6" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" /></svg>
        </button>
        <button class="nav-btn" aria-label="Forward" disabled={isNewTab} onclick={() => send({ type: 'forward' })}>
          <svg viewBox="0 0 16 16" width="15" height="15"><path d="M6.2 3.4L10.8 8l-4.6 4.6" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" /></svg>
        </button>
        {#if loading}
          <button class="nav-btn" aria-label="Stop" onclick={() => send({ type: 'stop' })}>
            <svg viewBox="0 0 16 16" width="13" height="13"><path d="M4.2 4.2l7.6 7.6M11.8 4.2l-7.6 7.6" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" /></svg>
          </button>
        {:else}
          <button class="nav-btn" aria-label="Reload" disabled={isNewTab} onclick={() => send({ type: 'reload' })}>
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
          aria-label="Address and search"
          placeholder="Search or enter address"
          spellcheck="false"
          autocomplete="off"
          value={inputValue}
          onfocus={onOmniboxFocus}
          oninput={onOmniboxInput}
          onblur={onOmniboxBlur}
          onkeydown={onOmniboxKeydown}
        />
        <span class="omni-key">Ctrl L</span>
      </form>

      <div class="tool-group">
        <button
          class="tool-btn"
          class:on={shieldOn}
          class:off={!shieldOn}
          aria-label="Shield"
          onclick={toggleShield}
        >
          <svg viewBox="0 0 16 16" width="15" height="15"><path d="M8 1.6l5 1.9v4.3c0 3-2.1 5.2-5 6.6-2.9-1.4-5-3.6-5-6.6V3.5l5-1.9z" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linejoin="round" /></svg>
        </button>
        <button class="tool-btn" aria-label="Menu">
          <svg viewBox="0 0 16 16" width="15" height="15"><circle cx="8" cy="3.6" r="1.3" fill="currentColor" /><circle cx="8" cy="8" r="1.3" fill="currentColor" /><circle cx="8" cy="12.4" r="1.3" fill="currentColor" /></svg>
        </button>
      </div>
    </header>

    <main class="viewport">
      {#if isNewTab}
        <div class="backdrop">
          <div class="glow"></div>
          <div class="backdrop-inner">
            <img class="backdrop-icon" src="./bam-icon.png" alt="" draggable="false" />
            <h1 class="backdrop-title">Bam</h1>
            <p class="backdrop-tagline">a quiet browser</p>
          </div>
          <div class="backdrop-foot">CEF 156 · Svelte 5 · Rust shell</div>
        </div>
      {/if}
    </main>
  </section>
</div>

<style>
  .shell {
    display: grid;
    grid-template-columns: 256px 1fr;
    height: 100%;
    background: var(--bg);
  }

  /* ── Sidebar ─────────────────────────────────────────── */

  .sidebar {
    display: flex;
    flex-direction: column;
    min-width: 0;
    background: linear-gradient(180deg, #181b26 0%, var(--sidebar) 42%, #141620 100%);
    border-right: 1px solid var(--border);
  }

  .brand-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    height: 46px;
    padding: 0 10px 0 14px;
  }

  .brand {
    display: flex;
    align-items: center;
    gap: 9px;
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

  .window-controls {
    display: flex;
    gap: 2px;
  }

  .win-btn {
    display: grid;
    place-items: center;
    width: 26px;
    height: 26px;
    border-radius: 7px;
    color: var(--muted);
    transition: background 120ms ease, color 120ms ease;
  }

  .win-btn:hover {
    background: var(--surface-hover);
    color: var(--text);
  }

  .win-btn.close:hover {
    background: rgba(255, 110, 110, 0.16);
    color: var(--danger);
  }

  .new-tab {
    display: flex;
    align-items: center;
    gap: 9px;
    margin: 6px 10px 2px;
    padding: 8px 10px;
    border-radius: 10px;
    border: 1px dashed var(--border-strong);
    color: var(--text-soft);
    font-size: 12.5px;
    transition: background 120ms ease, border-color 120ms ease, color 120ms ease;
  }

  .new-tab:hover {
    background: var(--surface);
    border-color: rgba(157, 184, 255, 0.35);
    color: var(--text);
  }

  .new-tab kbd {
    margin-left: auto;
    font-family: inherit;
    font-size: 10.5px;
    color: var(--muted);
    letter-spacing: 0.02em;
  }

  .section-label {
    padding: 16px 18px 6px;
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
    height: 36px;
    padding: 0 8px 0 9px;
    border-radius: 10px;
    color: var(--text-soft);
    font-size: 13px;
    outline: none;
    transition: background 120ms ease, color 120ms ease;
  }

  .tab:hover {
    background: rgba(255, 255, 255, 0.04);
    color: var(--text);
  }

  .tab.active {
    background: var(--surface-active);
    color: var(--text);
    box-shadow: inset 0 0 0 1px rgba(157, 184, 255, 0.16);
  }

  .tab.active::before {
    content: '';
    position: absolute;
    left: 0;
    top: 9px;
    bottom: 9px;
    width: 2.5px;
    border-radius: 3px;
    background: var(--accent);
  }

  .tab-glyph {
    display: grid;
    place-items: center;
    flex: none;
    width: 18px;
    height: 18px;
    border-radius: 6px;
    background: rgba(255, 255, 255, 0.06);
    color: var(--muted);
    font-size: 10.5px;
    font-weight: 600;
  }

  .tab.active .tab-glyph {
    background: var(--accent-soft);
    color: var(--accent);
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
    border-radius: 6px;
    color: var(--muted);
    opacity: 0;
    transition: opacity 120ms ease, background 120ms ease, color 120ms ease;
  }

  .tab:hover .tab-close,
  .tab.active .tab-close {
    opacity: 1;
  }

  .tab-close:hover {
    background: rgba(255, 255, 255, 0.08);
    color: var(--text);
  }

  .sidebar-spacer {
    flex: 1;
    min-height: 24px;
  }

  .sidebar-footer {
    padding: 10px;
  }

  .shield-card {
    display: flex;
    align-items: center;
    gap: 10px;
    width: 100%;
    padding: 9px 10px;
    border-radius: 12px;
    background: rgba(255, 255, 255, 0.03);
    border: 1px solid var(--border);
    text-align: left;
    transition: background 120ms ease, border-color 120ms ease;
  }

  .shield-card:hover:not(:disabled) {
    background: rgba(255, 255, 255, 0.055);
    border-color: var(--border-strong);
  }

  .shield-card:disabled {
    opacity: 0.85;
  }

  .shield-card.off .shield-icon {
    background: rgba(255, 255, 255, 0.06);
    color: var(--muted);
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
    background: rgba(255, 255, 255, 0.14);
  }

  .shield-card.off .switch-knob {
    left: 2px;
    background: var(--muted);
  }

  .shield-icon {
    display: grid;
    place-items: center;
    width: 28px;
    height: 28px;
    border-radius: 9px;
    background: var(--accent-soft);
    color: var(--accent);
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
    height: 44px;
    flex: none;
    padding: 0 10px 0 8px;
    background: var(--bg);
    border-bottom: 1px solid var(--border);
  }

  .nav-group,
  .tool-group {
    display: flex;
    align-items: center;
    gap: 2px;
  }

  .nav-btn,
  .tool-btn {
    display: grid;
    place-items: center;
    width: 30px;
    height: 30px;
    border-radius: 9px;
    color: var(--text-soft);
    transition: background 120ms ease, color 120ms ease;
  }

  .nav-btn:hover:not(:disabled),
  .tool-btn:hover {
    background: var(--surface-hover);
    color: var(--text);
  }

  .tool-btn.on {
    color: var(--accent);
  }

  .tool-btn.off {
    color: var(--muted);
  }

  .nav-btn:disabled {
    color: rgba(124, 131, 153, 0.42);
  }

  .omnibox {
    display: flex;
    align-items: center;
    gap: 9px;
    flex: 1;
    min-width: 0;
    height: 30px;
    padding: 0 8px 0 11px;
    border-radius: 10px;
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
    border-color: rgba(157, 184, 255, 0.45);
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
    color: rgba(124, 131, 153, 0.8);
  }

  .omni-input:focus {
    color: var(--text);
  }

  .omni-key {
    flex: none;
    padding: 2px 6px;
    border-radius: 5px;
    background: rgba(255, 255, 255, 0.04);
    font-size: 10.5px;
    color: var(--muted);
  }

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
    background:
      radial-gradient(900px 480px at 50% 30%, rgba(125, 156, 240, 0.12), transparent 70%),
      linear-gradient(180deg, #10121a 0%, #12141d 100%);
  }

  .glow {
    position: absolute;
    width: 420px;
    height: 420px;
    border-radius: 50%;
    background: radial-gradient(circle, rgba(157, 184, 255, 0.13), transparent 62%);
    filter: blur(8px);
    pointer-events: none;
  }

  .backdrop-inner {
    position: relative;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 4px;
  }

  .backdrop-icon {
    width: 118px;
    height: 118px;
    margin-bottom: 4px;
    object-fit: contain;
    filter: drop-shadow(0 12px 36px rgba(125, 156, 240, 0.3));
    pointer-events: none;
  }

  .backdrop-title {
    margin: 0;
    font-size: 38px;
    font-weight: 600;
    letter-spacing: 0.04em;
    color: var(--text);
  }

  .backdrop-tagline {
    margin: 6px 0 0;
    font-size: 13px;
    letter-spacing: 0.08em;
    color: var(--muted);
  }

  .backdrop-foot {
    position: absolute;
    bottom: 18px;
    left: 0;
    right: 0;
    text-align: center;
    font-size: 11px;
    letter-spacing: 0.06em;
    color: rgba(124, 131, 153, 0.7);
  }
</style>
