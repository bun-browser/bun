<div align="center">
  <img src="https://raw.githubusercontent.com/bun-browser/bun/main/docs/assets/social-card.png" alt="Bun — a quiet browser" width="720">
  <h2>Bun {{VERSION}} — a quiet browser</h2>
  <p><b>Less noise. More web.</b><br>
  Ads and trackers blocked from the first page, private DNS by default and Tor one switch away —<br>
  with no account, no cloud and no telemetry.</p>
</div>

<p align="center">
  <a href="https://github.com/bun-browser/bun/releases/download/v{{VERSION}}/BunSetup-{{VERSION}}.exe"><img src="https://raw.githubusercontent.com/bun-browser/bun/main/docs/assets/btn-windows.svg" alt="Download for Windows" height="56"></a>
  &nbsp;&nbsp;
  <a href="https://github.com/bun-browser/bun#linux"><img src="https://raw.githubusercontent.com/bun-browser/bun/main/docs/assets/btn-linux.svg" alt="Install on Linux" height="56"></a>
</p>

## Install on Linux

```bash
curl -fsSL https://raw.githubusercontent.com/bun-browser/bun/main/install.sh | bash
```

Prefer a system package? Append `-s -- --system` for `.deb` (apt) or `.rpm` (dnf / zypper / yum). AppImage: `-s -- --appimage`.

## What's inside

- **Shield built in** — ads, trackers and annoyances are blocked out of the box; add your own rules or pick elements to hide.
- **Private by default** — third-party cookies blocked, tracking opt-out signals sent, WebRTC leaks closed, and camera, microphone, location and notifications denied by default.
- **Secure DNS (DoH)** — encrypted DNS via Quad9 by default, with Cloudflare, Google or a custom provider.
- **Tor mode** — one switch routes everything through Tor, with a kill switch and no silent fallback.
- **A browser that feels calm** — top tabs or a sidebar, four finishes (Matte, Glass, Pastel, Ribbed), soft accents and 30 languages.
- **No account. No cloud. No telemetry.** Move settings, bookmarks, tabs and site data between computers with an encrypted snapshot.
- **Updates itself** — **Settings → About → Updates** installs new versions in place.

<p align="center">
  <img src="https://raw.githubusercontent.com/bun-browser/bun/main/docs/assets/shots/privacy-tor-rounded.png" alt="Bun — Privacy & Security settings with Tor mode" width="720">
</p>

**Windows:** download `BunSetup-{{VERSION}}.exe` above and run it — per-user install, no admin rights, Start menu shortcut included.

**Linux:** run the one-liner above (no root), or pick a `.deb`, `.rpm`, `.AppImage` or `.run` package below.

<p align="center"><sub>Questions, ideas or bugs? Open an issue — and thank you for trying Bun. 🐰</sub></p>
