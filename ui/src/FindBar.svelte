<script lang="ts">
  import { onMount } from 'svelte'
  import { send } from './lib/bridge'

  let inputEl: HTMLInputElement | undefined = $state()
  let query = $state('')
  let matchCase = $state(false)
  let count = $state(0)
  let active = $state(0)
  let timer: ReturnType<typeof setTimeout> | undefined

  function run(findNext: boolean, forward = true) {
    if (!query) {
      count = 0
      active = 0
      void send({ type: 'find', text: '', forward: true, matchCase, findNext: false })
      return
    }
    void send({ type: 'find', text: query, forward, matchCase, findNext })
  }

  function scheduleSearch() {
    if (timer) clearTimeout(timer)
    if (!query) {
      run(false)
      return
    }
    timer = setTimeout(() => run(false), 90)
  }

  function onInput() {
    scheduleSearch()
  }

  function onKeydown(e: KeyboardEvent) {
    if (e.key === 'Enter') {
      e.preventDefault()
      if (timer) clearTimeout(timer)
      run(true, !e.shiftKey)
    } else if (e.key === 'Escape') {
      e.preventDefault()
      e.stopPropagation()
      close()
    }
  }

  function step(forward: boolean) {
    if (timer) clearTimeout(timer)
    run(true, forward)
  }

  function toggleMatchCase() {
    matchCase = !matchCase
    if (timer) clearTimeout(timer)
    run(false)
  }

  function close() {
    void send({ type: 'closeFind' })
  }

  const status = $derived.by(() => {
    if (!query) return ''
    if (count === 0) return 'No results'
    return `${active}/${count}`
  })

  onMount(() => {
    // The popup is a separate document: pick up the theme from the URL.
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

    window.__bamFindFocus = () => {
      inputEl?.focus()
      inputEl?.select()
    }
    window.__bamFindNext = (direction: number) => {
      if (query) step(direction >= 0)
    }
    window.__bamFindResult = (nextCount: number, nextActive: number) => {
      count = nextCount
      active = nextActive
    }
    requestAnimationFrame(() => {
      inputEl?.focus()
    })

    return () => {
      if (timer) clearTimeout(timer)
      window.__bamFindFocus = undefined
      window.__bamFindNext = undefined
      window.__bamFindResult = undefined
    }
  })
</script>

<div class="findbar" role="search" aria-label="Find in page">
  <span class="find-icon" aria-hidden="true">
    <svg viewBox="0 0 16 16" width="15" height="15"><circle cx="7.2" cy="7.2" r="4.2" fill="none" stroke="currentColor" stroke-width="1.4" /><path d="M10.4 10.4l3 3" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" /></svg>
  </span>
  <input
    bind:this={inputEl}
    class="find-input"
    type="text"
    value={query}
    placeholder="Find in page"
    aria-label="Find in page"
    spellcheck="false"
    autocomplete="off"
    oninput={(e) => {
      query = e.currentTarget.value
      onInput()
    }}
    onkeydown={onKeydown}
  />
  {#if status}
    <span class="find-count" class:none={count === 0} aria-live="polite">{status}</span>
  {/if}
  <button
    type="button"
    class="find-btn text"
    class:on={matchCase}
    aria-label="Match case"
    aria-pressed={matchCase}
    title="Match case"
    onclick={toggleMatchCase}
  >Aa</button>
  <button type="button" class="find-btn" aria-label="Previous match" title="Previous match (Shift+F3)" onclick={() => step(false)}>
    <svg viewBox="0 0 16 16" width="15" height="15"><path d="M4 9.8L8 5.8l4 4" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" /></svg>
  </button>
  <button type="button" class="find-btn" aria-label="Next match" title="Next match (F3)" onclick={() => step(true)}>
    <svg viewBox="0 0 16 16" width="15" height="15"><path d="M4 6.2L8 10.2l4-4" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" /></svg>
  </button>
  <button type="button" class="find-btn" aria-label="Close find bar" title="Close (Esc)" onclick={close}>
    <svg viewBox="0 0 16 16" width="14" height="14"><path d="M3.8 3.8l8.4 8.4M12.2 3.8l-8.4 8.4" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" /></svg>
  </button>
</div>

<style>
  .findbar {
    box-sizing: border-box;
    display: flex;
    align-items: center;
    gap: 4px;
    width: 100%;
    height: 100%;
    padding: 0 7px 0 12px;
    background: var(--sidebar);
    border: 1px solid var(--border-strong);
    border-radius: 14px;
  }

  .find-icon {
    display: grid;
    place-items: center;
    flex: none;
    color: var(--muted);
  }

  .find-input {
    flex: 1;
    min-width: 0;
    height: 100%;
    padding: 0 6px;
    border: none;
    background: transparent;
    color: var(--text);
    font-family: inherit;
    font-size: 13px;
    outline: none;
  }

  .find-input::placeholder {
    color: var(--muted);
  }

  .find-input::selection {
    background: color-mix(in srgb, var(--accent) 45%, transparent);
  }

  .find-count {
    flex: none;
    padding: 0 4px;
    color: var(--muted);
    font-size: 11.5px;
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }

  .find-count.none {
    color: var(--danger);
  }

  .find-btn {
    display: grid;
    place-items: center;
    flex: none;
    width: 28px;
    height: 28px;
    border-radius: 8px;
    color: var(--muted);
    transition: background 110ms ease, color 110ms ease;
  }

  .find-btn.text {
    width: 30px;
    font-size: 12px;
    font-weight: 650;
    letter-spacing: 0.01em;
  }

  .find-btn:hover {
    background: var(--surface-hover);
    color: var(--text);
  }

  .find-btn.on {
    background: var(--accent-soft);
    color: var(--accent);
  }

  .find-btn:focus-visible {
    outline: 2px solid color-mix(in srgb, var(--accent) 70%, transparent);
    outline-offset: -2px;
  }
</style>
