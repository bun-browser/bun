# Building and developing Bun

## Prerequisites

Use the stable Rust toolchain with Cargo, rustfmt and Clippy. The development
machines used Rust 1.100.1. Run commands from the workspace root. Cargo fetches
dependencies on the initial build. The browser does not need a Rust toolchain
at runtime.

**Windows:** install Visual Studio Build Tools with Desktop development with
C++, the x64 MSVC tools, Windows SDK and 7-Zip. Release builds embed
WebView2 Fixed Version. The first build fetches the pinned Microsoft CAB;
the first launch extracts it locally. See [packaging and VM checks](WINDOWS.ru.md).
Debug binaries and the desktop test harness can use a developer-provided
`WEBVIEW2_BROWSER_EXECUTABLE_FOLDER` or an existing development runtime.

**Linux:** use a graphical session with GTK 3 and WebKitGTK **4.1** API
(WebKit 2.40 or newer, libsoup 3, not WebKitGTK 6.0). Example for Debian 12:

```text
sudo apt install build-essential pkg-config libgtk-3-dev libwebkit2gtk-4.1-dev libsoup-3.0-dev libcairo2-dev libssl-dev libxdo-dev libx11-dev libxkbcommon-dev libdbus-1-dev libayatana-appindicator3-dev xdg-utils xdg-desktop-portal xdg-desktop-portal-gtk
```

For the **prebuilt x86_64 executable** on a Debian 12 desktop, the runtime
packages suffice. Use the portal backend for your desktop environment, for
example GTK:

```text
sudo apt install libwebkit2gtk-4.1-0 libgtk-3-0 libsoup-3.0-0 libssl3 libxdo3 ca-certificates xdg-utils xdg-desktop-portal xdg-desktop-portal-gtk
```

For unattended tests also install `xvfb`, `xauth` and `dbus-daemon`. Wry uses
GTK/X11 here; on Wayland enable XWayland. Native file dialogs use the desktop
portal. Without the matching shared libraries the ELF loader can fail before
Rust starts. Install the matching distribution packages or use a distribution
that provides them. `ldd target/release/bun-browser` shows missing libraries.
The WebKit process must be able to load Bun's embedded filter module from a
private directory under `TMPDIR` and connect to a Unix socket there. Choose a
short local path on an executable filesystem. Keep the WebKit sandbox enabled.

**macOS 14 or newer:** use Xcode Command Line Tools, the Apple SDK and the system
WebKit framework. The app requires named website data stores introduced in
macOS 14 to keep persistent profiles separate. WKWebView ships with macOS;
update or repair the OS if unavailable.
The adapter is experimental.

## Build commands

```text
cargo build --locked -p bun-browser
cargo run --locked -p bun-browser -- --ephemeral
cargo bun -wMCP --target release --feature MCP-server
cargo build --locked --release -p bun-browser --features MCP-server
```

The last two commands are equivalent. The `bun` alias runs the Rust helper
`bun-build`. Its `--target` selects `debug` or `release`, and either `-wMCP`
or `--feature MCP-server` compiles both transports. Use `--triple` to select
an architecture. Native Cargo calls that option `--target`. For example:

```text
rustup target add aarch64-pc-windows-msvc
cargo bun -wMCP --target release --feature MCP-server --triple aarch64-pc-windows-msvc
```

An explicit triple puts the output under `target/<triple>/release/`. The Rust
target supplies the standard library only. You also need a target linker, C
compiler, SDK, libraries and a matching WebView. For Linux cross-builds configure
Cargo's per-target linker, `CC`, `PKG_CONFIG_SYSROOT_DIR` and the target
`PKG_CONFIG_LIBDIR` for the sysroot. `build.rs` passes Cargo's target and linker
to the WebKit extension build. Native builds are the simplest starting point.

If you transfer the tested Linux x86_64 executable from a Windows filesystem,
copy `target/x86_64-unknown-linux-gnu/release/bun-browser` to the destination
machine. In the directory containing the copy, check it before running:

```text
sha256sum bun-browser
chmod u+x bun-browser
ldd ./bun-browser
./bun-browser --ephemeral
```

Compare the first result with the [local build record](../tasks/todo.md).
Resolve any missing libraries before launching. Rebuilding locally can change
the checksum.

## Platforms

`arm64` and `aarch64` refer to the same 64-bit ARM family. Neither a listed
Rust triple nor a registration descriptor constitutes a tested browser.

