# Bun Browser

Bun is a desktop browser for Windows and Linux. It has built-in content
blocking, split tabs, a choice of top or side tabs and 30 interface languages.
Your bookmarks and history stay on your computer. No account is required.

**[Download Bun 2.0.0](https://github.com/bun-browser/bun/releases/tag/v2.0.0)** ·
[Установка и обновление на русском](docs/INSTALL.ru.md)

| Platform | Download and install |
| --- | --- |
| Windows 10/11 x64 | Run [BunSetup-2.0.0.exe](https://github.com/bun-browser/bun/releases/download/v2.0.0/BunSetup-2.0.0.exe). Requires [Microsoft Edge WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/). |
| Debian 12 / compatible x64 desktops | Download the [Debian package](https://github.com/bun-browser/bun/releases/download/v2.0.0/bun_2.0.0_amd64.deb) and run `sudo apt install ./bun_2.0.0_amd64.deb` in the download folder. |
| RPM-based Linux x64 | Download the [RPM package](https://github.com/bun-browser/bun/releases/download/v2.0.0/bun-2.0.0-1.x86_64.rpm) and run `sudo dnf install ./bun-2.0.0-1.x86_64.rpm`. |
| Linux x64, per user | Download the [native installer](https://github.com/bun-browser/bun/releases/download/v2.0.0/BunSetup-2.0.0-linux-x86_64.run) or [AppImage](https://github.com/bun-browser/bun/releases/download/v2.0.0/Bun-2.0.0-x86_64.AppImage). See [Linux](#linux). |

These are unsigned builds. Check the [SHA-256 sums](https://github.com/bun-browser/bun/releases/download/v2.0.0/SHA256SUMS)
before launching. See [platform coverage](docs/DEVELOPMENT.md#platforms).

## Updating from Bun 1.0

1. Save your work, finish downloads and **back up the profile with Bun closed**.
   The usual path is `%LOCALAPPDATA%\Bun\profiles\default` on Windows or
   `~/.local/share/Bun/profiles/default` on Linux.
2. Check that [WebView2 on Windows](https://developer.microsoft.com/microsoft-edge/webview2/)
   or the [Linux runtime libraries](docs/DEVELOPMENT.md#prerequisites) are installed.
   Reopen Bun and choose **Settings → About → Check for updates**.
   On Windows or a per-user Linux installation, select **Download and install**.
   For a system package, install the new `.deb` or `.rpm` of the same type.
   For AppImage, close Bun and replace the old file. The downloads above
   also work if the update check is unavailable.
3. Check your bookmarks, settings, history and tabs. On first run Bun 2 imports
   the old files into SQLite and keeps the originals. Sign in to sites again and
   reinstall compatible extensions. Site sessions and extension installations
   from the previous engine do not migrate automatically. If you used Tor,
   [configure a local Tor service or bundle](docs/DEVELOPMENT.md#tor-routing).

Keep the backup until you have checked the new profile. Changes made in Bun 2
are not synchronized back to Bun 1. [Migration and recovery](docs/DEVELOPMENT.md#moving-from-the-cef-version).

## Linux

All Linux packages use the **system WebKitGTK 4.1** runtime. See
[runtime packages](docs/DEVELOPMENT.md#prerequisites) before using the per-user
installer or AppImage. For an installation without root, run these commands
in the download folder:

```text
chmod +x BunSetup-2.0.0-linux-x86_64.run
./BunSetup-2.0.0-linux-x86_64.run
```

Open Bun from the applications menu. The installer writes to `~/.local/opt/bun`
and adds `~/.local/bin/bun-browser` if available. To run without installing,
make `Bun-2.0.0-x86_64.AppImage` executable and open it instead.

## For developers

Bun is written in Rust, with Dioxus Desktop and a system WebView. The adapters
use WebView2 on Windows, WebKitGTK on Linux and WKWebView on macOS. The macOS
adapter is experimental. The optional [Model Context Protocol](docs/MCP.md)
server is included in these downloads and stays off during regular browsing.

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
