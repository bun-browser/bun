<div align="center">
  <img src="docs/assets/banner.png" alt="Bam — a quiet browser" width="100%">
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
  <b>Bam</b> is a fast, private browser that gets out of your way.<br>
  Ads and trackers are blocked from the very first page, your DNS stays private,<br>
  and Tor is one switch away. No account. No cloud. No telemetry.
</p>

<p align="center">
  <a href="https://github.com/bam-browser/bam/releases/latest"><img src="docs/assets/btn-windows.svg" alt="Download for Windows" height="60"></a>
  &nbsp;&nbsp;
  <a href="#linux"><img src="docs/assets/btn-linux.svg" alt="Install on Linux" height="60"></a>
</p>

<p align="center">
  <sub><b>Windows 10/11</b> — per-user install, no admin rights &nbsp;·&nbsp; <b>Linux x64</b> — one command, no root &nbsp;·&nbsp; <b>Free &amp; open source</b></sub>
</p>

<div align="center">
  <img src="docs/assets/hero.png" alt="Bam browser — new tab with a glass sidebar" width="100%">
</div>

## Why Bam

<p align="center"><sub>Everything you need for a calmer web. Nothing you don't.</sub></p>

<table>
<tr>
<td width="33%" align="center" valign="top">
  <img src="docs/assets/icons/shield.svg" width="48" alt=""><br>
  <b>Shield built in</b><br><br>
  <sub>Ads, trackers and annoyances are blocked out of the box with EasyList, EasyPrivacy and uBlock-style filters — plus an element picker for anything left over.</sub>
</td>
<td width="33%" align="center" valign="top">
  <img src="docs/assets/icons/tor.svg" width="48" alt=""><br>
  <b>Tor when you need it</b><br><br>
  <sub>Flip one switch to route everything through the Tor network. A built-in kill switch means no leaks and no silent fallback.</sub>
</td>
<td width="33%" align="center" valign="top">
  <img src="docs/assets/icons/cloud-off.svg" width="48" alt=""><br>
  <b>No account. No cloud.</b><br><br>
  <sub>Your settings, bookmarks, tabs and history are yours alone. Move them between computers with an encrypted snapshot — no sign-in required.</sub>
</td>
</tr>
<tr>
<td width="33%" align="center" valign="top">
  <img src="docs/assets/icons/palette.svg" width="48" alt=""><br>
  <b>Yours to shape</b><br><br>
  <sub>Matte, Glass, Pastel or Ribbed surfaces, soft accent colors, top tabs or a sidebar on either side — make Bam feel like home.</sub>
</td>
<td width="33%" align="center" valign="top">
  <img src="docs/assets/icons/bolt.svg" width="48" alt=""><br>
  <b>Quietly fast</b><br><br>
  <sub>Only the tab you are looking at loads on startup, background tabs go to sleep, and sites share processes so Bam stays light on memory.</sub>
</td>
<td width="33%" align="center" valign="top">
  <img src="docs/assets/icons/globe.svg" width="48" alt=""><br>
  <b>Speaks your language</b><br><br>
  <sub>Available in 30 languages, including right-to-left layouts for Arabic, Persian and Urdu. Help &amp; Guide is built right into the browser.</sub>
</td>
</tr>
</table>

## Private by default.

<p align="center"><sub>No detective work required — Bam ships locked down.</sub></p>

<div align="center">
  <img src="docs/assets/privacy.png" alt="Bam Privacy & Security settings with Shield, DNS-over-HTTPS and Tor mode" width="100%">
</div>

- **Ad & tracker shield** — six bundled filter lists plus uBlock-compatible custom rules, custom filter lists and a Block element picker. Pause it for a single site or everywhere.
- **Less to leak** — third-party cookies blocked, `DNT: 1` and `Sec-GPC: 1` sent with requests, WebRTC IP leaks closed, and camera, microphone, location and notifications denied by default.
- **Encrypted DNS** — DNS-over-HTTPS through Quad9 by default (Cloudflare, Google or a custom provider optional), with a strict mode that never falls back to system DNS.
- **Tor mode** — optionally routes all browser traffic, including internal requests, through the bundled Tor runtime. Turning it off closes existing tunnels.
- **Ephemeral profile** — start with `--ephemeral` and nothing is left behind: no history, no cookies, no files on disk after you exit.
- **No telemetry** — no account, no cloud sync, no crash reports. Nothing is uploaded behind your back.

