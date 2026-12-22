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
  <a href="https://github.com/bun-browser/bun/releases/download/v2.0.2/BunSetup-2.0.2.exe"><img src="docs/assets/btn-windows.svg" alt="Download Bun 2.0.2 for Windows x64" height="60"></a>
  &nbsp;&nbsp;
  <a href="#linux"><img src="docs/assets/btn-linux.svg" alt="Install Bun on Linux x64" height="60"></a>
</p>

<p align="center">
  <a href="#get-bun"><b>All downloads</b></a> ·
  <a href="#updating-from-bun-10"><b>Update from 1.0</b></a> ·
  <a href="docs/INSTALL.ru.md"><b>Установка на русском</b></a> ·
  <a href="https://github.com/bun-browser/bun/releases/tag/v2.0.2">Release notes</a> ·
  <a href="#support-bun">Support Bun</a>
</p>

<div align="center">
  <img src="docs/assets/hero.png" alt="Bun 1.0 new tab with the Glass sidebar on the left" width="100%">
  <br>
  <sub>These screenshots show Bun 1.0. Some controls and defaults have changed in 2.0.</sub>
</div>

## Why Bun

<table>
<tr>
<td width="33%" align="center" valign="top">
  <img src="docs/assets/icons/shield.svg" width="48" alt=""><br>
  <b>Built-in Shield</b><br><br>
  <sub>Block ads and trackers with six filter lists or pick individual elements to hide.</sub>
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
  <img src="docs/assets/privacy.png" alt="Bun 1.0 Privacy and Security settings with Secure DNS and Tor controls" width="100%">
</div>

