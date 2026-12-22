# Bun Browser

Bun is a desktop browser written in Rust. It uses WebView2 on Windows,
WebKitGTK on Linux and a WKWebView adapter on macOS. Tabs, profiles and the
optional local [Model Context Protocol](docs/MCP.md) server run in the desktop app.
This branch is a development version. [Platform status and limitations](docs/DEVELOPMENT.md#platforms)
describe what has actually been exercised.

## Build and run

Install stable Rust and the [native prerequisites](docs/DEVELOPMENT.md#prerequisites).
Run these commands from the workspace root:

```text
cargo bun -wMCP --target release --feature MCP-server
```

The equivalent Cargo command is `cargo build --locked --release -p bun-browser --features MCP-server`.
To omit MCP, use `cargo build --locked --release -p bun-browser`. There is no
frontend build step, script runner, hosted database or bundled browser engine.

| Action | Command after building |
| --- | --- |
| Open the regular profile | `target/release/bun-browser` |
| Open a page | `target/release/bun-browser -- https://example.org/` |
| Use a temporary profile | `target/release/bun-browser --ephemeral` |
| Use a separate persistent profile | `target/release/bun-browser --profile-dir ./my-profile` |
| Let a local MCP client start Bun | `target/release/bun-browser --mcp stdio` |
| Start the local HTTP/SSE endpoint | `target/release/bun-browser --mcp http --port 39847` |

On Windows the executable is `target\release\bun-browser.exe`. The MCP server
starts only with `--mcp`. Both transports open a real browser window and default
to a fresh temporary profile. **Any process that can reach the HTTP port can
read pages and execute JavaScript.** Prefer stdio on shared machines.

[MCP guide](docs/MCP.md) · [Claude Desktop](configs/claude_desktop_config.json) ·
[OpenCode](configs/opencode.json) · [Codex](configs/codex.toml)

## In the browser

- `Ctrl+L` focuses the address bar. `Ctrl+T`, `Ctrl+W`, `Ctrl+Shift+T` and
  `Ctrl+N` open, close and restore tabs, or create a window. Drag a tab to the
  edge of another tab to split the view.
- `Ctrl+D` bookmarks the current page. `Ctrl+B`, `Ctrl+H` and `Ctrl+J` open
  bookmarks, history and downloads. `Ctrl+F` opens find or selects the current
  query. With find open, use `F3` or `Shift+F3` to move between matches.
- Windows and Linux save the download response from the page, including files
  generated in a tab and responses to forms. Bun asks where to save by default.
  [Download controls](docs/DEVELOPMENT.md#downloads) depend on the WebView.
- `Ctrl+,` opens settings. Choose the search engine, language, accent, surface,
  top tabs or a left/right sidebar. Search across sections by setting, hint or
  keyword. Escape clears a search before closing the panel.
- Shield includes six local filter lists. Add an HTTPS list or refresh enabled
  lists in Privacy & Security. `Ctrl+Shift+E` selects an element to hide.
  Pin Shield in **Widgets** to move the blocked request count from the menu
  to the tab bar or sidebar.
- **Help & Guide** opens a single page with links to all 15 topics, including
  keyboard shortcuts, backup options and known limitations.
- **Extensions** accepts Manifest V2/V3 packages containing content scripts
  or a toolbar popup. Read the [compatibility notes](docs/DEVELOPMENT.md#extensions)
  before installing.
- On Windows and Linux, **Settings → About → Check for updates** fetches
  release information on demand. Downloading and opening a package are
  separate actions.

## Profiles and privacy

The default profile is `Bun/profiles/default` under the OS local data directory.
Use **Settings → About → Open profile folder** to find it. Bun keeps settings,
windows, bookmarks, history, downloads and the local counter in `bun.sqlite3`.
The system WebView manages its own website data. On first use, Bun can read
legacy JSON files in that directory. Back up the entire closed profile before
switching versions. Do not run two processes against the same profile.

Restored tabs wait for selection before loading. **Settings → Transfer & Backup**
previews a `.bun` archive before changing the profile. Settings keys are
unencrypted and may include private URLs. Full snapshots require a password and
a persistent profile. They include the library, cookies available through a
live WebView, `localStorage` from loaded origins and imported site data still
waiting to be restored. Finish downloads and save any work in open pages
before exporting or restoring a full snapshot. Both actions restart the desktop
browser and reopen the saved windows. Before restoring, Bun asks you to choose
a password for a recovery copy of your current data. Keep that password.
In an MCP session with a persistent profile, Bun performs both actions in
the running process to keep the connection open.
See [transfer limits](docs/DEVELOPMENT.md#profiles-and-transfer) before relying on a snapshot.

Bun has no analytics sender, account, cloud sync, automatic update check or
periodic list downloads. Secure DNS and Tor routing are opt-in and take
effect after restart. Tor mode can use a local SOCKS5 service or a
[Tor Expert Bundle you supply](docs/DEVELOPMENT.md#tor-routing). The OS,
installed WebView runtime, visited sites and user extensions have their own
network behavior. See [security and network boundaries](SECURITY.md).

## Default browser

Place the executable at its permanent path first. `bun-browser --register`
registers HTTP and HTTPS handlers for the current user. `bun-browser --set-default`
also requests selection. This is available from **Settings → About → Default
browser**. Windows and macOS require confirmation in system settings. See
[OS-specific behavior](docs/DEVELOPMENT.md#default-browser-registration).

[Development](docs/DEVELOPMENT.md) · [Release build](docs/RELEASING.md) ·
[Third-party notices](LICENSES.txt) · [Report a security issue](SECURITY.md)
