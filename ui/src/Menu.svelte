<script lang="ts">
  import { onMount } from 'svelte'
  import { send, type MenuAction } from './lib/bridge'
  import { applyThemeFromParams } from './lib/theme'
  import { t } from './lib/i18n.svelte'

  type MenuEntry = { action: MenuAction; label: string; shortcut?: string; icon: string }

  const SECTIONS: MenuEntry[][] = [
    [
      { action: 'newTab', label: 'New Tab', shortcut: 'Ctrl+T', icon: 'newtab' },
      { action: 'newWindow', label: 'New Window', shortcut: 'Ctrl+N', icon: 'newwindow' },
    ],
    [
      { action: 'history', label: 'History', shortcut: 'Ctrl+H', icon: 'history' },
      { action: 'downloads', label: 'Downloads', shortcut: 'Ctrl+J', icon: 'downloads' },
      { action: 'extensions', label: 'Extensions', icon: 'extensions' },
    ],
    [
      { action: 'widgets', label: 'Widgets', icon: 'widgets' },
      { action: 'settings', label: 'Settings', shortcut: 'Ctrl+,', icon: 'settings' },
      { action: 'help', label: 'Help & Guide', icon: 'help' },
      { action: 'about', label: 'About Bun', icon: 'about' },
    ],
    [{ action: 'exit', label: 'Exit', shortcut: 'Alt+F4', icon: 'exit' }],
  ]

  let menuEl: HTMLDivElement | undefined = $state()

  function choose(action: MenuAction) {
    void send({ type: 'menuAction', action })
  }

  function items(): HTMLElement[] {
    return [...(menuEl?.querySelectorAll<HTMLElement>('.menu-item') ?? [])]
  }

  function moveFocus(delta: number) {
    const list = items()
    if (list.length === 0) return
    const index = list.indexOf(document.activeElement as HTMLElement)
    const next = (index + delta + list.length) % list.length
    list[next]?.focus()
  }

  function onKeydown(e: KeyboardEvent) {
    if (e.key === 'Escape') {
      e.preventDefault()
      e.stopPropagation()
      void send({ type: 'closeMenu' })
    } else if (e.key === 'ArrowDown') {
      e.preventDefault()
      moveFocus(1)
    } else if (e.key === 'ArrowUp') {
      e.preventDefault()
      moveFocus(-1)
    } else if (e.key === 'Home') {
      e.preventDefault()
      items()[0]?.focus()
    } else if (e.key === 'End') {
      e.preventDefault()
      items().at(-1)?.focus()
    }
  }

  onMount(() => {
    // The popup is a separate document: the shell passes the active theme in
    // the URL (?accent=%23rrggbb&style=...&pastel=...).
    applyThemeFromParams(document.documentElement)
    window.addEventListener('keydown', onKeydown)

    const report = () => {
      if (!menuEl) return
      void send({ type: 'resizeMenu', height: Math.ceil(menuEl.getBoundingClientRect().height) })
    }

    // Report synchronously too: rAF/ResizeObserver are paused when Chromium
    // considers the popup window occluded/hidden.
    let focused = false
    const focusFirst = () => {
      if (focused) return
      focused = true
      items()[0]?.focus({ preventScroll: true })
    }
    report()
    queueMicrotask(() => {
      report()
      focusFirst()
    })
    const reportTimer = setTimeout(() => {
      report()
      focusFirst()
    }, 120)
    void document.fonts?.ready.then(report).catch(() => {})
    requestAnimationFrame(() => {
      report()
      focusFirst()
    })

    const observer = new ResizeObserver(report)
    if (menuEl) observer.observe(menuEl)

    return () => {
      clearTimeout(reportTimer)
      window.removeEventListener('keydown', onKeydown)
      observer.disconnect()
    }
  })
</script>

