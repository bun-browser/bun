<div align="center">
  <img src="docs/assets/banner.png" alt="Bun — a quiet browser" width="100%">
</div>

<p align="center">
  <img src="docs/assets/badge-windows.svg" alt="Windows 10 / 11" height="28">
  &nbsp;
  <img src="docs/assets/badge-linux.svg" alt="Linux x64" height="28">
  &nbsp;
  <img src="docs/assets/badge-languages.svg" alt="30 languages" height="28">
  &nbsp;
  <img src="docs/assets/badge-license.svg" alt="Open source" height="28">
</p>

<h2 align="center">A calm place to browse.</h2>

<p align="center">
  A fast, private browser that blocks ads and trackers, encrypts your DNS,<br>
  and puts Tor one switch away. No account. No cloud. No telemetry.
</p>

<p align="center">
  <a href="https://github.com/bun-browser/bun/releases/latest"><img src="docs/assets/btn-windows.svg" alt="Download for Windows" height="60"></a>
  &nbsp;&nbsp;
  <a href="#linux"><img src="docs/assets/btn-linux.svg" alt="Install on Linux" height="60"></a>
</p>

<p align="center">
  <sub><b>Windows 10/11</b> · no admin rights &nbsp;•&nbsp; <b>Linux x64</b> · one command, no root &nbsp;•&nbsp; <b>Free &amp; open source</b></sub>
</p>

<p align="center">
  <a href="https://bun-browser.bun-browser.workers.dev/"><b>Website</b></a>
  &nbsp;·&nbsp;
  <a href="https://github.com/bun-browser/bun/releases/latest"><b>Download</b></a>
  &nbsp;·&nbsp;
  <a href="https://github.com/bun-browser/bun/releases"><b>Release Notes</b></a>
  &nbsp;·&nbsp;
  <a href="https://github.com/bun-browser/bun/issues"><b>Issues</b></a>
  &nbsp;·&nbsp;
  <a href="SECURITY.md"><b>Security</b></a>
</p>

<div align="center">
  <img src="docs/assets/hero.png" alt="Bun browser — new tab with a glass sidebar" width="100%">
</div>

## Why Bun

<table>
<tr>
<td width="33%" align="center" valign="top">
  <img src="docs/assets/icons/shield.svg" width="48" alt=""><br>
  <b>Shield built in</b><br><br>
  <sub>Ads and trackers blocked from the first page, plus an element picker.</sub>
</td>
<td width="33%" align="center" valign="top">
  <img src="docs/assets/icons/tor.svg" width="48" alt=""><br>
  <b>Tor when you need it</b><br><br>
  <sub>One switch routes everything through Tor. Kill switch included.</sub>
</td>
<td width="33%" align="center" valign="top">
  <img src="docs/assets/icons/cloud-off.svg" width="48" alt=""><br>
  <b>No account. No cloud.</b><br><br>
  <sub>Your data stays yours — move it with an encrypted snapshot.</sub>
</td>
</tr>
<tr>
<td width="33%" align="center" valign="top">
  <img src="docs/assets/icons/palette.svg" width="48" alt=""><br>
  <b>Yours to shape</b><br><br>
  <sub>Matte, Glass, Pastel or Ribbed, with any accent. Top tabs or a sidebar.</sub>
</td>
<td width="33%" align="center" valign="top">
  <img src="docs/assets/icons/bolt.svg" width="48" alt=""><br>
  <b>Quietly fast</b><br><br>
  <sub>Only the active tab loads at startup; background tabs go to sleep.</sub>
</td>
<td width="33%" align="center" valign="top">
  <img src="docs/assets/icons/globe.svg" width="48" alt=""><br>
  <b>Speaks your language</b><br><br>
  <sub>30 languages, including right-to-left layouts.</sub>
</td>
</tr>
</table>

## Private by default.

<div align="center">
  <img src="docs/assets/privacy.png" alt="Bun Privacy & Security settings with Shield, DNS-over-HTTPS and Tor mode" width="100%">
</div>

- **Shield** — six filter lists, custom rules and an element picker. Pause it per site or everywhere.
- **Less to leak** — third-party cookies blocked, DNT/GPC sent, WebRTC leaks closed, permissions denied.
- **Encrypted DNS** — DNS-over-HTTPS via Quad9, Cloudflare, Google or custom.
- **Tor mode** — one switch routes everything through Tor, no fallback. `--ephemeral` leaves nothing on disk.
- **No telemetry** — no accounts, no cloud sync, no crash reports.

## Quiet, by design.

<div align="center">
  <img src="docs/assets/themes.png" alt="Bun new tab in Matte dark and Pastel light themes" width="100%">
</div>

- **Layouts** — top tabs or a sidebar on either side, plus split view.
- **Looks** — Matte, Glass, Pastel and Ribbed finishes with any accent color.
- **Tabs** — sleeping tabs, session restore, bookmarks, history, downloads, find bar and extensions.

<div align="center">
  <img src="docs/assets/personalize.png" alt="Bun Appearance and Widgets settings" width="100%">
</div>

## Get Bun

### Windows

<a href="https://github.com/bun-browser/bun/releases/latest"><img src="docs/assets/btn-windows.svg" alt="Download for Windows" height="56"></a>

Download the latest `BunSetup-<version>.exe` from [Releases](https://github.com/bun-browser/bun/releases/latest). Per-user install, no admin rights. Updates itself.

### Linux

```bash
curl -fsSL https://raw.githubusercontent.com/bun-browser/bun/main/install.sh | bash
```

No root. Installs to `~/.local/opt/bun` and adds Bun to your app menu. Add `--system` for `.deb`/`.rpm`, `--appimage`, `--version`, `--dir`, or `--uninstall [--purge]`.

X11 / XWayland, x86_64. Every download is verified with SHA-256.

## Developers

Open source under **MIT OR Apache-2.0**. Licenses: [`LICENSES.txt`](LICENSES.txt) and in-app **Settings → About**.

[Development notes](docs/DEVELOPMENT.md) · [Release engineering](docs/RELEASING.md)

<p align="center">
  <sub>Made with care · <b>a quiet browser</b> · 🐰</sub>
</p>