In Bun 2.0, Secure DNS and Tor are off by default for new profiles. Choose
either option in **Settings → Privacy & Security** and restart Bun to apply it.
See [profiles and privacy](#profiles-and-privacy) for details.

## Tabs and themes

<div align="center">
  <img src="docs/assets/themes.png" alt="Bun 1.0: dark Matte and light Pastel new tabs with the tab bar across the top" width="100%">
</div>

In **Appearance**, put the tab bar at the top or choose a sidebar on the left
or right. In **Widgets**, pin Shield to see how many requests it blocked.

<div align="center">
  <img src="docs/assets/personalize.png" alt="Bun 1.0: appearance settings for color, finish and tab layout alongside the Shield widget settings" width="100%">
</div>

## Get Bun

**[Bun 2.0.2](https://github.com/bun-browser/bun/releases/tag/v2.0.2)** ·
[Установка и обновление на русском](docs/INSTALL.ru.md)

These are unsigned builds. Check the [SHA-256 sums](https://github.com/bun-browser/bun/releases/download/v2.0.2/SHA256SUMS)
before launching. See [platform coverage](docs/DEVELOPMENT.md#platforms).

### Windows

<a href="https://github.com/bun-browser/bun/releases/download/v2.0.2/BunSetup-2.0.2.exe"><img src="docs/assets/btn-windows.svg" alt="Download Bun 2.0.2 for Windows x64" height="56"></a>

On Windows 10 or 11 x64, run [BunSetup-2.0.2.exe](https://github.com/bun-browser/bun/releases/download/v2.0.2/BunSetup-2.0.2.exe). The installer works without
administrator rights. Bun requires the [Microsoft Edge WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/).

### Linux

| Platform | Download and install |
| --- | --- |
| Debian 12 / compatible x64 desktops | Download the [Debian package](https://github.com/bun-browser/bun/releases/download/v2.0.2/bun_2.0.2_amd64.deb) and run `sudo apt install ./bun_2.0.2_amd64.deb` in the download folder. |
| RPM-based Linux x64 | Download the [RPM package](https://github.com/bun-browser/bun/releases/download/v2.0.2/bun-2.0.2-1.x86_64.rpm) and run `sudo dnf install ./bun-2.0.2-1.x86_64.rpm`. |
| Linux x64, per user | Download the [native installer](https://github.com/bun-browser/bun/releases/download/v2.0.2/BunSetup-2.0.2-linux-x86_64.run) or [AppImage](https://github.com/bun-browser/bun/releases/download/v2.0.2/Bun-2.0.2-x86_64.AppImage). |

All Linux packages use the **system WebKitGTK 4.1** runtime. See
[runtime packages](docs/DEVELOPMENT.md#prerequisites) before using the per-user
installer or AppImage. For an installation without root, run these commands
in the download folder:

```text
chmod +x BunSetup-2.0.2-linux-x86_64.run
./BunSetup-2.0.2-linux-x86_64.run
```

Open Bun from the applications menu. The installer writes to `~/.local/opt/bun`
and adds `~/.local/bin/bun-browser` if available. To run without installing,
make `Bun-2.0.2-x86_64.AppImage` executable and open it instead.

## Updating from Bun 2

Finish downloads and save your work. In 2.0.0 and 2.0.1 on Windows, keep
the current installation directory. Setup can close a single Bun window.
For multiple windows or profiles, choose **Menu → Exit** in each instance
before installing. On Linux, exit Bun and use the same package format.
If you normally specify `--profile-dir`, start the updated browser with that
same argument for this upgrade.

Starting with 2.0.2, a confirmed in-app update on Windows or a per-user Linux
`.run` installation saves all windows, exits Bun and starts the new version
with the same profile. Cancelling or failing to start setup leaves Bun open.

## Updating from Bun 1.0

**Linux: `libcef.so` missing at startup?** All four Linux packages published
for 1.0.0 lack this library. If Bun cannot start, its updater cannot run.
Back up your profile and [install the matching 2.0.2 package](#linux)
directly. Bun 2 uses system WebKitGTK 4.1 and does not require CEF.

1. Save your work, finish downloads and **back up the profile with Bun closed**.
   The usual path is `%LOCALAPPDATA%\Bun\profiles\default` on Windows or
   `~/.local/share/Bun/profiles/default` on Linux.
2. Check that [WebView2 on Windows](https://developer.microsoft.com/microsoft-edge/webview2/)
   or the [Linux runtime libraries](docs/DEVELOPMENT.md#prerequisites) are installed.
   On Windows or a working per-user Linux installation, choose
   **Settings → About → Check for updates → Download and install**.
   To update a `.run` installation manually, run the new installer as the
   same user. If you chose a custom install directory, pass `--dir` with its
   absolute path. For a system package, install the new `.deb` or `.rpm` of
   the same type. For AppImage, close Bun and replace the old file.
3. Check your bookmarks, settings, history and tabs. On first run Bun 2 imports
   the old files into SQLite and keeps the originals. Sign in to sites again and
   reinstall compatible extensions. Site sessions and extension installations
   from the previous engine do not migrate automatically. If you used Tor,
   [configure a local Tor service or bundle](docs/DEVELOPMENT.md#tor-routing).

Keep the backup until you have checked the new profile. Changes made in Bun 2
are not synchronized back to Bun 1. [Migration and recovery](docs/DEVELOPMENT.md#moving-from-the-cef-version).

## For developers

Bun 2 uses **Rust** for the [browser controls](crates/browser/src/ui), tab
management, profiles, local service and [MCP server](docs/MCP.md). Dioxus Desktop
renders Rust components using HTML and CSS. Bun embeds JavaScript for page
operations and SQL for SQLite. The [build](docs/DEVELOPMENT.md#architecture)
requires no Svelte, TypeScript or Node.js.

Wry hosts the system WebView: WebView2 (Edge/Chromium) on Windows,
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
  Windows supports pause, resume and cancel. Linux supports cancellation only
  for [downloads from pages](docs/DEVELOPMENT.md#downloads).
- `Ctrl+,` opens settings. Choose the search engine, language, accent, surface,
  top tabs or a left/right sidebar. Search across sections by setting, hint or
  keyword. Escape clears a search before closing the panel.
- Shield includes six filter lists built into the browser. In **Privacy &
  Security**, you can add HTTPS lists. Refresh updates only the lists you
  added and enabled. `Ctrl+Shift+E` selects an element to hide.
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

## Support Bun

You can donate using the addresses below, the [website](https://bun-browser.bun-browser.workers.dev/#support)
or the heart button in Bun 2.0.1 or later. Each QR code contains just the address.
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

[Development](docs/DEVELOPMENT.md) · [Release build](docs/RELEASING.md) ·
[Third-party notices](LICENSES.txt) · [Report a security issue](SECURITY.md)