{#snippet menuIcon(name: string)}
  {#if name === 'newtab'}
    <svg viewBox="0 0 16 16" width="16" height="16"><rect x="2" y="2.6" width="12" height="10.8" rx="2.4" fill="none" stroke="currentColor" stroke-width="1.4" /><path d="M8 5.6v4.8M5.6 8h4.8" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" /></svg>
  {:else if name === 'newwindow'}
    <svg viewBox="0 0 16 16" width="16" height="16"><rect x="2" y="4.4" width="9.4" height="8.6" rx="2" fill="none" stroke="currentColor" stroke-width="1.4" /><path d="M5 4.4V3.8A1.8 1.8 0 0 1 6.8 2h5.4A1.8 1.8 0 0 1 14 3.8v5.4A1.8 1.8 0 0 1 12.2 11h-.8" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linejoin="round" /></svg>
  {:else if name === 'history'}
    <svg viewBox="0 0 16 16" width="16" height="16"><path d="M2.6 8a5.4 5.4 0 1 0 1.6-3.8M2.4 2.4v2.7h2.7" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" /><path d="M8 5.2V8l2 1.4" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" /></svg>
  {:else if name === 'downloads'}
    <svg viewBox="0 0 16 16" width="16" height="16"><path d="M8 2.2v7.4M5 6.8L8 9.8l3-3M2.8 12.2h10.4" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" /></svg>
  {:else if name === 'extensions'}
    <svg viewBox="0 0 16 16" width="16" height="16"><path d="M6.2 2.2h2.1a1.3 1.3 0 0 1 0 2.6v1.3h2.6a1.3 1.3 0 0 1 0 2.6H8.3v2.6a1.3 1.3 0 0 1-2.6 0V9.4H3.6a1.3 1.3 0 0 1 0-2.6h2.1V4.8a1.3 1.3 0 0 1 .5-2.6z" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linejoin="round" /></svg>
  {:else if name === 'widgets'}
    <svg viewBox="0 0 16 16" width="16" height="16"><rect x="2" y="2" width="5" height="5" rx="1.4" fill="none" stroke="currentColor" stroke-width="1.4" /><rect x="9" y="2" width="5" height="5" rx="1.4" fill="none" stroke="currentColor" stroke-width="1.4" /><rect x="2" y="9" width="5" height="5" rx="1.4" fill="none" stroke="currentColor" stroke-width="1.4" /><rect x="9" y="9" width="5" height="5" rx="1.4" fill="none" stroke="currentColor" stroke-width="1.4" /></svg>
  {:else if name === 'settings'}
    <svg viewBox="0 0 16 16" width="16" height="16"><circle cx="8" cy="8" r="2.2" fill="none" stroke="currentColor" stroke-width="1.4" /><path d="M8 1.8v1.6M8 12.6v1.6M1.8 8h1.6M12.6 8h1.6M3.6 3.6l1.1 1.1M11.3 11.3l1.1 1.1M12.4 3.6l-1.1 1.1M4.7 11.3l-1.1 1.1" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" /></svg>
  {:else if name === 'about'}
    <svg viewBox="0 0 16 16" width="16" height="16"><circle cx="8" cy="8" r="6" fill="none" stroke="currentColor" stroke-width="1.4" /><path d="M8 7.4v3.4M8 5.2h.01" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" /></svg>
  {:else if name === 'help'}
    <svg viewBox="0 0 16 16" width="16" height="16"><path d="M3 2.8h7.4A2.6 2.6 0 0 1 13 5.4v7.8H5.2A2.2 2.2 0 0 0 3 15.4V2.8z" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linejoin="round" /><path d="M5.2 13.2H13" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" /></svg>
  {:else if name === 'exit'}
    <svg viewBox="0 0 16 16" width="16" height="16"><path d="M3.6 3.6l8.8 8.8M12.4 3.6l-8.8 8.8" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" /></svg>
  {/if}
{/snippet}

<div class="menu" bind:this={menuEl} role="menu" aria-label={t('Browser menu')}>
  <div class="menu-head">
    <img class="menu-avatar" src="./bun-icon.png" alt="" draggable="false" />
    <span class="menu-name">Bun</span>
    <span class="menu-version">{t('a quiet browser')}</span>
  </div>
  <div class="menu-sep" role="separator"></div>

  {#each SECTIONS as section, i (i)}
    {#if i > 0}
      <div class="menu-sep" role="separator"></div>
    {/if}
    {#each section as item (item.label)}
      <button type="button" class="menu-item" role="menuitem" onclick={() => choose(item.action)}>
        <span class="menu-icon" aria-hidden="true">{@render menuIcon(item.icon)}</span>
        <span class="menu-label">{t(item.label)}</span>
        {#if item.shortcut}
          <span class="menu-shortcut" dir="ltr">{item.shortcut}</span>
        {/if}
      </button>
    {/each}
  {/each}
</div>

<style>
  .menu {
    box-sizing: border-box;
    display: flex;
    flex-direction: column;
    width: 100%;
    padding: 6px;
    background: var(--sidebar);
    border: 1px solid var(--border);
    border-radius: 18px;
  }

  .menu-head {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 6px 10px 7px;
  }

  .menu-avatar {
    width: 22px;
    height: 22px;
    object-fit: contain;
    pointer-events: none;
  }

  :root[data-surface='pastel'][data-pastel='light'] .menu-avatar {
    filter: brightness(0) saturate(100%) opacity(0.82);
  }

  .menu-name {
    font-size: 13px;
    font-weight: 600;
    color: var(--text);
  }

  .menu-version {
    margin-left: auto;
    font-size: 11px;
    color: var(--muted);
  }

  .menu-sep {
    height: 1px;
    margin: 5px 8px;
    background: var(--border);
  }

  .menu-item {
    display: flex;
    align-items: center;
    gap: 11px;
    width: 100%;
    height: 34px;
    padding: 0 10px;
    border-radius: 11px;
    color: var(--text);
    font-size: 13px;
    text-align: start;
    outline: none;
    transition: background 100ms ease;
  }

  .menu-item:hover,
  .menu-item:focus-visible {
    background: var(--surface-hover);
  }

  .menu-icon {
    display: grid;
    place-items: center;
    flex: none;
    width: 18px;
    height: 18px;
    color: var(--text-soft);
    transition: color 100ms ease;
  }

  .menu-item:hover .menu-icon,
  .menu-item:focus-visible .menu-icon {
    color: var(--accent-text);
  }

  .menu-label {
    flex: 1;
    min-width: 0;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .menu-shortcut {
    flex: none;
    font-size: 11.5px;
    color: var(--muted);
    letter-spacing: 0.01em;
    direction: ltr;
    unicode-bidi: isolate;
  }
</style>
