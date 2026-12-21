//! Functional test: a client launches the shipping executable and drives native
//! WebViews via MCP. Nothing leaves loopback; captures stay in memory.
#![cfg(all(
    feature = "MCP-server",
    target_arch = "x86_64",
    any(windows, target_os = "linux")
))]
use axum::{response::Html, routing::get, Router};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};
use std::{io::Cursor, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines},
    net::TcpListener,
    process::{Child, ChildStdin, ChildStdout, Command},
    time::timeout,
};

struct Client {
    temp: tempfile::TempDir,
    child: Child,
    stdin: ChildStdin,
    stdout: Lines<BufReader<ChildStdout>>,
    seq: u64,
}

impl Client {
    async fn start() -> Self {
        Self::with_profile(None).await
    }

    async fn with_profile(root: Option<&std::path::Path>) -> Self {
        let temp = tempfile::tempdir().unwrap();
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_bun-browser"));
        if let Some(dir) = root {
            cmd.arg("--profile-dir").arg(dir);
        } else {
            cmd.arg("--ephemeral");
        }
        let mut child = cmd
            .env("TEMP", temp.path())
            .env("TMP", temp.path())
            .env("TMPDIR", temp.path())
            .args(["--mcp", "stdio"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let stdin = child.stdin.take().unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap()).lines();
        let mut client = Self {
            temp,
            child,
            stdin,
            stdout,
            seq: 0,
        };
        let info = client
            .request(
                "initialize",
                json!({
                    "protocolVersion":"2025-11-25","capabilities":{},
                    "clientInfo":{"name":"bun-native-client","version":"1"}
                }),
            )
            .await;
        assert_eq!(info["serverInfo"]["name"], "bun-browser");
        client
            .stdin
            .write_all(b"{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n")
            .await
            .unwrap();
        client
    }

    async fn request(&mut self, method: &str, params: Value) -> Value {
        self.seq += 1;
        let packet = json!({"jsonrpc":"2.0","id":self.seq,"method":method,"params":params});
        self.stdin
            .write_all(format!("{packet}\n").as_bytes())
            .await
            .unwrap();
        let msg = timeout(Duration::from_secs(100), self.stdout.next_line())
            .await
            .unwrap_or_else(|_| panic!("timed out: {packet}"))
            .unwrap()
            .unwrap_or_else(|| {
                panic!("unexpected EOF: {packet}, exit {:?}", self.child.try_wait())
            });
        let resp: Value = serde_json::from_str(&msg)
            .unwrap_or_else(|_| panic!("non-MCP output on stdout: {msg}"));
        assert_eq!(resp["id"], self.seq, "{resp}");
        assert!(resp.get("error").is_none(), "{packet} -> {resp}");
        resp["result"].clone()
    }

    async fn call(&mut self, name: &str, arguments: Value) -> Value {
        self.request("tools/call", json!({"name":name,"arguments":arguments}))
            .await
    }

    async fn text(&mut self, name: &str, arguments: Value) -> String {
        let result = self.call(name, arguments).await;
        assert_ne!(result["isError"], true, "{name} -> {result}");
        result["content"][0]["text"].as_str().unwrap().into()
    }

    async fn tabs(&mut self) -> Vec<Value> {
        serde_json::from_str(&self.text("list_tabs", json!({})).await).unwrap()
    }

    async fn finish(mut self) {
        drop(self.stdin);
        let exit = timeout(Duration::from_secs(30), self.child.wait())
            .await
            .unwrap()
            .unwrap();
        assert!(exit.success(), "{exit}");
        assert!(
            !self
                .temp
                .path()
                .read_dir()
                .unwrap()
                .flatten()
                .any(|entry| entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with("bun-private-")),
            "temporary WebView profile was left behind"
        );
    }
}

#[tokio::test]
async fn persistent_browser_restores_tabs_without_network_until_selection() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let base = fixture().await;
    let url = format!("{base}/one");
    let mut client = Client::with_profile(Some(root)).await;
    client.text("open_url", json!({"url":url})).await;
    client.finish().await;
    assert!(root.join("bun.sqlite3").is_file());
    let mut client = Client::with_profile(Some(root)).await;
    let tabs = client.tabs().await;
    assert_eq!(tabs.len(), 1);
    assert_eq!(tabs[0]["url"], url);
    assert_eq!(tabs[0]["suspended"], true);
    let db = bun_browser::profile::Profile::open(root).unwrap();
    assert_eq!(db.history(10).unwrap().len(), 1);
    client
        .text("select_tab", json!({"tab_id":tabs[0]["id"]}))
        .await;
    assert_eq!(
        client.text("get_text", json!({"selector":"h1"})).await,
        "Привет, Bun"
    );
    client.finish().await;
    assert_eq!(db.history(10).unwrap().len(), 2);
}

