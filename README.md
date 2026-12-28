<div align="center">
  <img src="docs/assets/banner.png" alt="Bun — a quiet browser" width="100%">
</div>

<p align="center">
  <img src="docs/assets/badge-windows.svg" alt="Windows 10 / 11" height="28">
  &nbsp;
  <img src="docs/assets/badge-linux.svg" alt="Linux x64" height="28">
  &nbsp;
  <img src="docs/assets/badge-languages.svg" alt="30 interface languages" height="28">
  &nbsp;
  <img src="docs/assets/badge-license.svg" alt="Open source" height="28">
</p>

<h1 align="center">Bun Browser</h1>

<p align="center">
  Block ads and trackers, organize tabs in a sidebar and browse two pages side by side.<br>
  Your bookmarks and history stay on your computer. No account required.
</p>

<p align="center">
  <a href="https://github.com/bun-browser/bun/releases/download/v2.3.3/Bun-2.3.3.exe"><img src="docs/assets/btn-windows.svg" alt="Download portable Bun for Windows x64" height="60"></a>
  &nbsp;&nbsp;
  <a href="#linux"><img src="docs/assets/btn-linux.svg" alt="Install Bun on Linux x64" height="60"></a>
</p>

<p align="center">
  <a href="#get-bun"><b>All downloads</b></a> ·
  <a href="https://bun-browser.bun-browser.workers.dev/"><b>Bun Browser website</b></a> ·
  <a href="docs/INSTALL.ru.md"><b>Установка на русском</b></a> ·
  <a href="#performance">Benchmarks</a> ·
  <a href="https://github.com/bun-browser/bun/releases/tag/v2.3.3">Release notes</a> ·
  <a href="#support-bun">Support Bun</a>
</p>

<div align="center">
  <img src="docs/assets/hero.png" alt="Bun new tab with the Glass sidebar on the left" width="100%">
</div>

## Why Bun

<table>
<tr>
<td width="33%" align="center" valign="top">
  <img src="docs/assets/icons/shield.svg" width="48" alt=""><br>
  <b>Built-in Shield</b><br><br>
  <sub>Block ads and trackers with seven filter lists or pick individual elements to hide.</sub>
</td>
<td width="33%" align="center" valign="top">
  <img src="docs/assets/icons/tor.svg" width="48" alt=""><br>
  <b>Optional Tor routing</b><br><br>
  <sub>Connect to a local Tor service or use your own Tor Expert Bundle.</sub>
</td>
<td width="33%" align="center" valign="top">
  <img src="docs/assets/icons/cloud-off.svg" width="48" alt=""><br>
  <b>Local profiles</b><br><br>
  <sub>Move your bookmarks, history and settings with a password-protected backup.</sub>
</td>
</tr>
<tr>
<td width="33%" align="center" valign="top">
  <img src="docs/assets/icons/palette.svg" width="48" alt=""><br>
  <b>Four finishes</b><br><br>
  <sub>Choose Matte, Glass, Pastel or Ribbed and set your own accent color.</sub>
</td>
<td width="33%" align="center" valign="top">
  <img src="docs/assets/icons/bolt.svg" width="48" alt=""><br>
  <b>Sleeping tabs</b><br><br>
  <sub>When you restore a session, pages load as you select their tabs.</sub>
</td>
<td width="33%" align="center" valign="top">
  <img src="docs/assets/icons/globe.svg" width="48" alt=""><br>
  <b>30 interface languages</b><br><br>
  <sub>Follow your system language or choose another one in Settings.</sub>
</td>
</tr>
</table>

## Privacy controls

<div align="center">
  <img src="docs/assets/privacy.png" alt="Privacy and Security settings with Secure DNS and Tor controls" width="100%">
</div>

