<script lang="ts">
  type Tab = {
    id: number
    title: string
    url: string
    glyph: string
  }

  let nextId = 3
  let tabs = $state<Tab[]>([
    { id: 1, title: 'New tab', url: 'kaze://newtab', glyph: '✦' },
    { id: 2, title: 'Example Domain', url: 'https://example.com/', glyph: 'e' },
    { id: 3, title: 'CEF · Chromium Embedded Framework', url: 'https://bitbucket.org/chromiumembedded/cef/', glyph: 'c' },
  ])
  let activeId = $state(1)

  const active = $derived(tabs.find((t) => t.id === activeId) ?? tabs[0])

  function selectTab(id: number) {
    activeId = id
  }

  function closeTab(id: number) {
    const index = tabs.findIndex((t) => t.id === id)
    if (index === -1) return
    tabs = tabs.filter((t) => t.id !== id)
    if (tabs.length === 0) {
      addTab()
    } else if (id === activeId) {
      activeId = tabs[Math.min(index, tabs.length - 1)].id
    }
  }

  function addTab() {
    const tab: Tab = { id: nextId++, title: 'New tab', url: 'kaze://newtab', glyph: '✦' }
    tabs = [...tabs, tab]
    activeId = tab.id
  }
</script>

<div class="shell">
  <aside class="sidebar">
    <div class="brand-row">
      <div class="brand">
        <span class="brand-mark" aria-hidden="true">k</span>
        <span class="brand-name">kaze</span>
      </div>
      <div class="window-controls">
        <button class="win-btn" aria-label="Minimize">
          <svg viewBox="0 0 12 12" width="12" height="12"><path d="M2 6h8" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" /></svg>
        </button>
        <button class="win-btn" aria-label="Maximize">
          <svg viewBox="0 0 12 12" width="12" height="12"><rect x="2.2" y="2.2" width="7.6" height="7.6" rx="1.4" fill="none" stroke="currentColor" stroke-width="1.3" /></svg>
        </button>
        <button class="win-btn close" aria-label="Close">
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

    <nav class="tabs" aria-label="Open tabs">
      {#each tabs as tab (tab.id)}
        <div
          class="tab"
          class:active={tab.id === activeId}
          role="tab"
          aria-selected={tab.id === activeId}
          tabindex="0"
          onclick={() => selectTab(tab.id)}
          onkeydown={(e) => (e.key === 'Enter' || e.key === ' ') && selectTab(tab.id)}
        >
          <span class="tab-glyph" aria-hidden="true">{tab.glyph}</span>
          <span class="tab-title">{tab.title}</span>
          <button
            class="tab-close"
            aria-label={`Close ${tab.title}`}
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

    <div class="sidebar-spacer"></div>

    <div class="sidebar-footer">
      <div class="shield-card">
        <span class="shield-icon" aria-hidden="true">
          <svg viewBox="0 0 16 16" width="15" height="15"><path d="M8 1.6l5 1.9v4.3c0 3-2.1 5.2-5 6.6-2.9-1.4-5-3.6-5-6.6V3.5l5-1.9z" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linejoin="round" /></svg>
        </span>
        <div class="shield-text">
          <span class="shield-title">Shield</span>
          <span class="shield-sub">0 requests blocked</span>
        </div>
      </div>
    </div>
  </aside>

  <section class="main">
    <header class="toolbar">
      <div class="nav-group">
        <button class="nav-btn" aria-label="Back">
          <svg viewBox="0 0 16 16" width="15" height="15"><path d="M9.8 3.4L5.2 8l4.6 4.6" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" /></svg>
        </button>
        <button class="nav-btn" aria-label="Forward" disabled>
          <svg viewBox="0 0 16 16" width="15" height="15"><path d="M6.2 3.4L10.8 8l-4.6 4.6" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" /></svg>
        </button>
        <button class="nav-btn" aria-label="Reload">
          <svg viewBox="0 0 16 16" width="14" height="14"><path d="M13 8a5 5 0 1 1-1.5-3.6M13 2.6v2.9h-2.9" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" /></svg>
        </button>
      </div>

      <div class="omnibox" role="search">
        <span class="omni-dot" aria-hidden="true"></span>
        <span class="omni-url">{active.url}</span>
        <span class="omni-key">Ctrl L</span>
      </div>

      <div class="tool-group">
        <button class="tool-btn" aria-label="Shield">
          <svg viewBox="0 0 16 16" width="15" height="15"><path d="M8 1.6l5 1.9v4.3c0 3-2.1 5.2-5 6.6-2.9-1.4-5-3.6-5-6.6V3.5l5-1.9z" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linejoin="round" /></svg>
        </button>
        <button class="tool-btn" aria-label="Menu">
          <svg viewBox="0 0 16 16" width="15" height="15"><circle cx="8" cy="3.6" r="1.3" fill="currentColor" /><circle cx="8" cy="8" r="1.3" fill="currentColor" /><circle cx="8" cy="12.4" r="1.3" fill="currentColor" /></svg>
        </button>
      </div>
    </header>

    <main class="viewport">
      <div class="backdrop" aria-hidden={active.url !== 'kaze://newtab'}>
        <div class="glow"></div>
        <div class="backdrop-inner">
          <div class="backdrop-mark">k</div>
          <h1 class="backdrop-title">kaze</h1>
          <p class="backdrop-tagline">a quiet browser</p>
        </div>
        <div class="backdrop-foot">UI shell · CEF 158 · Svelte 5</div>
      </div>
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

  .brand-mark {
    display: grid;
    place-items: center;
    width: 22px;
    height: 22px;
    border-radius: 7px;
    background: linear-gradient(145deg, #b9ccff, #7d9cf0);
    color: #0f1220;
    font-size: 13px;
    font-weight: 700;
    letter-spacing: -0.02em;
  }

  .brand-name {
    font-size: 14px;
    font-weight: 600;
    letter-spacing: 0.04em;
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

  .tab-title {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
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
  }

  .sidebar-footer {
    padding: 10px;
  }

  .shield-card {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 9px 10px;
    border-radius: 12px;
    background: rgba(255, 255, 255, 0.03);
    border: 1px solid var(--border);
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

  .omni-dot {
    flex: none;
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: var(--accent);
    box-shadow: 0 0 0 3px var(--accent-soft);
  }

  .omni-url {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
    font-size: 13px;
    color: var(--text-soft);
    letter-spacing: 0.005em;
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

  .backdrop-mark {
    display: grid;
    place-items: center;
    width: 56px;
    height: 56px;
    margin-bottom: 14px;
    border-radius: 18px;
    background: linear-gradient(145deg, #b9ccff, #7d9cf0);
    color: #0f1220;
    font-size: 30px;
    font-weight: 700;
    letter-spacing: -0.03em;
    box-shadow: 0 18px 50px rgba(125, 156, 240, 0.28);
  }

  .backdrop-title {
    margin: 0;
    font-size: 34px;
    font-weight: 300;
    letter-spacing: 0.14em;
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