| OS | CPU | Rust target | Evidence / limitation |
| --- | --- | --- | --- |
| Windows 10/11 | x86_64 | `x86_64-pc-windows-msvc` | Fixed Version x64. No OS build-number filter. Test both supported Windows versions before publication. |
| Linux | x86_64 | `x86_64-unknown-linux-gnu` | Debian 12 under QEMU, GTK 3.24.38, WebKitGTK 2.50.6, Xvfb. See [verification](../tasks/todo.md). |
| Linux | x86 | `i686-unknown-linux-gnu` | Untested. Check distribution support for 32-bit WebKitGTK and the other native libraries. |
| Linux | ARM32 | `arm-unknown-linux-gnueabi`, `arm-unknown-linux-gnueabihf` | Untested. Match the CPU, floating-point ABI, WebKit and native dependency requirements. |
| Linux | ARMv7 | `armv7-unknown-linux-gnueabihf`, `armv7-unknown-linux-gnueabi` | Untested. Requires a corresponding userspace and WebKit build. |
| Linux | ARM64 | `aarch64-unknown-linux-gnu` | Untested. |
| macOS 14+ | Intel, Apple Silicon | `x86_64-apple-darwin`, `aarch64-apple-darwin` | Experimental adapter and registration code; no build or runtime verification. |

## Architecture

The [desktop runtime decision](decisions/001-desktop-runtime.md) explains
the choice of Dioxus, native page views and in-process services.

- **`bun-browser`** owns the application, windows, settings, browser controls,
  SQLite, local service and WebViews. Dioxus Desktop puts Rust components,
  state and event handlers in the native process with direct access to Tao
  and Wry. That makes it possible to reuse a desktop event loop and place
  native page views inside each window without a separate frontend build.
  The trusted controls have their own WebView. Dioxus supplies an HTML template
  and a JavaScript interpreter for DOM updates. [Rust macros](../crates/browser/src/ui/styles.rs)
  generate CSS. Bun also embeds JavaScript for [page search](../crates/browser/src/ui/find.rs),
  [extensions](../crates/browser/src/engine/system/popup.rs) and [MCP operations](../crates/automation/src/mcp/dom.rs).
  [Profile storage](../crates/browser/src/profile.rs) uses SQL through `rusqlite`
  and its bundled SQLite library, compiled from C. The application builds
  without standalone JS, TypeScript, Svelte, HTML or CSS files.
- **WebView developer tools:** Dioxus Desktop 0.7.10 references Wry developer
  tool methods in its menu implementation even in release builds. The direct
  Wry dependency enables those methods so the release build compiles. Bun
  disables them for page views. The Dioxus development server client is absent
  from the Windows and Linux application dependency trees.
