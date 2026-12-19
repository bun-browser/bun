<script lang="ts">
  import { onMount } from 'svelte'
  import { send, type BookmarkInfo, type ShellEvent } from './lib/bridge'

  let bookmarks = $state<BookmarkInfo[]>([])
  let renamingId = $state<number | null>(null)
  let renameValue = $state('')
  let menu = $state<{ id: number; x: number; y: number } | null>(null)
  let panelEl: HTMLDivElement | undefined = $state()

  const sorted = $derived([...bookmarks].sort((a, b) => b.createdAt - a.createdAt))

  function letterOf(title: string, url: string): string {
    const trimmed = title.trim()
    if (trimmed) return trimmed.charAt(0).toUpperCase()
    try {
      return new URL(url).hostname.charAt(0).toUpperCase()
    } catch {
      return '★'
    }
  }

  function hueOf(url: string): number {
    let hue = 0
    for (let i = 0; i < url.length; i++) hue = (hue * 31 + url.charCodeAt(i)) >>> 0
    return hue % 360
  }

  function focusRename(node: HTMLInputElement) {
    node.focus()
    node.select()
  }

  function openBookmark(bookmark: BookmarkInfo) {
    if (renamingId === bookmark.id) return
    menu = null
    void send({ type: 'newTab', url: bookmark.url })
  }

  function openMenu(event: MouseEvent, bookmark: BookmarkInfo) {
    event.preventDefault()
    event.stopPropagation()
    const rect = panelEl?.getBoundingClientRect()
    const maxX = rect ? Math.max(4, rect.width - 132) : 200
    const maxY = rect ? Math.max(4, rect.height - 78) : 200
    const x = rect ? Math.min(Math.max(4, event.clientX - rect.left), maxX) : 8
    const y = rect ? Math.min(Math.max(4, event.clientY - rect.top), maxY) : 8
    menu = { id: bookmark.id, x, y }
  }

  function startRename(bookmark: BookmarkInfo) {
    menu = null
    renamingId = bookmark.id
    renameValue = bookmark.title
  }

  function renameFromMenu() {
    const id = menu?.id
    menu = null
    const bookmark = sorted.find((item) => item.id === id)
    if (bookmark) startRename(bookmark)
  }

  function deleteFromMenu() {
    const id = menu?.id
    menu = null
    if (id !== undefined) void send({ type: 'removeBookmark', id })
  }

  function saveRename(id: number) {
    if (renamingId !== id) return
    const title = renameValue.trim()
    renamingId = null
    if (title) void send({ type: 'renameBookmark', id, title })
  }

  function cancelRename() {
    renamingId = null
  }

  function toggleCurrent() {
    menu = null
    void send({ type: 'toggleBookmark' })
  }

  function close() {
    void send({ type: 'closeBookmarksPanel' })
  }

  function onKeydown(event: KeyboardEvent) {
    if (event.key !== 'Escape') return
    event.preventDefault()
    event.stopPropagation()
    if (renamingId !== null) {
      cancelRename()
      return
    }
    if (menu) {
      menu = null
      return
    }
    close()
  }

  function onWindowPointerDown(event: PointerEvent) {
    if (menu && !(event.target as HTMLElement | null)?.closest('.bm-context')) {
      menu = null
    }
  }

  onMount(() => {
    // The popup is a separate document: the shell passes the active theme in
    // the URL (?accent=%23rrggbb&style=...&pastel=...).
    const params = new URLSearchParams(location.search)
    const root = document.documentElement
    root.dataset.surface = params.get('style') || 'matte'
    root.dataset.pastel = params.get('pastel') || 'light'
    const accent = params.get('accent') || '#9db8ff'
    const mixed =
      root.dataset.surface === 'pastel' && root.dataset.pastel === 'light'
        ? `color-mix(in srgb, ${accent} 72%, #1d1830)`
        : accent
    root.style.setProperty('--accent', mixed)
    window.__bamEmit = (event: ShellEvent) => {
      if (event.type === 'bookmarksChanged') bookmarks = event.bookmarks
    }
    window.addEventListener('keydown', onKeydown)
    window.addEventListener('pointerdown', onWindowPointerDown)
    void send({ type: 'requestBookmarks' })

    const report = () => {
      if (!panelEl) return
      const height = Math.ceil(panelEl.getBoundingClientRect().height)
      if (height > 0) void send({ type: 'resizeBookmarksPanel', height })
    }
    requestAnimationFrame(report)
    const observer = new ResizeObserver(report)
    if (panelEl) observer.observe(panelEl)
    return () => {
      window.removeEventListener('keydown', onKeydown)
      window.removeEventListener('pointerdown', onWindowPointerDown)
      window.__bamEmit = undefined
      observer.disconnect()
    }
  })
