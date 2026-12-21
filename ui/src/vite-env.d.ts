/// Build-time developer-edition flag injected by Vite (`define`).
/// `true` only when the UI is built with `BUN_DEV_BUILD=1`; the normal
/// release build sets it to `false` so developer-only strings are tree-shaken.
declare const __BUN_DEV__: boolean
