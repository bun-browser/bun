# Automating Bun Browser locally

[Bun 2.1.6 downloads](https://github.com/bun-browser/bun/releases/tag/v2.1.6)
include MCP. To build it yourself use `cargo bun -wMCP --target release --feature MCP-server`.
Put the directory containing `bun-browser` on the **client process's** `PATH`,
or replace `bun-browser` in the sample command with the absolute path.

- The Windows installer keeps the name `bun.exe` for existing shortcuts.
  The usual path is `%LOCALAPPDATA%\Programs\Bun\bun.exe`. Expand the environment
  variable first and escape backslashes in JSON, for example
  `"C:\\Users\\Alice\\AppData\\Local\\Programs\\Bun\\bun.exe"`.
  A local Cargo build uses `target\release\bun-browser.exe`.
- The Linux packages provide `/usr/bin/bun-browser`. The per-user installer
  uses `~/.local/opt/bun/bun` and offers `~/.local/bin/bun-browser`. Use an
  absolute path if your client does not expand `~`.

The server uses the official [Rust MCP SDK](https://github.com/modelcontextprotocol/rust-sdk).
Each process chooses one transport. Launch separate processes with separate
profiles if two clients need independent browser sessions. An interactive
desktop session is required; Linux can use Xvfb for unattended functional tests.

## Stdio

An MCP launch without `--profile-dir` uses a temporary automation workspace.
Its tabs share cookies and local storage. On Linux this uses one WebKit
context backed by the workspace directory. Data can be written to disk
until Bun cleans up that directory on exit or after a crash.
`--ephemeral` and `--private` explicitly reject both MCP transports. The
password manager and disposable tabs are unavailable during automation.

Configure the client to run `bun-browser` with the two arguments `--mcp` and
`stdio`. The client owns the process. JSON-RPC is newline-delimited on stdin
and stdout. Diagnostics go to stderr. Closing stdin ends the browser session.
Do not start a second copy manually for this transport.

## Streamable HTTP and SSE

Start `bun-browser --mcp http --port 39847`. Point a native MCP client at
`http://127.0.0.1:39847/mcp`. Change the port in both places if it is occupied.
`--port 0` selects a free port and reports it on stderr. Close the browser
to stop serving. There is one `/mcp` endpoint with Server-Sent Events, no
separate `/sse` or `/messages` route.

A protocol client sends `initialize` with `Content-Type: application/json` and
`Accept: application/json, text/event-stream`, retains `Mcp-Session-Id` and
sends `notifications/initialized` before `tools/list` or `tools/call`. Send the
negotiated `MCP-Protocol-Version` and session ID on subsequent requests. Parse
SSE `data:` events. HTTP bodies are limited to 512 KiB. A plain browser fetch
with `Origin` or `Sec-Fetch-Site` is rejected. Only the exact `Host` values
`127.0.0.1:PORT` and `localhost:PORT` are accepted; the bind address is IPv4
loopback. There is no authentication, TLS or remote mode.

**Treat access as control of the first window and the sites signed in there.**
Sessions on the same HTTP listener share the browser. Do not forward the port.
Both transports default to a temporary profile. Use `--profile-dir PATH` only
with a dedicated automation profile. Avoid sensitive data and review any
actions suggested by a page before permitting the client to execute them.

## Client configuration

Merge the relevant entry into the existing client configuration. Choose one
transport for a given server name. The `.toml` and `.json` files are examples
for the clients; Bun does not read them or modify client settings.

| Client | Stdio | HTTP | Windows x64 check |
| --- | --- | --- | --- |
| Claude Desktop | [claude_desktop_config.json](../configs/claude_desktop_config.json) | Use stdio | A local test client ran the configured command and discovered 18 tools. Claude Desktop itself was unavailable. |
| Codex | [codex.toml](../configs/codex.toml) | [codex-http.toml](../configs/codex-http.toml) | CLI 0.179.0 listed both configurations. `app-server` discovered and called all 18 tools on each transport. Both PNGs decoded successfully. |
| OpenCode V2 | [opencode.json](../configs/opencode.json) | [opencode-http.json](../configs/opencode-http.json) | 2.6.6 automatically connected over both transports with both project and global configuration. |

- **Claude Desktop:** open Settings → Developer → Edit Config. The common paths
  are `%APPDATA%\Claude\claude_desktop_config.json` on Windows and
  `~/Library/Application Support/Claude/claude_desktop_config.json` on macOS.
  Restart the client. A GUI launch may need an absolute command path.
- **Codex:** merge the server table into `$CODEX_HOME/config.toml` (default
  `~/.codex/config.toml`), then run `codex mcp list`. For HTTP start Bun first.
- **OpenCode V2:** merge `mcp.servers` into the project's `opencode.json` or
  the global `opencode.jsonc` in the OpenCode config directory. For HTTP,
  start Bun first. Open the project in OpenCode and check `opencode mcp list`
  against the running server. The expected status is `bun-browser connected`.

OpenCode 2.6.6 loads MCP configuration asynchronously. During startup,
`opencode mcp list --standalone` can report `No MCP servers configured` even
when the configuration has been read. When using the
[OpenCode server API](https://opencode.ai/docs/server), subscribe to
`GET /api/event` and check `GET /api/mcp` for the same project. An empty
initial list or a `pending` status can occur during discovery. Follow
`mcp.status.changed` for `bun-browser` until the status changes to `connected`
or a failure is reported. All four combinations above reached `connected`
without manual registration.

The stdio check launched the command from the Claude Desktop JSON with
`bun-browser` on `PATH`. A test client negotiated protocol versions
`2024-11-05`, `2025-03-26`, `2025-06-18` and `2025-11-25` in separate
processes. Each returned 18 tools and a valid `list_tabs` result. Actual
Claude Desktop discovery and permissions still need verification.

For the Codex check, a fresh `CODEX_HOME` contained only the selected TOML
configuration at startup. The client used `mcpServerStatus/list`, then
`thread/start` with `ephemeral: true` and `mcpServer/tool/call` with that
thread's ID. It read two loopback pages, filled an input with Unicode text,
clicked a button and verified the output, navigated through history and
switched tabs. An independent PNG decoder read both images from the tool responses in memory.
This exercised the MCP client without making a model request.

## The 18 tools

Start with `list_tabs`. Use the integer `id` returned by Bun. IDs are local to
the window and can change on restart. `tab_id` defaults to the active tab
except where required. `bun://newtab`
and the support screen are internal. Page extraction, JavaScript and capture
require a loaded HTTP(S) document. External URLs cannot contain credentials
or control characters and are limited to 16 KiB.
Await navigation before accessing a page. While a load is in progress, direct
page actions and captures return `page is still loading`. `wait_for` can wait
through a load. Check `list_tabs` for `loading: false` or call `stop` to cancel
the navigation. Fragment navigation and same-document history changes preserve
the current document. A missing page, rejected URL or network failure is
reported through `isError`. File downloads are disabled in automation
sessions. A navigation to an attachment returns
an error and leaves the previous document accessible.

| Tools | Arguments and behavior |
| --- | --- |
| `list_tabs` | `{}` → IDs, titles, URLs, active, loading and suspended flags |
| `open_url`, `new_tab` | `url` required for `open_url`; optional for `new_tab`, which selects the created tab |
| `select_tab`, `close_tab` | Required `tab_id`. Selecting a suspended tab loads it. Closing the final tab creates a blank one. |
| `back`, `forward`, `reload`, `stop` | Navigate the chosen tab. Stop also resolves any pending navigation with an error. |
| `get_html`, `get_text` | Optional CSS `selector`, `offset` and `limit` in UTF-16 code units. Default limit 100,000, maximum 1,000,000. |
| `screenshot` | Visible page viewport, excluding browser UI. Close overlays and select the page first. Returns an MCP `image` block with base64 `image/png`, maximum 10 MiB. |
| `execute_js` | `expression` is a synchronous JavaScript expression up to 128 KiB returning a JSON value. Use `wait_for` for asynchronous changes. |
| `inspect` | Up to 150 visible controls and links, with CSS selectors and labels. Omits field values. |
| `click`, `fill` | CSS `selector`; `fill` also requires a string `value` up to 64 KiB. It dispatches `input` and `change` events. No file selection. |
| `scroll` | Bring a `selector` into view or scroll by `pixels`, default 600. |
| `wait_for` | Visible `selector` and/or matching `text`, `timeout_ms` default 5,000, maximum 30,000. Stays on the initially selected tab. |

Use `inspect` to find actionable selectors without sending the entire DOM.
`click`, `fill` and `scroll` handle common actions without hand-written
JavaScript. `wait_for` lets the agent wait for a specific page change without
guessing how long it will take. Selectors are limited to 4 KiB and target the first
match in the top-level document. DOM clicks are synthetic; some sites require
real user activation. The queue holds 32 commands. Calls have a 60-second response
deadline. Check the `isError` field even when JSON-RPC succeeds.
Only `wait_for` retries its read-only condition when the document is loading
or the WebView returns no result. Its deadline includes finding the active tab.
Invalid selectors report an error. When a call that can change the page loses
its response, check the page state before deciding whether to repeat it.

### Example session

After initialization, send a `tools/call` request:

```json
{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"list_tabs","arguments":{}}}
```

If the active tab has ID `1`, the following requests open a page and read
its heading. Substitute the actual tab ID and wait for each response before
sending the next request.

```json
{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"open_url","arguments":{"tab_id":1,"url":"https://example.org/"}}}
```

```json
{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"get_text","arguments":{"tab_id":1,"selector":"h1"}}}
```

```json
{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"screenshot","arguments":{"tab_id":1}}}
```

Read `result.content[0].text` for text. For an image, check
`result.content[0].mimeType` and decode the base64 string in
`result.content[0].data`. The functional test in
[`webview.rs`](../crates/browser/tests/webview.rs) uses a local fixture.
It decodes the base64 data, runs a PNG decoder and checks the frame dimensions
for images from both the stdio and Streamable HTTP/SSE transports.
