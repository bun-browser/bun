# Building and releasing Bun Browser

Build from the workspace root using the committed `Cargo.lock` and
[platform prerequisites](DEVELOPMENT.md#prerequisites).

Keep the LF line endings defined in [`.gitattributes`](../.gitattributes).
Rust embeds the locale files as strings and the build script reads the filter
lists directly. Check `git ls-files --eol -- assets/locales lists` before
building on Windows. The index and working copies should both show `lf`.

```text
cargo fmt --all -- --check
rustfmt --edition 2021 --check crates/browser/webkit/filter.rs
cargo clippy --locked --workspace --all-features --all-targets -- -D warnings
cargo check --locked -p bun-browser --no-default-features
cargo test --locked --workspace --all-features -- --test-threads=1
cargo bun -wMCP --target release --feature MCP-server
```

The WebKit web process module is compiled directly by `build.rs`, so run its
format check separately. Tests use loopback fixtures, isolated profiles and a
free port 9050 for a local SOCKS5 fixture. Do not run them against a real Tor
service. Run on a Windows x64 desktop or a Linux x64 desktop. For Linux without
a display the test command can be run as follows:

```text
env WEBKIT_DISABLE_COMPOSITING_MODE=1 WEBKIT_DISABLE_DMABUF_RENDERER=1 JSC_useJIT=false dbus-run-session -- xvfb-run -a env BUN_TEST_ISOLATED_CLIPBOARD=1 cargo test --locked --workspace --all-features --no-fail-fast -- --test-threads=1
```

The environment overrides above are for software rendering in the test VM.
Leave them unset when running on a normal desktop. Keep the WebKit sandbox
enabled. Avoid concurrent compiler workloads under software CPU emulation.

`BUN_TEST_ISOLATED_CLIPBOARD=1` enables two Linux checks that overwrite the
clipboard. Use it only inside a disposable X server. The test copies
diagnostics and all three donation addresses, compares the pasted text with the
originals and checks that closing the panel or tab leaves the text available.
On a regular desktop the suite checks the diagnostic fields without reading
or writing the system clipboard.

`webview.rs` drives the real binary through all 18 MCP tools over stdio. A
second client negotiates a Streamable HTTP session, opens a page and extracts
text from an SSE response. Both clients decode the captured PNG and check the
frame dimensions and byte count. The tests check fragment navigation without a
reload, script rejection during navigation, `wait_for` deadlines, invalid
selector errors and HTTP and JavaScript cookie access with third-party
protection enabled and disabled. A temporary MCP profile must share cookies and
local storage across its tabs. After closing stdio, both the temporary
profile and the WebKit filter directory must be gone.
An attachment must end a pending MCP navigation with an error, leave the
source page accessible and add no download record. On Linux the tests redirect
both the XDG downloads directory and the working directory to the same empty
folder and check that the browser leaves it empty. This also catches files
saved directly by a WebView before a browser callback runs.

`private_launch.rs` separately checks `--ephemeral` without MCP, including
SOCKS name resolution, proxy refusal and profile cleanup. To exercise a
packaged binary, set `BUN_TEST_BINARY` as described below and run
`cargo test --locked -p bun-browser --all-features --test private_launch`.
Run this separately from other tests that use port 9050.

Leave `BUN_SYNC_URL` unset unless the release has a verified HTTPS origin
for Bun's encrypted sync service. Test the service with disposable records,
including an ETag conflict, a deletion and a CSV import that stays local.
Check the interactive Windows Hello or Secret Service and polkit prompts
on the target desktop. See the [privacy checklist](../tasks/privacy/todo.md).

On Windows a local proxy fixture checks the separation between shell and
content. Opening blank tabs must leave the fixture's TCP listener untouched,
including speculative connections that send no HTTP headers. The test then
opens a page on a second loopback address and checks that the fixture served
its content through the proxy.

The desktop controls test operates the application UI,
checks the resulting SQLite profile and reads the files returned by a local
form and a generated download. It chooses a path inside the test profile in
place of a native file chooser. The test visits all eight settings sections,
matches all 15 guide headings to the index and follows the shortcuts link.
It checks that a blocked script is counted once, with the count moving from
the menu to the pinned Shield widget and back. It also checks duplicate
filenames, cancellation of a partial response and, on Windows, pause, resume and cleanup when the
native writer releases its file after cancellation. The transfer scenario
exports and previews a key, cancels a snapshot, tries the wrong password,
restores the same archive after file removal and reads the resulting backup.
It then exports again before waking the restored tabs. It checks the two
changes of process ID, the one-time restart record, the saved notifications,
both windows, cookies and `localStorage`. A concurrent write during export
must preserve the previous archive. Profile tests also cover conflicting
SQLite connections, failed publication and automatic backup rotation.
Linux tests verify access permissions for exported files and for both
temporary and persistent profile directories.
Extension tests cover the signed local CRX2 variant and CRX3. Modified
packages and CRX2 responses to a store request must be rejected.
These checks do not compare rendered pixels. The registration tests check
descriptors without changing system defaults. For a Linux registration check,
point `HOME`, `XDG_DATA_HOME` and `XDG_CONFIG_HOME` at a disposable test
profile and run `bun-browser --register`. Inspect the desktop entry in
`$XDG_DATA_HOME/applications` and the icon in `$XDG_DATA_HOME/icons/hicolor`.
To test `--set-default`, use an isolated account or a disposable VM with a
private XDG configuration. On Debian, check both associations using
`xdg-mime query default x-scheme-handler/http` and
`xdg-mime query default x-scheme-handler/https`. Both should return
`bun-browser.desktop`; unrelated associations should be preserved.
Real MCP client evidence is
tracked separately in [MCP.md](MCP.md).

To verify a separately built release on the target machine, set
`BUN_TEST_BINARY` to the absolute path of the trusted executable and run
`cargo test --locked -p bun-browser --all-features --test webview -- --test-threads=1`.
Use the same display and environment as above. Unset the variable afterward.
The test removes `BUN_TOR_DIR` from child environments to keep the SOCKS
fixture independent of installed helpers.

`target/release/bun-browser.exe` on Windows or `target/release/bun-browser`
on Linux/macOS contains the application assets. A release build without MCP is
`cargo build --locked --release -p bun-browser`. It writes to the same path,
so keep variants separate if distributing both. `--triple` changes the output
directory as described in [Development](DEVELOPMENT.md#build-commands).

Record the commit, OS, CPU, toolchain, WebView version, enabled features and
test results for each build. Include `LICENSES.txt`, `LICENSE-MIT`,
`LICENSE-APACHE`, `assets/fonts/OFL.txt` and required dependency and list
notices with any distribution. Cargo alone does not produce an installer, sign
binaries, notarize an app, upload files or publish an update feed. A successful
build alone does not establish support for another architecture.

## Packaging for automatic updates

Keep `BunSetup-VERSION.exe` and `BunSetup-VERSION-linux-x86_64.run` as feed
targets for installed copies. Portable Windows builds select the same release,
match the installer's hash in `SHA256SUMS`, and fetch only `Bun-VERSION.exe`.
Keep both Windows packages in the checksum list. Normal browsing does not
activate an MCP transport.

Use `workspace.package.version` in Cargo.toml. Update the lockfile, copy
the current release notes and site folder (excluding generated `latest-*.json`) to the new version's paths, then
run `cargo bun version --sync` followed by `cargo bun version`.
Keep historical notes and published binaries at their original versions.

- **Windows:** [build and test](WINDOWS.ru.md) the portable file with
  `cargo bun package`. Pass `--package-dir` with the independently
  prepared lightweight installer and all four Linux packages to prepare a
  complete release. The tool copies these files without modifying them.
  The lightweight Inno Setup package includes its own browser executable
  and uses the system WebView2 Runtime. Build that executable first with
  `BUN_SYSTEM_WEBVIEW2=1` in the build environment and
  `cargo build --locked --release -p bun-browser --features MCP-server`.
  Copy `target/release/bun-browser.exe` into the installer staging directory
  before clearing the variable and building the portable EXE at the same path.
  Run `cargo test --locked -p bun-browser --lib --all-features ui::updates::tests`
  in both environments. Keep the installer's legacy invocation
  `/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /CLOSEAPPLICATIONS`.
  Build the [setup helper](../packaging/windows.rs) with
  `cargo build --locked --release -p bun-build --features windows-setup --bin close-bun`.
  Embed `target/release/close-bun.exe` with `Flags: dontcopy`. Disable Restart
  Manager shutdown and restart (`CloseApplications=no`, a filter that excludes
  `bun.exe` even with `/CLOSEAPPLICATIONS`, and `RestartApplications=no`).
  In `PrepareToInstall`, extract and run the helper synchronously with the
  absolute `{app}` directory as one argument and, when provided, the positive
  decimal `/BUNWAITPID` value as a second argument. On extraction or launch
  failure, or any nonzero exit, stop before replacing files. Tell the user
  to use Menu → Exit and retry. The helper waits for the caller or sends
  `WM_CLOSE` to a single legacy window from the exact installation. Closing
  multiple legacy windows individually would discard part of the session.
  Use mutually exclusive `[Run]` entries: one `postinstall skipifsilent` and
  one `skipifnotsilent` for `/BUNWAITPID` or a non-portable legacy
  `/CLOSEAPPLICATIONS` update. Pass `/BUNPROFILE` as one quoted
  `--profile-dir` argument if present. For isolated tests use
  `/PORTABLE=1 /NOICONS /DIR=ABSOLUTE_TEMP_DIRECTORY` to suppress shortcuts
  and uninstall registration. This still relaunches for `/BUNWAITPID`;
  **always supply a disposable `/BUNPROFILE` for that test**.
  For normal installations, run `"{app}\bun.exe" --register` after copying
  files to make Bun available in Default Apps. Preserve an existing handler
  for another live Bun executable. Skip registration for `/PORTABLE=1`.
  Do not request selection or change `UserChoice` during setup.
- **Linux per-user:** the standalone [Rust helper](../packaging/linux.rs)
  embeds the executable, combined notices and the optional polkit policy.
  Verify that `org.bunbrowser.passwords.policy` matches the source file after
  installation and upgrade. The helper does not install system policy.
  Set `BUN_RELEASE_BINARY`
  and `BUN_RELEASE_NOTICES` to their absolute paths and `BUN_RELEASE_VERSION`
  to the plain Cargo version. Build on Linux x64 with
  `rustc --edition=2021 -Dwarnings -Copt-level=s -Cstrip=symbols -Cpanic=abort packaging/linux.rs -o "BunSetup-${BUN_RELEASE_VERSION}-linux-x86_64.run"`.
  In a temporary home test a fresh install and an upgrade over a test
  directory with `--silent --update --relaunch --wait-pid PID --dir DIR`.
  Check failure with a missing runtime, successful replacement, the old
  launcher and unchanged profile files. Run the package directly as an ELF
  file. The legacy `bash install.sh` command is no longer used.
- **Linux packages:** keep the package name `bun`.
  Install the executable at `/opt/bun/bun`, add `/usr/bin/bun-browser` and
  the original `/usr/bin/bun` links, the notices, `bun.desktop` and the
  hicolor 256px icon. System packages should install the reviewed
  `packaging/org.bunbrowser.passwords.policy` under `/usr/share/polkit-1/actions/`
  and list `secret-tool` and `pkcheck` as optional runtime requirements for
  the password manager. Check dependencies, extract the `.deb` and `.rpm`
  and compare the payload hashes. For AppImage provide an `AppRun` link
  to `usr/bin/bun-browser`, a desktop entry, notices and icon in the AppDir.
  Use the [type 2 runtime](https://github.com/AppImage/type2-runtime/tree/fedfad51acc2860b2916a1eef32ba4a500ff31ef)
  for x86_64 (SHA-256 `617aa77314d57c8b8e4fae9c3f0b35af7b30d5529cb69e98f64f92510ed98a46`).
  Check `--appimage-extract-and-run` with an actual WebKit page.

### Test upgrades with the previous browser running

Use an isolated installation, a profile path with spaces and two open tabs.
Record the old PID, executable path, version and session. Use
`cargo bun test-portable --artifacts PATH --previous OLD_PORTABLE_EXE`
for Windows. This runs the lightweight installer in portable mode, then checks
the update handshake, binary, profile and engine. To exercise only the portable
upgrade between two local builds, set `BUN_TEST_PREVIOUS` and `BUN_TEST_BINARY`
to their absolute paths and run
`cargo test --locked -p bun-build upgrade_between_local_builds -- --ignored --nocapture`.
For an installed copy, test the lightweight installer separately
with `/SILENT /NORESTART /NOCLOSEAPPLICATIONS /DIR=DIR /BUNWAITPID=PID /BUNPROFILE=PROFILE`.
On Linux use the [updater arguments](../crates/browser/src/ui/updates.rs).
Hold the old process open long enough to verify that the
binary is unchanged and no replacement process starts. Allow a normal exit.
Require exit code zero, a byte-for-byte match with the new release binary and
exactly one new browser process using that same profile. Check the tabs.
An independent installation must remain open. Also try setup without a PID:
on Windows verify graceful closure with one old window and refusal with
multiple profiles; on Linux require refusal while the old ELF is running.
The desktop controls test covers two windows, cancellation, launch failure,
profile transfer and duplicate confirmation.

### Verify the final Linux packages

Before publishing, install the `.run` in a temporary home and extract the
`.deb`, `.rpm` and AppImage into separate directories outside the build tree.
For each package:

1. Compare the browser's SHA-256 with the tested release binary. Run
   `env -u LD_LIBRARY_PATH ldd /absolute/path/to/browser` on each verified
   copy. Require resolved WebKitGTK 4.1 and GTK 3 libraries, no `not found`
   entries and no dependency on `libcef.so`.
2. In an authenticated X11 session (for example `xvfb-run -a`), preserve
   `XAUTHORITY` and unset `LD_LIBRARY_PATH`. Launch a loopback URL through
   the package's desktop entry and verify that the page executes JavaScript.
   For an extracted package, put its `usr/bin` first in the test session's
   `PATH` and confirm the running executable matches the package.
   Repeat with the old launcher after a manual `.run` upgrade.
3. Run the compiled `webview` test executable with `BUN_TEST_BINARY` set
   to the installed or extracted launcher. Require both
   `all_tools_control_live_webview_tabs` and
   `http_sse_controls_a_live_page_and_returns_a_decodable_screenshot` to
   pass. Both tests decode the PNG returned by the browser.

Stop publication if any package fails these checks.

## Publishing and rollback

1. Make a draft GitHub release for the exact tested commit. Upload the six
   packages and `SHA256SUMS`. Verify names, sizes and digests before publishing.
2. Verify public HTTPS downloads independently of the authenticated GitHub
   session. Publish the release before changing the `updates` branch.
   Check the [download site](https://bun-browser.bun-browser.workers.dev/)
   and README against the published assets. Test the links both with and
   without JavaScript. The website is deployed separately from the browser.
3. Keep `latest-windows.json`, `latest-linux.json` and `SHA256SUMS` together in
   one feed commit, with copies under `vVERSION/`. Each manifest has `version`,
   `url`, `sha256`, `size` (bytes) and `notes`. Test both raw manifest URLs and
   verify package bytes against those manifests. Maintain identical live
   manifests at the website root. Leave existing archives intact.
4. If a package is faulty, announce the issue. Roll back only to a release
   verified on the affected platform, using a new feed commit. Preserve published
   package bytes and use a new patch version for a correction. The updater
   does not force a downgrade or restore profiles.