</script>

<div
  class="bm-panel"
  bind:this={panelEl}
  role="dialog"
  aria-label="Bookmarks"
  tabindex="-1"
>
  <div class="bm-head">
    <span class="bm-title">Bookmarks</span>
    <span class="bm-count">{bookmarks.length}</span>
    <button
      type="button"
      class="bm-add"
      title="Add or remove the current page"
      aria-label="Add or remove the current page"
      onclick={(e) => {
        e.stopPropagation()
        toggleCurrent()
      }}
    >
      <svg viewBox="0 0 16 16" width="14" height="14"><path d="M8 3.2v9.6M3.2 8h9.6" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" /></svg>
    </button>
  </div>

  {#if sorted.length === 0}
    <div class="bm-empty">
      <svg viewBox="0 0 16 16" width="26" height="26" aria-hidden="true"><path d="M4 2.2h8a1 1 0 0 1 1 1v10.6l-5-3.1-5 3.1V3.2a1 1 0 0 1 1-1z" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linejoin="round" /></svg>
      <p>No bookmarks yet</p>
      <span>Press ★ in the toolbar or + above to save the current page.</span>
    </div>
  {:else}
    <div class="bm-grid" role="list">
      {#each sorted as bookmark (bookmark.id)}
        <div
          class="bm-tile"
          class:renaming={renamingId === bookmark.id}
          role="button"
          tabindex="0"
          title={`${bookmark.title}\n${bookmark.url}`}
          onclick={() => openBookmark(bookmark)}
          onkeydown={(e) => {
            if (e.key === 'Enter' || e.key === ' ') {
              e.preventDefault()
              openBookmark(bookmark)
            }
          }}
          oncontextmenu={(e) => openMenu(e, bookmark)}
        >
          <span
            class="bm-icon"
            class:has-icon={!!bookmark.icon}
            style={`--tile-hue:${hueOf(bookmark.url)}`}
          >
            {#if bookmark.icon}
              <img src={bookmark.icon} alt="" draggable="false" />
            {:else}
              <span class="bm-letter">{letterOf(bookmark.title, bookmark.url)}</span>
            {/if}
          </span>
          {#if renamingId === bookmark.id}
            <input
              class="bm-rename"
              aria-label="Bookmark name"
              spellcheck="false"
              autocomplete="off"
              bind:value={renameValue}
              use:focusRename
              onclick={(e) => e.stopPropagation()}
              onkeydown={(e) => {
                e.stopPropagation()
                if (e.key === 'Enter') {
                  e.preventDefault()
                  saveRename(bookmark.id)
                } else if (e.key === 'Escape') {
                  e.preventDefault()
                  cancelRename()
                }
              }}
              onblur={() => saveRename(bookmark.id)}
            />
          {:else}
            <span class="bm-name">{bookmark.title}</span>
          {/if}
        </div>
      {/each}
    </div>
  {/if}

  {#if menu}
    <div
      class="bm-context"
      role="menu"
      tabindex="-1"
      style={`left:${menu.x}px; top:${menu.y}px`}
    >
      <button type="button" class="bm-context-item" role="menuitem" onclick={renameFromMenu}>Rename</button>
      <button type="button" class="bm-context-item danger" role="menuitem" onclick={deleteFromMenu}>Delete</button>
    </div>
  {/if}
</div>

<style>
  .bm-panel {
    position: relative;
    box-sizing: border-box;
    width: 100%;
    padding: 10px;
    display: flex;
    flex-direction: column;
    gap: 8px;
    background: var(--sidebar);
    color: var(--text);
  }

  .bm-head {
    display: flex;
    align-items: center;
    gap: 7px;
    padding: 2px 2px 2px 4px;
  }

  .bm-title {
    font-size: 13px;
    font-weight: 650;
    letter-spacing: -0.01em;
    color: var(--text);
  }

  .bm-count {
    font-size: 11px;
    color: var(--muted);
  }

  .bm-add {
    display: grid;
    place-items: center;
    width: 26px;
    height: 26px;
    margin-left: auto;
    border-radius: 8px;
    color: var(--text-soft);
    transition: background 110ms ease, color 110ms ease;
  }

  .bm-add:hover {
    background: var(--surface-hover);
    color: var(--accent);
  }

  .bm-grid {
    display: grid;
    grid-template-columns: repeat(4, minmax(0, 1fr));
    gap: 8px 4px;
    max-height: 372px;
    padding: 2px;
    overflow-y: auto;
    overflow-x: hidden;
    scrollbar-width: thin;
    scrollbar-color: color-mix(in srgb, var(--text) 18%, transparent) transparent;
  }

  .bm-tile {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 5px;
    min-width: 0;
    padding: 6px 2px 5px;
    border-radius: 12px;
    cursor: pointer;
    outline: none;
    transition: background 110ms ease;
  }

  .bm-tile:hover,
  .bm-tile:focus-visible {
    background: var(--surface-hover);
  }

  .bm-tile:focus-visible {
    box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--accent) 55%, transparent);
  }

  .bm-icon {
    display: grid;
    place-items: center;
    flex: none;
    width: 56px;
    height: 56px;
    border-radius: 15px;
    overflow: hidden;
    background: hsl(var(--tile-hue) 42% 38%);
    color: #ffffff;
    box-shadow: inset 0 0 0 1px rgba(255, 255, 255, 0.08);
  }

  .bm-icon.has-icon {
    padding: 7px;
    background: color-mix(in srgb, var(--text) 5%, transparent);
    box-shadow: inset 0 0 0 1px var(--border);
  }

  .bm-icon img {
    display: block;
    width: 100%;
    height: 100%;
    object-fit: contain;
    pointer-events: none;
    border-radius: 7px;
  }

  .bm-letter {
    font-size: 20px;
    font-weight: 700;
    line-height: 1;
    user-select: none;
  }

  .bm-name {
    display: -webkit-box;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    -webkit-box-orient: vertical;
    overflow: hidden;
    width: 100%;
    color: var(--text);
    font-size: 11px;
    line-height: 1.25;
    text-align: center;
    overflow-wrap: anywhere;
  }

  .bm-rename {
    width: 100%;
    height: 23px;
    padding: 0 4px;
    border-radius: 6px;
    border: 1px solid color-mix(in srgb, var(--accent) 60%, transparent);
    background: var(--surface);
    color: var(--text);
    font: inherit;
    font-size: 11px;
    text-align: center;
    outline: none;
  }

  .bm-empty {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 6px;
    padding: 24px 12px 20px;
    color: var(--muted);
    font-size: 11.5px;
    text-align: center;
  }

  .bm-empty svg {
    color: color-mix(in srgb, var(--accent) 75%, var(--muted));
  }

  .bm-empty p {
    margin: 0;
    color: var(--text);
    font-size: 13px;
    font-weight: 600;
  }

  .bm-empty span {
    max-width: 230px;
    line-height: 1.4;
  }

  .bm-context {
    position: absolute;
    z-index: 20;
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 124px;
    padding: 4px;
    border-radius: 10px;
    border: 1px solid var(--border);
    background: var(--sidebar);
    box-shadow: 0 12px 34px rgba(0, 0, 0, 0.48);
  }

  .bm-context-item {
    padding: 6px 9px;
    border-radius: 7px;
    color: var(--text);
    font-size: 12.5px;
    text-align: left;
    transition: background 100ms ease, color 100ms ease;
  }

  .bm-context-item:hover {
    background: var(--surface-hover);
  }

  .bm-context-item.danger:hover {
    background: color-mix(in srgb, var(--danger) 18%, transparent);
    color: var(--danger);
  }
</style>