async fn fixture() -> String {
    let server = Router::new()
        .route("/one", get(|| async { Html(
            r#"<!doctype html><meta charset="utf-8"><title>One</title>
            <h1>Привет, Bun</h1><label for="q">Query</label><input id="q">
            <button id="submit" onclick="document.querySelector('output').innerText=document.querySelector('input').value">Apply</button>
            <output></output><div style="height:6000px">scroll</div>"#
        )}))
        .route("/two", get(|| async { Html("<!doctype html><title>Two</title><p>Second page</p>") }));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, server).await.unwrap() });
    base
}

#[tokio::test]
async fn all_tools_control_live_webview_tabs() {
    let base = fixture().await;
    let mut client = Client::start().await;
    let first = client.tabs().await;
    assert_eq!(first.len(), 1);
    let one = &first[0]["id"];
    assert!(client.call("screenshot", json!({})).await["isError"] == true);
    client
        .text("open_url", json!({"url":format!("{base}/one")}))
        .await;
    let html = client.text("get_html", json!({})).await;
    assert!(html.contains("<title>One</title>"), "{html}");
    assert_eq!(
        client.text("get_text", json!({"selector":"h1"})).await,
        "Привет, Bun"
    );
    assert_eq!(
        client
            .text("get_text", json!({"selector":"h1","offset":8,"limit":3}))
            .await,
        "Bun"
    );
    assert_eq!(
        client
            .text("execute_js", json!({"expression":"21 * 2"}))
            .await,
        "42"
    );
    let controls = client.text("inspect", json!({})).await;
    assert!(
        controls.contains("#submit") && controls.contains("#q"),
        "{controls}"
    );
    let literal = "'); throw Error(2); // 👋";
    client
        .text("fill", json!({"selector":"#q","value":literal}))
        .await;
    client.text("click", json!({"selector":"#submit"})).await;
    client
        .text("wait_for", json!({"selector":"output","text":literal}))
        .await;
    assert_eq!(
        client.text("get_text", json!({"selector":"output"})).await,
        literal
    );
    client.text("scroll", json!({"pixels":300})).await;
    assert!(
        client
            .text("execute_js", json!({"expression":"window.scrollY"}))
            .await
            .parse::<f64>()
            .unwrap()
            > 0.
    );
    let shot = client.call("screenshot", json!({})).await;
    assert_ne!(shot["isError"], true, "{shot}");
    let content = &shot["content"][0];
    assert_eq!(content["type"], "image");
    assert_eq!(content["mimeType"], "image/png");
    let data = STANDARD.decode(content["data"].as_str().unwrap()).unwrap();
    let mut reader = png::Decoder::new(Cursor::new(data)).read_info().unwrap();
    let mut frame = vec![0; reader.output_buffer_size().unwrap()];
    let decoded = reader.next_frame(&mut frame).unwrap();
    assert!(decoded.width > 100 && decoded.height > 100);
    assert_eq!(decoded.buffer_size(), frame.len());
    reader.finish().unwrap();

    for (name, args) in [
        ("open_url", json!({"url":"javascript:alert(1)"})),
        ("open_url", json!({"url":"file:///private.txt"})),
        ("select_tab", json!({"tab_id":9999999})),
        ("click", json!({"selector":"#missing"})),
        (
            "execute_js",
            json!({"expression":"(()=>{throw Error('rejected')})()"}),
        ),
        ("wait_for", json!({"selector":"#missing","timeout_ms":150})),
    ] {
        assert_eq!(client.call(name, args).await["isError"], true, "{name}");
    }
    client
        .text("open_url", json!({"url":format!("{base}/two")}))
        .await;
    assert_eq!(
        client.text("get_text", json!({})).await.trim(),
        "Second page"
    );
    client.text("back", json!({})).await;
    client.text("wait_for", json!({"text":"Привет"})).await;
    client.text("forward", json!({})).await;
    client.text("wait_for", json!({"text":"Second page"})).await;
    client.text("reload", json!({})).await;
    client.text("stop", json!({})).await;
    client
        .text("new_tab", json!({"url":format!("{base}/one")}))
        .await;
    let tabs = client.tabs().await;
    assert_eq!(tabs.len(), 2);
    assert_eq!(tabs[1]["active"], true);
    assert_eq!(
        client.text("get_text", json!({"tab_id":one})).await.trim(),
        "Second page"
    );
    client.text("select_tab", json!({"tab_id":one})).await;
    assert_eq!(client.tabs().await[0]["active"], true);
    client
        .text("close_tab", json!({"tab_id":tabs[1]["id"]}))
        .await;
    client.text("close_tab", json!({"tab_id":one})).await;
    assert_eq!(client.tabs().await[0]["url"], "bun://newtab");
    client.finish().await;
}