Secure DNS and Tor are off by default for ordinary profiles. Choose
either option in **Settings → Privacy & Security** and restart Bun to apply it.
**Maximum privacy** opens a separate process and requires Tor. **Disposable tab**
keeps site data separate while using the window's existing network route.
In **Privacy & Security → Passwords**, you can import a Chrome, Edge, Opera, Firefox or Zen CSV.
UTF-8 and UTF-16 are detected automatically. For older files, select Windows-1251
or Windows-1252. Bun reports why rows were skipped. Imported logins stay local.
Delete the plaintext CSV after import.
See [profiles and privacy](#profiles-and-privacy) for details.

## Tabs and themes

<div align="center">
  <img src="docs/assets/themes.png" alt="Dark Matte and light Pastel new tabs with the tab bar across the top" width="100%">
</div>

In **Appearance**, put the tab bar at the top or choose a sidebar on the left
or right. When tabs no longer fit, scroll over them with the mouse wheel or
click the arrows at either end of the top bar. The current tab stays selected.
In **Widgets**, pin Shield to see how many requests it blocked.

<div align="center">
  <img src="docs/assets/personalize.png" alt="Appearance settings for color, finish and tab layout alongside the Shield widget settings" width="100%">
</div>

## Performance

<div align="center">
  <img src="docs/assets/bench/memory-ten-sites.svg" alt="Memory with ten sites after 1 and 4 minutes: Bun 1,377 and 522 MB, Chrome 1,441 and 1,432 MB, Firefox 2,261 and 2,195 MB, Zen 3,127 and 3,019 MB" width="100%">
</div>

Bun checks background tabs after two minutes of inactivity. It skips disposable
tabs, pages with detected edits or filled fields, and pages it cannot check.
For unsaved work in a custom editor, choose **Keep tab awake** from the tab
menu. Selecting an unloaded tab reloads the page.

| Windows 10, one laptop | Bun | Chrome | Firefox | Zen |
| --- | --- | --- | --- | --- |
| Memory with one tab | 162 MB | 154 MB | 513 MB | 599 MB |
| Memory with ten sites after 4 minutes | 522 MB | 1,432 MB | 2,195 MB | 3,019 MB |
| Speedometer 3.1 score | 15.6 | 15.1 | 11.5 | 11.6 |

See [benchmarks](docs/BENCHMARKS.md) for the method, startup times and limits.

## Get Bun

**[Bun 2.3.3](https://github.com/bun-browser/bun/releases/tag/v2.3.3)** ·
[Установка и обновление на русском](docs/INSTALL.ru.md)

### Windows

On Windows 10 or 11 x64, save [portable Bun](https://github.com/bun-browser/bun/releases/download/v2.3.3/Bun-2.3.3.exe)
in a writable folder and run it. The browser includes its own WebView2 engine.
The [per-user installer](https://github.com/bun-browser/bun/releases/download/v2.3.3/BunSetup-2.3.3.exe)
adds a Start menu entry and requires the [Microsoft Edge WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/).
Both downloads are listed in [SHA256SUMS](https://github.com/bun-browser/bun/releases/download/v2.3.3/SHA256SUMS).

### Linux

| Platform | Download and install |
| --- | --- |
| Debian 12 / compatible x64 desktops | Download the [Debian package](https://github.com/bun-browser/bun/releases/download/v2.3.3/bun_2.3.3_amd64.deb) and run `sudo apt install ./bun_2.3.3_amd64.deb` in the download folder. |
| RPM-based Linux x64 | Download the [RPM package](https://github.com/bun-browser/bun/releases/download/v2.3.3/bun-2.3.3-1.x86_64.rpm) and run `sudo dnf install ./bun-2.3.3-1.x86_64.rpm`. |
| Linux x64, per user | Download the [native installer](https://github.com/bun-browser/bun/releases/download/v2.3.3/BunSetup-2.3.3-linux-x86_64.run) or [AppImage](https://github.com/bun-browser/bun/releases/download/v2.3.3/Bun-2.3.3-x86_64.AppImage). |

All Linux packages use the **system WebKitGTK 4.1** runtime. See
[runtime packages](docs/DEVELOPMENT.md#prerequisites) before using the per-user
installer or AppImage. For an installation without root, run these commands
in the download folder:

```text
chmod +x BunSetup-2.3.3-linux-x86_64.run
./BunSetup-2.3.3-linux-x86_64.run
```

Open Bun from the applications menu. The installer writes to `~/.local/opt/bun`
and adds `~/.local/bin/bun-browser` if available. To run without installing,
make `Bun-2.3.3-x86_64.AppImage` executable and open it instead.

## Updates

Portable Bun for Windows checks GitHub Releases and the Bun website at startup.
When a newer version is ready, Bun saves windows and tabs in SQLite, replaces
the portable file and restarts. Save unfinished work on web pages.

Use **Settings → About → Check for updates** to check manually. The lightweight
Windows and per-user Linux packages in this release ask for confirmation.
Finish downloads and profile transfers before updating. For other Linux
installations, use the matching system package or AppImage.

## For developers

Bun uses **Rust** for the [browser controls](crates/browser/src/ui), tab
management, profiles, local service and [MCP server](docs/MCP.md). Dioxus Desktop
renders Rust components using HTML and CSS. Bun embeds JavaScript for page
operations and SQL for SQLite. The [build](docs/DEVELOPMENT.md#architecture)
requires no Svelte, TypeScript or Node.js.

Wry hosts WebView2 Fixed Version (Chromium) on Windows,
WebKitGTK on Linux and an experimental WKWebView adapter on macOS.
The published Windows and Linux builds include MCP. It stays off during
regular browsing.

## Build and run

Install stable Rust and the [native prerequisites](docs/DEVELOPMENT.md#prerequisites).
Run these commands from the workspace root:

```text
cargo bun -wMCP --target release --feature MCP-server
```

The equivalent Cargo command is `cargo build --locked --release -p bun-browser --features MCP-server`.
To omit MCP, use `cargo build --locked --release -p bun-browser`. There is no
frontend build step or hosted database. The Windows release build packages
the engine automatically. See [Windows packaging](docs/WINDOWS.ru.md).

| Action | Command after building |
| --- | --- |
| Open the regular profile | `target/release/bun-browser` |
| Open a page | `target/release/bun-browser -- https://example.org/` |
| Start a separate private process (requires Tor for browsing) | `target/release/bun-browser --ephemeral` |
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
- `Ctrl+D` bookmarks the current page. Open bookmarks with `Ctrl+B` and drag a
  tile to its new position, or focus it and press `Ctrl` + an arrow key. Bun
  saves the order in your profile. New bookmarks appear first.
- `Ctrl+H` opens history and `Ctrl+J` opens downloads. `Ctrl+F` opens find or
  selects the current query. With find open, use `F3` or `Shift+F3` to move
  between matches.
- Windows and Linux save the download response from the page, including files
  generated in a tab and responses to forms. Bun asks where to save by default.
  Windows supports pause, resume and cancel. Linux supports cancellation only
  for [downloads from pages](docs/DEVELOPMENT.md#downloads).
- `Ctrl+,` opens settings. Choose the search engine, language, accent, surface,
  top tabs or a left/right sidebar. Search across sections by setting, hint or
  keyword. Escape clears a search before closing the panel.
- Shield includes seven filter lists built into the browser. In **Privacy &
  Security**, you can add HTTPS lists. Refresh updates only the lists you
  added and enabled. `Ctrl+Shift+E` selects an element to hide.
  On Windows, Shield also blocks automatic pop-ups. If a site needs one,
  pause Shield for that site and try again.
  Pin Shield in **Widgets** to move the blocked request count from the menu
  to the tab bar or sidebar.
- **Help & Guide** opens a single page with links to all 15 topics, including
  keyboard shortcuts, backup options and known limitations.
- **Extensions** accepts Manifest V2/V3 packages containing content scripts
  or a toolbar popup. Read the [compatibility notes](docs/DEVELOPMENT.md#extensions)
  before installing.
- **Settings → About** shows the result of the [update check](#updates).

## Profiles and privacy

The portable Windows profile is `%APPDATA%\Bun\profiles\default`. On NTFS, Bun
keeps the installer's `%LOCALAPPDATA%` path linked to it when possible. Two
existing profiles stay separate. Linux and macOS use `Bun/profiles/default`
under the OS data directory.
Use **Settings → About → Open profile folder** to find it. Bun keeps settings,
windows, bookmarks, history, downloads and the local counter in `bun.sqlite3`.
The WebView manages its own website data. On first use, Bun can read
legacy JSON files in that directory. Back up the entire closed profile before
switching versions. Do not run two processes against the same profile.

**Privacy & Security → Keep on exit** controls browsing history, cookies,
bookmarks, saved passwords, open tabs and download history. All are kept by
default. The last window's normal shutdown clears unchecked categories from
the local profile. Clearing download history leaves the downloaded files in
place. Clearing cookies leaves other website storage intact. Logins on other
devices can return on the next manual sync.

The same selection applies immediately to new `.bun` exports and recovery
copies made before an import. Earlier archives are unchanged. Importing a
profile does not change your local deletion settings.

Restored tabs wait for selection before loading. **Settings → Transfer & Backup**
previews a `.bun` archive before changing the profile. Settings keys are
unencrypted and may include private URLs. Full snapshots require a password and
a persistent profile. They can include the library, cookies available through a
live WebView, `localStorage` from loaded origins and imported site data still
waiting to be restored. Finish downloads and save any work in open pages
before exporting or restoring a full snapshot. Both actions restart the desktop
browser and reopen the saved windows. Before restoring, Bun asks you to choose
a password for a recovery copy of your current data. Keep that password.
In an MCP session with a persistent profile, Bun performs both actions in
the running process to keep the connection open.
Disposable tabs and the password vault are excluded from both `.bun` formats.
The password manager cannot export passwords or create `.bunvault` archives.
It can still restore existing encrypted `.bunvault` recovery files. Logins
imported from CSV stay in the local profile and are never synced.
See [transfer limits](docs/DEVELOPMENT.md#profiles-and-transfer) before relying on a snapshot.

Bun has no analytics sender or required account. PhishTank updates run
daily. Password sync is off until configured and runs on request.
See the [privacy audit and setup guide (RU)](docs/PRIVACY.ru.md).
In ordinary profiles, secure DNS and Tor routing are opt-in and take
effect after restart. Tor mode can use a local SOCKS5 service or a
[Tor Expert Bundle you supply](docs/DEVELOPMENT.md#tor-routing). The OS,
WebView engine, visited sites and user extensions have their own
network behavior. See [security and network boundaries](SECURITY.md).

## Default browser

Place the executable at its permanent path first. `bun-browser --register`
registers HTTP and HTTPS handlers for the current user. `bun-browser --set-default`
also requests selection. This is available from **Settings → About → Default
browser**. Windows and macOS require confirmation in system settings. See
[OS-specific behavior](docs/DEVELOPMENT.md#default-browser-registration).

With Bun selected for HTTP and HTTPS, links from other apps open in a new
tab of the last active window for the default profile. A closed browser
restores its session and opens the link. Private and MCP sessions stay separate.

On Windows and Linux, right-click a page or a link to open it in a new window.
**Add page to favorites** saves the current page in Bookmarks. Right-click
selected text to copy it, or use Cut, Copy and Paste in editable fields and
the address bar.

## Support Bun

You can donate using the addresses below, the [website](https://bun-browser.bun-browser.workers.dev/#support)
or the heart button in Bun. Each QR code contains just the address.
Select the network in your wallet before sending.

### USDT · BNB Smart Chain (BEP-20)

**Send USDT only via BNB Smart Chain (BEP-20).** The Ethereum address below is for ETH.

<img src="assets/support/usdt-bep20-qr.png" width="164" alt="USDT address on BNB Smart Chain (BEP-20)">

```text
0x14a7f48dbc93322d9CcB93B7d79d7Be079a3D2f5
```

<details>
<summary>Bitcoin (BTC)</summary>

<img src="assets/support/bitcoin-qr.png" width="164" alt="Bitcoin address QR code">

```text
bc1qa3m59rqdjmp9h9tqs0x9xvllm496qlmmkdqf6q
```

</details>

<details>
<summary>Ethereum (ETH)</summary>

<img src="assets/support/ethereum-qr.png" width="164" alt="Ethereum address QR code">

```text
0x1c3845135961be92b7586c32751B729B5d558fa3
```

</details>

[Development](docs/DEVELOPMENT.md) · [Benchmarks](docs/BENCHMARKS.md) · [Release build](docs/RELEASING.md) ·
[Third-party notices](LICENSES.txt) · [Report a security issue](SECURITY.md)
