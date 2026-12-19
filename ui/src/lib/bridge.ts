// Typed bridge between the Svelte UI and the Rust shell.
//
// * UI -> shell: `window.cefQuery` (injected by CEF's message router in the
//   browser's render process) carrying JSON `UiCommand`.
// * shell -> UI: the shell calls `window.__bamEmit(event)` with JSON
//   `ShellEvent` via ExecuteJavaScript.
//
// The types below mirror `crates/ipc/src/lib.rs` one-to-one.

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

export type ShellEvent = {
  type: 'tabsChanged'
  tabs: TabInfo[]
  active: number | null
}

export type WindowAction = 'minimize' | 'maximizeToggle' | 'close' | 'dragStart'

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
  | { type: 'windowControl'; action: WindowAction }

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
  }
}

export const NEWTAB_URL = 'bam://newtab'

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