- **`engine::Renderer` and `engine::Page`** separate tab logic from platform
  objects. A `ViewId` carries the tab ID and generation so stale callbacks
  cannot mutate a new instance. `SystemRenderer` creates Wry children with
  OS-specific navigation, permissions and PNG capture. A future
  [Servo](https://github.com/servo/servo) adapter would implement the same
  traits and emit `engine::Event` on the GUI thread. It would also need its
  own profile, input, compositor and permission integration. This build
  contains no Servo engine. The `servo_arc` dependency provides reference
  counting for `selectors`, a dependency of `adblock`.
- **`bun-automation`** defines commands, typed responses and the optional
  `rmcp` server. A bounded queue of 32 commands and per-call reply channels
  keep native handles on the GUI thread. See [MCP](MCP.md).
- **`bun-core`, `bun-shell`, `bun-transfer`** hold shared data types, input
  parsing, layout, legacy formats and the `.bun` archive reader/writer.
- **`bun-build`** provides `cargo bun version` and `cargo bun charts`.
  On Windows it also packages releases, tests portable updates and runs
  the [browser benchmarks](BENCHMARKS.md#reproduce). The build tool runs
  separately from the browser.
- **`LocalService`** starts with the desktop process on `127.0.0.1:0`. Its
  address appears in About. `GET`/`HEAD /api/visits` read the local SQLite
  counter. A same-origin `POST /api/hit` increments it. It also serves
  `/.well-known/security.txt`, `/assets/bun-icon.png` and `/assets/bun-logo.png`.
  Opening the browser does not send a hit. It has no remote database or proxy
  endpoint. A future external backend can replace the counter storage behind
  these handlers. `NativeClient` performs explicit Rust HTTP operations
  independently of a page's CORS policy; website fetches keep normal CORS.

The default window is 1200×800 logical pixels. The reference geometry is a
36 px tab row, 44 px toolbar, or a 256 px sidebar with an 8 px gap. The
original Rubik fonts, brand images, two support codes and 30 language catalogues
are embedded. Modal panels temporarily hide native content and can display an
in-memory capture of the active page.

### Checking source languages

Run these commands from a checkout of the revision you want to check. The
third command requires [GitHub Linguist](https://github.com/github-linguist/linguist).

```text
git rev-parse HEAD
git ls-tree -r -l HEAD
github-linguist --breakdown
cargo tree --locked -p bun-browser --features MCP-server -e normal,build
```

Linguist counts the bytes of eligible files in the Git revision. JavaScript,
CSS and SQL embedded in `.rs` files count toward Rust. The WebView
and libraries fetched by Cargo have their own source trees. GitHub updates
[its language statistics](https://github.com/github-linguist/linguist/blob/main/docs/how-linguist-works.md#how-linguist-works-on-githubcom)
in the background after a push. The [30 JSON catalogues](../assets/locales)
provide translations of the interface and guide.

### Startup and resource use

The desktop process uses two Tokio workers for asynchronous I/O. The WebView
runtime manages its own processes. A restored session initially keeps just
the tab metadata. Opening a page creates the first content WebView and
starts unpacking the enabled Shield lists. The [build script](../crates/browser/build.rs)
compiles the seven [bundled lists](../lists) separately, packing network rules
and keeping validated generic selectors for the page stylesheet. Updating
these copies requires a new build. The [refresh action](../crates/browser/src/ui/settings.rs)
fetches only enabled, user-added HTTPS lists. Tabs and windows reuse the
in-memory filtering engine and one escaped generic stylesheet per policy.
Pages with selector exceptions get a filtered stylesheet. Only the selected
language catalogues are parsed.

After 120 seconds of inactivity, a background page becomes eligible for
discard. Bun schedules checks around the next eligible page, groups nearby
deadlines and waits at least a minute before checking the same idle page
again. It keeps both sides of a split, loading or audible pages, pages with
active downloads, disposable tabs and tabs marked **Keep tab awake**.
The [form check](../crates/browser/src/tabs.rs) runs inside the document
and returns a boolean. Edits, filled fields, inaccessible frames, errors
and timeouts keep the page alive. A discarded tab reloads its URL. Use
the exception for custom editors and other unsaved JavaScript state.

On Windows, Bun sets the WebView2 memory target to `Low` for hidden page
views and for the controls while the window is minimized. Restoring a view
returns its target to `Normal`. Resizing a visible view keeps its current
memory target. The downloads panel observes progress only while open.
History renders batches of 100 visits and searches the full list of up to
4,000 entries.

The release profile uses size optimization, thin LTO, a single codegen unit
and stripped symbols. [Local file sizes](../tasks/todo.md) exclude the system
WebView and its data. They do not predict the memory used by a loaded site.

## Profiles and transfer

The default directory is `%APPDATA%\Bun\profiles\default` on Windows,
`$XDG_DATA_HOME/Bun/profiles/default` (normally `~/.local/share/Bun/profiles/default`)
on Linux and `~/Library/Application Support/Bun/profiles/default` on macOS.
The portable Windows build creates an NTFS junction at the lightweight
installer's `%LOCALAPPDATA%` path when possible. Existing profiles are
never merged. A locked profile or cross-volume move can leave the original
in use.
`--profile-dir` overrides it. The UI database is `bun.sqlite3` (WAL, schema
version 2). `settings.json`, `session.json`, `bookmarks.json`, `downloads.json`,
`history.jsonl` and the old bookmark icon cache are read during initial migration.
Original files remain on disk. Subsequent edits use SQLite. Site data belongs
to the runtime and is separate from the shell documents. Close Bun before
backing up the entire profile; keep the original until restore is verified.
On Linux, ordinary pages share one WebKit context across windows within the
profile. Temporary MCP sessions have their own shared context and a temporary
directory. Private and disposable pages use independent ephemeral contexts.
`--ephemeral` requires Tor, uses SQLite in memory and rejects MCP. See the
[privacy audit and setup guide](PRIVACY.ru.md). Bun requests WebKit's
`DocumentViewer` cache policy for temporary pages and the local UI to avoid
leaving HTTP cache writes pending when the window closes. On normal shutdown
it gives WebKit up to five seconds to clear the data stores under the temporary
profile before removing the directory. Persistent profiles skip this step.
On macOS, SQLite stores the local UUID of the persistent WKWebView store.
The OS manages its files outside the profile. Copying the SQLite database
also copies this identifier. Use a fresh profile and import a `.bun` archive
to create an independent profile on the same machine.

### Checking a profile backup

1. Quit Bun. Copy the closed profile to a separate directory.
   On Windows, WebView2 processes may briefly retain file handles after the
   last window closes. If a file is in use, wait for the runtime to exit
   before copying or moving the profile.
2. Start Bun with `bun-browser --profile-dir PATH_TO_COPY`. On first
   open Bun imports the legacy files in the copied profile root. If the copy
   already has an initialized `bun.sqlite3`, that database takes precedence.
3. Check settings, bookmarks, downloads, history and the list of sleeping
   tabs. Sign in to sites again as needed. Reinstall trusted extensions from
   their original packages.
4. Close the test instance before reopening the original profile. Changes in
   the copy stay separate.

### Keys and snapshots

Neither `.bun` format contains `vault.sqlite3`, password keys or disposable
tabs. A filesystem copy of the complete profile does include the encrypted
vault. Restoring it may require the original OS account and keyring.

**Privacy & Security → Keep on exit** also filters new keys, snapshots and
pre-import recovery copies. An unchecked category cannot be recovered from
these copies. When the archive omits tabs, bookmarks, history or download
records, the recipient keeps those parts of the current profile. The local
choice of what to delete on exit stays in `bun.sqlite3` across imports.

- A **settings key** is unencrypted. The preview shows its filename, creation
  time, version, layout, tab count, paused sites and bookmark availability.
  Choose whether to apply settings, replace bookmarks and open tabs. Tabs
  can be added to the current session or replace it. Saving and applying a key
  leave the current process running.
- By default, a **full snapshot** includes settings, windows, bookmarks, recent
  history, download records, accessible cookies and `localStorage` from live top-level
  origins. Export needs a nonempty password. The payload uses Argon2id and
  XChaCha20-Poly1305. The outer manifest is readable. The UI limits transfers to
  128 MiB, 16 windows and 500 tabs per window. Imported download records do
  not grant access to arbitrary file paths.
- **Export a snapshot:** finish downloads, save work in open pages, enter a
  password and choose **Export snapshot…**. Select the destination. Bun writes
  to a private temporary file in the same directory. It checks the SQLite
  profile for changes under a write lock before replacing the destination.
  If another window or process changed the profile, the original archive stays
  in place. Retry when the profile is idle. On success the desktop browser
  restarts and lists the saved path in Transfer & Backup. Reopened tabs wait
  for selection. The browser does not restore unsaved forms or running scripts.
- **Restore a snapshot:** use **Settings → Transfer & Backup → Import snapshot**.
  Choose the file, check the public metadata, enter its password and press
  **Unlock** or Enter. Review the decoded contents and the first 24 tab titles.
  Cancelling or entering a wrong password leaves the profile unchanged. Bun
  applies the archive held in memory, even if the original path changes.
- Finish downloads first. Press **Import & restart** in the preview and choose
  a password for the backup of the current profile. **Confirm: replace profile
  & restart** writes that encrypted copy under `backups/before-import-*.bun`
  before changing SQLite.
  Save this password separately. The backup can be opened through the same
  import screen. Bun tracks its last three automatic backups, removing older
  copies only if their contents still match. Move copies you want to keep
  indefinitely to another folder. A failed operation may leave an extra copy.
  If another window or process changes the stored profile during backup,
  Bun cancels the replacement. Retry the import when the profile is idle.
  The new process opens the restored windows with the imported settings and
  shows the recovery path in Transfer & Backup. It does not revisit the URL
  from the original command line. The pending website data travels through a
  private pipe. If the restart is interrupted, keep the original snapshot to
  recover data that had not reached the WebView.
- The latest successful transfer result, including the export or recovery path,
  is shared across windows and saved in SQLite until dismissed or replaced.
  Opening or cancelling a preview leaves that result visible.
- When a client owns an **MCP** process with a persistent profile, the preview
  offers **Import snapshot… → Restore**. Export and restore run in the same
  process to keep the transport connected. Restart the server manually for
  changes to network routing and WebView2's third-party cookie policy.
- A snapshot and its recovery copy have the same limits. File contents, extensions, passwords,
  IndexedDB, `sessionStorage`, caches and legacy engine-specific site folders
  are excluded. A live page is needed to read the WebView's cookie store.
  Cookie attributes and acceptance depend on the target engine. After import,
  the first new content view receives the cookies. Bun reports explicit
  rejections and retries only those cookies on the next new view. It writes
  storage after load, only to the matching origin. Reload if the site read its
  storage during startup or a write failed. Until the engine confirms a write,
  the pending data stays in memory, even for sleeping tabs. Subsequent
  snapshots include pending cookies only when **Keep on exit → Cookies** is
  checked. Desktop snapshot restarts carry the captured values over
  the private pipe. A normal exit or a new import clears the pending data.
  Existing unrelated site data is preserved.

## Feature boundaries

- Windows and Linux use different native request hooks. Shield checks frame
  loads and ad popups separately from direct navigation. WebView2 also reports
  whether the user initiated a popup. Shield blocks automatic windows on
  Windows unless an exception applies. Cosmetic selectors cover the page and
  same-origin frames, including elements added later. Changes to Shield update
  the styles of open pages. Reload to retry blocked requests. Support for
  uBlock scripts, redirects and procedural filters is limited. See
  [network and privacy details](../SECURITY.md).
- DoH and [Tor routing](#tor-routing) take effect when Bun restarts. They
  are mutually exclusive. Both are off by default in ordinary profiles.
  Maximum privacy requires Tor. Disposable tabs use the window's route.
- [Page downloads](#downloads) use the native transfer on Windows and Linux.
  The controls available during a transfer depend on the engine.
- Update checks use GitHub Releases and the website's `latest-windows.json`
  or `latest-linux.json`. Only the Windows portable build checks at startup,
  in an ordinary session. Maximum privacy disables the update checker.
  A valid website manifest
  wins a conflict. The `updates` branch remains a recovery source. Bun compares
  stable versions, caps each file at 512 MiB and checks SHA-256 before saving.
  On Windows the portable build downloads `Bun-VERSION.exe` using the matching
  `SHA256SUMS`. The verified child derives the target path from the PID,
  checks for the embedded runtime resource and stages a complete copy before
  signalling readiness. Linux uses the per-user `.run` file. The desktop
  saves the session before launch. The child waits for exit, replaces the
  executable and relaunches once with the same profile. Active downloads and profile
  transfers block this operation. Temporary profiles, MCP sessions, system
  packages and AppImages use the GitHub downloads page. See
  [release checks](RELEASING.md#test-upgrades-with-the-previous-browser-running).
- WKWebView currently lacks Bun's native request interception, site permission
  policy and page-level shortcut integration. Inactive pages are retained when
  their audio status is unknown. The adapter passes the SOCKS5 configuration
  to Wry. Routing, store isolation and snapshots remain unverified on macOS.

## Downloads

On Windows and Linux, Bun keeps the WebView's original transfer. A form
submission can return a file directly. Its request body and cookies stay in
the WebView. The same path handles `blob:` downloads created by HTTP(S)
documents. Browser controls receive a suggested name and progress events.
The WebView writes to a temporary directory next to the destination. When a
name is already taken, Bun suggests a numbered copy, such as `report (1).pdf`.
It publishes the finished file only if the destination is still free. Downloads
from pages are disabled in MCP sessions and disposable tabs. Keep Wry's default download handler
disabled when constructing page views: on WebKitGTK it can accept a destination
before Bun has a chance to approve or cancel the transfer.

WebView2 supports pause, resume and cancel. WebKitGTK exposes cancel only.
The **Retry** action for HTTP(S) starts a separate GET through Bun's selected
route, without the page's cookies or request body. For authenticated and form
downloads, repeat the action in the original site. A `blob:` URL has no
Retry action. The macOS adapter still uses a separate GET for HTTP(S) downloads.

## Tor routing

Select **Settings → Privacy & Security → Tor · SOCKS5**, then restart Bun.
By default this routes the page engine and native requests to a separately
managed service at `127.0.0.1:9050`. The indicator shows its address. Bun
cannot determine whether that service is running Tor.

To let Bun start a local helper, supply a trusted Tor Expert Bundle and set
`BUN_TOR_DIR` in the launching environment to the absolute directory containing
`tor.exe` (Windows) or `tor` (Linux), `geoip`, `geoip6` and the required
libraries. No Tor binary or database is downloaded by Bun. When both the
variable and Tor mode are active, Bun starts the helper with its own data
directory under the profile, shows bootstrap progress and forwards local
connections only after the helper reports 100%. The relay refuses connections
on failure. Remove `BUN_TOR_DIR` to use the external service again.

The functional tests use local processes and SOCKS fixtures. Tor 0.4.9.11 on
Debian accepted the helper options with `--verify-config`. The public Tor
network and the Windows Expert Bundle were not tested. See the [security
notes](../SECURITY.md#networking) before enabling this option.

## Extensions

Use **Menu → Extensions** to select a folder, ZIP or signed CRX. Confirm the
permissions and reload matching pages. ZIP files and folders are unsigned.
For local files, Bun accepts CRX3 and the previous Bun version's CRX2 variant
with an RSA/SHA-256 signature. Older SHA-1 packages are unsupported. The
Chrome Web Store button requests a package only when clicked and requires a
valid CRX3 publisher signature matching the requested ID. The live store flow
has not been tested. Extensions are disabled in temporary profiles and
disposable tabs.

Manifest V2/V3 content scripts run after loading a matching top-level page.
The store keeps a local copy of the selected scripts and resources. A popup
can load local files referenced by quoted paths in its entry HTML. Package
limits are 32 MiB for an archive, 4 MiB of selected resources and 256 popup
files, including up to 32 local background scripts. Popup scripts can use
callbacks or promises for these operations:

| API | Behavior |
| --- | --- |
| `runtime.getManifest`, `runtime.getURL`, `i18n` | Basic metadata, local resources and messages from the default locale with English fallback. |
| `storage.local` | Requires `storage`. `get`, `set`, `remove` and `clear` share up to 256 KiB of JSON per installation across windows. Writes resolve after SQLite saves the change. Removal or permission revocation clears the data. |
| `tabs.query` | Current window, optional `active` filter. Only `tabs` grants access to titles and URLs. |
| `tabs.create` | One new active tab per user-opened popup. Accepts a blank tab or HTTP(S) URL. Disabled in MCP sessions. |
| `tabs.sendMessage` | Requires `tabs` and a matching loaded page. Content scripts receive `runtime.onMessage` and may reply synchronously with JSON. |
| `runtime.sendMessage` | Lazily loads the popup's local `background.scripts` or classic `background.service_worker` entry. `runtime.onMessage` can return a promise or use `sendResponse`. |
| `action`, `browserAction` | Read or change up to four characters of badge text. |

The background handler runs in a separate JavaScript window inside the
popup, with the same permissions, CSP and lifetime. Closing the popup ends
the handler. It has no persistent service worker lifecycle or wake events.
Content scripts share the page's JavaScript environment. They have no direct
access to the popup's privileged API. Treat content messages and replies as
visible to the page. Background-only packages, isolated worlds, `webRequest`,
`declarativeNetRequest` and native messaging are unsupported.

## Default browser registration

Run `bun-browser --register` once at the final executable path to register
without requesting selection. `--set-default` includes registration. The
settings button asks for confirmation before requesting the change.

- **Windows:** writes per-user application capabilities, `BunBrowser.URL`
  and associations in HKCU. Select Bun for HTTP and HTTPS in Default Apps.
  The protected `UserChoice` keys are not written.
- **Linux:** writes `applications/bun-browser.desktop` and a hicolor icon
  under the user's data directory. `--set-default` invokes `xdg-mime default`
  for both schemes. Check with `xdg-mime query default x-scheme-handler/https`.
- **macOS:** creates or updates `~/Applications/Bun Browser.app` with a copy
  of the executable and URL types in `Info.plist`, then registers it with
  Launch Services. Select it in System Settings → Desktop & Dock. Re-register
  after replacing the executable.

Only HTTP and HTTPS are registered. Tests exercise descriptors and quoting
without changing the host's default applications. See [release checks](RELEASING.md).

On Windows and Linux, a regular desktop holds `instance.lock` in its profile
directory. A second launch for that directory sends the validated URL to the
running desktop. `instance.addr` contains a loopback port and two random
tokens, renewed at each start. The sender checks the receiver's token before
transmitting a URL. This private binary protocol accepts one HTTP(S) URL or a
focus request. It is separate from the local resource server and MCP. Private
and automated sessions do not participate. Do not copy these runtime files
between profiles.
