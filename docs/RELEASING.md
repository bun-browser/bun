# Development builds

Build from the workspace root using the committed `Cargo.lock` and
[platform prerequisites](DEVELOPMENT.md#prerequisites).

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
diagnostics and both support addresses, compares the pasted text with the
originals and checks that closing the panel or tab leaves the text available.
On a regular desktop the suite checks the diagnostic fields without reading
or writing the system clipboard.

`webview.rs` drives the real binary through all 18 MCP tools over stdio. A
second client negotiates a Streamable HTTP session, opens a page and extracts
text from an SSE response. Both clients decode the captured PNG and check the
frame dimensions and byte count. The tests check fragment navigation without a
reload, script rejection during navigation, `wait_for` deadlines, invalid
selector errors and HTTP and JavaScript cookie access with third-party
protection enabled and disabled. A temporary profile must share cookies and
local storage across its tabs. After closing stdio, both the temporary
profile and the WebKit filter directory must be gone.
An attachment must end a pending MCP navigation with an error, leave the
source page accessible and add no download record. On Linux the tests redirect
both the XDG downloads directory and the working directory to the same empty
folder and check that the browser leaves it empty. This also catches files
saved directly by a WebView before a browser callback runs.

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
notices with any distribution. The build does not produce an installer, sign
binaries, notarize an app, upload files or publish an update feed. A successful
build alone does not establish support for another architecture.
