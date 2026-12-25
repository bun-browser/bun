# Security Policy

## Reporting a vulnerability

Please report security issues **privately** through GitHub Security Advisories:

https://github.com/bun-browser/bun/security/advisories/new

Do not open a public issue for a security problem. Include:

- affected version, platform and WebView version;
- steps to reproduce, a proof of concept if possible;
- what an attacker could achieve and who is affected.

We will acknowledge the report as soon as possible and aim to ship a fix within 30 days
before any public disclosure. Please test only on your own installations and do not run
denial-of-service or volumetric attacks against the website or its infrastructure.

## Browser trust boundaries

Bun has no analytics sender or remote counter. The phishing database uses
a daily PhishTank download. An explicit Safe Browsing lookup, when configured,
sends a four-byte domain hash prefix. In ordinary mode the desktop process
starts a local service on an ephemeral
IPv4 loopback port. It serves a local count, two image assets and security.txt.
The counter is independent of browsing history. Requests are checked against
the bound host and same-origin rules. There is no arbitrary URL fetch API.
Native HTTP requests include startup and on-demand update checks, downloads,
list imports and extension installation. Web pages remain subject to
the WebView's origin and CORS checks.

**Settings → About → Copy diagnostics** puts a report on the system clipboard.
It includes browser and engine versions, language, temporary profile status,
Shield counts, installed extension names, the OS, CPU architecture and the
shell's user agent. Bun omits the profile directory and browsing history.
Review the report before sharing it, particularly the extension names.

**MCP grants browser control.** The server must be compiled in and explicitly
started. Prefer stdio. The optional HTTP listener binds only to `127.0.0.1`
and rejects foreign hosts, `Origin` and `Sec-Fetch-Site` headers. These checks
reduce browser-originated access; they do not authenticate local clients.
Other processes and users on the same host may be able to use that port.
Never forward it. All sessions on one listener control the same first window.
An agent can read pages, execute JavaScript, take screenshots and interact
with signed-in sites or local HTTP services. Treat page content as untrusted
input, and use a dedicated profile. See [MCP](docs/MCP.md).

