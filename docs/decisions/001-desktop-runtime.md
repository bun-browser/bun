# ADR-001: Run the browser and its local services in one Rust application

Accepted on 2026-12-22 for the development branch.

## Context

The browser needs the controls and settings of the Svelte version in
`377b946`, local automation and an offline profile. A separate frontend build,
a bundled CEF distribution and a hosted counter all add requirements for
installation or operation. A future Servo integration should be able to reuse
the tab model and automation protocol.

## Decision

- **Dioxus Desktop with Wry.** Dioxus exposes the native window, event loop and
  WebView in the same Rust process as component state. This lets the shell
  position child views directly, including both sides of a split. Leptos was
  also considered. Its browser-based rendering path would require a separate
  host integration for these native operations. The trusted Dioxus document
  has its own WebView and never navigates to a site.
- **System page engines.** Use WebView2, WebKitGTK or WKWebView through
  [`Renderer` and `Page`](../../crates/browser/src/engine/mod.rs). The OS supplies
  the engine and its updates. A replacement engine would implement those
  traits, translate its callbacks to `Event` and supply its own integration
  with platform windows, profiles, downloads and permissions.
- **One automation implementation.** The official `rmcp` SDK exposes the same
  tools over stdio and Streamable HTTP. Commands cross a bounded channel.
  The GUI thread owns all native handles; response channels let it complete a
  request when the engine reports success or failure. The first window owns
  the command receiver, so a tab ID always identifies a tab in that window.
- **Local persistence.** SQLite transactions let profile migration, recovery
  and concurrent edits share one consistency check. A Tokio task serves the
  counter on loopback. The handler can be adapted to a different backend
  later. Only trusted application actions use the native HTTP client; making
  it a public proxy would give arbitrary pages access to local services.

## Consequences

There is a single Cargo build. A graphical session and a compatible system
WebView are required at runtime, even for stdio. The Dioxus interpreter and
page operations still use web platform APIs. System engines differ in network
hooks, downloads and site data portability. See the [platform table](../DEVELOPMENT.md#platforms),
[feature limits](../DEVELOPMENT.md#feature-boundaries) and [MCP access model](../MCP.md).