## Quiet, by design.

<p align="center"><sub>The interface fades into the background so the web can take center stage.</sub></p>

<div align="center">
  <img src="docs/assets/themes.png" alt="Bam new tab in Matte dark and Pastel light themes" width="100%">
</div>

- **A new tab you'll actually like** — one soft glow around the bunny, a calm wordmark, and nothing begging for attention.
- **Layouts that fit the way you browse** — classic top tabs, or a sidebar on the left or right with a responsive drag handle. Split view is there when you need two pages side by side.
- **Four finishes, any accent** — Matte, Glass, Pastel (light and dark) and Ribbed, with eight pastel swatches or any custom color you pick. Rubik typeset, local and crisp.
- **Tabs that behave** — background tabs go to sleep (unless audio is playing), sessions restore where you left off, and bookmarks, history, downloads, a find bar and a lightweight extensions engine are all built in.

<div align="center">
  <img src="docs/assets/personalize.png" alt="Bam Appearance and Widgets settings" width="100%">
</div>

## Get Bam

### Windows

<a href="https://github.com/bam-browser/bam/releases/latest"><img src="docs/assets/btn-windows.svg" alt="Download for Windows" height="56"></a>

Download the latest `BamSetup-<version>.exe` from [Releases](https://github.com/bam-browser/bam/releases/latest) and run it. Bam installs for your user only — no administrator rights, no toolbars, no bundled extras. Shortcuts are added to the Start menu and, optionally, the desktop.

Works on Windows 10 and Windows 11 (x64). Future updates install themselves from **Settings → About → Updates**.

### Linux

One line. No root. Installs to `~/.local/opt/bam`, adds a **Bam** entry to your application menu and puts `bam` in `~/.local/bin`.

```bash
curl -fsSL https://raw.githubusercontent.com/bam-browser/bam/main/install.sh | bash
```

Prefer a package manager, or want to pick a version or folder?

```bash
# .deb via apt or .rpm via dnf / zypper / yum (uses sudo)
curl -fsSL https://raw.githubusercontent.com/bam-browser/bam/main/install.sh | bash -s -- --system

# AppImage into ~/.local/bin/Bam.AppImage
curl -fsSL https://raw.githubusercontent.com/bam-browser/bam/main/install.sh | bash -s -- --appimage

# A specific release or install folder
curl -fsSL https://raw.githubusercontent.com/bam-browser/bam/main/install.sh | bash -s -- --version 0.1.0 --dir ~/Apps/bam

# Uninstall (add --purge to remove your profile as well)
curl -fsSL https://raw.githubusercontent.com/bam-browser/bam/main/install.sh | bash -s -- --uninstall
```

The installer verifies every download with SHA-256 before anything is installed. You can also grab the `.deb`, `.rpm`, `.AppImage` or `.run` package directly from [Releases](https://github.com/bam-browser/bam/releases/latest).

Works on x86_64 desktops running X11 or XWayland (GNOME, KDE Plasma, XFCE, Cinnamon and friends).

> **Windows or Linux?** Both builds share the same calm interface, built-in Shield, private DNS, Tor mode and self-updater. macOS is not available yet.

## Developers

Bam is free and open source, dual-licensed under **MIT OR Apache-2.0**. Third-party component licenses are listed in [`LICENSES.txt`](LICENSES.txt) and in the in-app **Settings → About** credits.

- [Development notes and architecture](docs/DEVELOPMENT.md) — build from source, tests, full feature log and known limitations.
- [Release engineering](docs/RELEASING.md) — how releases, the update feed and installers are produced.

<p align="center">
  <sub>Made with care · <b>a quiet browser</b> · 🐰</sub>
</p>