Pages run in separate WebViews from the trusted Dioxus controls. HTTP(S) page
URLs cannot contain embedded credentials. Site permission requests are denied
in the Windows and Linux adapters. Install only trusted extensions: content
scripts share the page's JavaScript world, can read page data and can make
network requests. The page can observe, change or forge content-script messages.
Never use a reply from a content script as authorization for a privileged action.
Popup pages run in a separate temporary WebView with a fresh origin, a local
resource allowlist and a restrictive Content Security Policy. Only popup hosts
have the limited browser API described under [Extensions](docs/DEVELOPMENT.md#extensions).
The `tabs` permission exposes URLs and titles in the current window. A valid
CRX signature binds the package contents to the publisher's key. It does
not establish that an extension is safe. Only local files may use the
legacy CRX2 format, with RSA/SHA-256 verification. Store packages require
CRX3 and a matching extension ID. Similarly, inspect the source of
imported profiles and filter lists.
Profiles and settings keys are not encrypted by Bun. Snapshots and the
automatic recovery copies created before restore can contain login cookies.
Use strong passwords, store them separately from the files and import only
trusted archives. The outer manifest is readable before unlocking. Treat its
date, version and counts as hints. Review the contents after unlocking.
Restoring website data can change your signed-in identity. Existing unrelated
cookies and site storage remain in the profile.
On a desktop snapshot export or restore, the next instance receives website
data via an anonymous pipe. The transfer transaction stores a one-time SHA-256 digest
of the message, which includes a fresh random nonce. The new instance must
match and consume this entry before it can apply the pending data. Bun does
not put these cookie or storage values in its SQLite database, command line
or environment. The WebView controls its own persistent storage.
The last successful transfer's result and any export or backup path appear
in the profile database until dismissed or replaced. Passwords are excluded.
Exports use a newly created temporary file beside the destination. A change
to the stored profile during export prevents replacement of the previous file.

On Unix, Bun creates new profile directories with mode `0700` and exports
archives with owner-only permissions. If you supply
an existing directory, Bun respects its permissions. Choose a directory
accessible only to your account.

`--ephemeral` starts a separate process, uses SQLite in memory and keeps
runtime data in a new temporary directory. It requires a Tor SOCKS route,
rejects MCP, disables extensions, profile transfer and the password vault.
Bun tries to remove these files on shutdown and retries abandoned, leased
directories on the next launch. Crashes, locked
files, filesystem snapshots and OS caches can leave traces. Files deliberately
saved elsewhere remain. This is not a secure erase mechanism.

The password manager uses a dedicated `vault.sqlite3` outside `.bun`
transfers. The system-backed mode depends on DPAPI or Secret Service;
processes running as the same user may also access these facilities.
Enhanced mode additionally needs the master password. Browser pages,
extensions and MCP have no vault commands. Explicit Chrome/Firefox CSV
imports remain local and are excluded from encrypted exports and sync.
The source CSV is plaintext: protect it and remove it after import.
Sync servers can observe IPs, object IDs, timing and sizes, deny service or
replay older ciphertext. Keep the device pairing code secret. See the
[audit, limitations and server setup](docs/PRIVACY.ru.md).

The Windows portable build checks for updates at startup in ordinary sessions.
The manual update check is also available on Windows and Linux. Checks use
GitHub's latest release API and the Bun website over HTTPS. A valid site
manifest has priority. The GitHub
`updates` branch provides a fallback when both fail. The checker accepts
stable releases from `bun-browser/bun` only. The Windows portable updater
checks the installer entry in `SHA256SUMS` against the selected manifest,
then verifies the portable download's length and SHA-256. It launches the
verified portable file to replace the current copy and restart automatically.
The lightweight Windows installer and Linux packages originally published
for this release retain their manual update controls.
These checks detect corruption. The manifests and executables are unsigned;
a compromised publishing account could distribute executable code. See
[release precautions](docs/WINDOWS.ru.md).

## Networking

- Interactive sessions download the PhishTank list in the background and
  refresh it daily. The check runs locally. Each maximum privacy process
  requests its own copy over SOCKS and keeps it in memory. An optional manual
  Google Safe Browsing lookup in an ordinary tab sends a four-byte hash prefix
  for the host, plus the application key. A prefix can narrow down the site.
- No tab is visited merely to restore it or obtain a bookmark icon. A URL
  supplied at launch, selecting a suspended tab, site content, an extension or
  a manual action can trigger requests. The installed OS and WebView may run
  their own services or updates. Bun passes flags to reduce WebView2 background
  networking, including disabling online reputation checks. Do not assume
  SmartScreen or another online phishing check will protect downloaded files.
  The Dioxus shell and local extension popups use separate WebView2 environments
  with proxy use and DNS prefetch disabled. Their WebView2 host resolution rules
  exempt `127.0.0.1` for the local event socket. These flags do not change the
  system proxy or the routing policy for web pages. Bun cannot guarantee
  system-wide network silence.
- In ordinary profiles DoH and Tor routing are off by default. Restart after changing routes. DoH
  runs a process-local SOCKS5 listener on a random loopback port. In strict
  mode it rejects a target hostname if there are no usable HTTPS DNS answers.
  With strict mode off it can fall back to system DNS. A named DoH endpoint
  itself needs a bootstrap lookup. Literal IPs need no DNS lookup. DoH does
  not hide the source IP.
- Tor mode uses a trusted SOCKS5 service on `127.0.0.1:9050` by default.
  Bun cannot verify the identity of this service. With `BUN_TOR_DIR` set,
  enabling Tor authorizes execution of the Tor program in that directory.
  Choose a trusted installation that other users cannot modify. The path is
  never taken from an imported profile. Tor can contact its network when a
  Tor-enabled profile starts. A SOCKS routing test does not establish anonymity.
  Bun lacks Tor Browser's circuit, isolation and fingerprinting defenses.
- DNT and GPC are requests to a site. Enforcement is up to the site. Cookie
  policies depend on the runtime. WebView2 uses a third-party cookie phaseout
  switch at launch, so changes require a restart. WebKitGTK enables Intelligent
  Tracking Prevention alongside the cookie manager restriction. ITP governs
  access to existing cookies as well as acceptance of new ones. The precise
  policy can change with WebView updates. WebRTC non-proxied UDP is restricted
  on Windows; WebRTC is disabled for Linux content views.
  The [macOS adapter](docs/DEVELOPMENT.md#feature-boundaries)
  has fewer controls.

## Scope

In scope:

- the Bun browser, including its WebView integration, MCP transports, local
  service, Shield, extensions, network routes, profiles, downloads and transfers;
- the official website and its first-party visit counter:
  https://bun-browser.bun-browser.workers.dev

Out of scope:

- vulnerabilities in third-party websites you visit with Bun;
- issues that require an already compromised device or a malicious local administrator;
- missing hardening that has no demonstrable security impact.

## Supported versions

Only the [latest released version of Bun](https://github.com/bun-browser/bun/releases/latest)
receives security fixes. Windows engine fixes ship with Bun. Keep WebKitGTK
updated through the system package manager.

## Safe harbour

Good-faith research on your own copy of Bun and on the official website is welcome. We will
not pursue action for accidental impact caused while following this policy, provided you
stop and report as soon as you identify a problem.
