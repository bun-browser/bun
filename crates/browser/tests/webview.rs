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
        Self::launch(root, |_| {}).await
    }

    async fn launch(root: Option<&std::path::Path>, configure: impl FnOnce(&mut Command)) -> Self {
        let temp = tempfile::tempdir().unwrap();
        // A release built on another host can be exercised with the same
        // functional suite. Only use this override for a trusted executable.
        let exe = std::env::var_os("BUN_TEST_BINARY")
            .unwrap_or_else(|| env!("CARGO_BIN_EXE_bun-browser").into());
        let mut cmd = Command::new(exe);
        #[cfg(target_os = "linux")]
        {
            // Wry can save a download before Bun ever receives the event.
            // Isolate both its XDG destination and its working-directory fallback.
            let downloads = temp.path().join("Downloads");
            std::fs::create_dir(&downloads).unwrap();
            std::fs::write(
                temp.path().join("user-dirs.dirs"),
                format!("XDG_DOWNLOAD_DIR=\"{}\"\n", downloads.display()),
            )
            .unwrap();
            cmd.env("XDG_CONFIG_HOME", temp.path())
                .current_dir(&downloads);
        }
        if let Some(dir) = root {
            cmd.arg("--profile-dir").arg(dir);
        } else {
            cmd.arg("--ephemeral");
        }
        configure(&mut cmd);
        let mut child = cmd
            .env_remove("BUN_TOR_DIR")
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
        #[cfg(target_os = "linux")]
        if root.is_none() {
            use std::os::unix::fs::PermissionsExt;
            let profile = client
                .temp
                .path()
                .read_dir()
                .unwrap()
                .flatten()
                .find(|e| e.file_name().to_string_lossy().starts_with("bun-private-"))
                .expect("temporary profile");
            assert_eq!(profile.metadata().unwrap().permissions().mode() & 0o077, 0);
        }
        client
            .stdin
            .write_all(b"{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n")
            .await
            .unwrap();
        client
    }

    async fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.send(method, params).await;
        self.receive(id).await
    }

    async fn send(&mut self, method: &str, params: Value) -> u64 {
        self.seq += 1;
        let packet = json!({"jsonrpc":"2.0","id":self.seq,"method":method,"params":params});
        self.stdin
            .write_all(format!("{packet}\n").as_bytes())
            .await
            .unwrap();
        self.seq
    }

    async fn receive(&mut self, id: u64) -> Value {
        let msg = timeout(Duration::from_secs(100), self.stdout.next_line())
            .await
            .unwrap_or_else(|_| panic!("timed out: request {id}"))
            .unwrap()
            .unwrap_or_else(|| {
                panic!(
                    "unexpected EOF: request {id}, exit {:?}",
                    self.child.try_wait()
                )
            });
        let resp: Value = serde_json::from_str(&msg)
            .unwrap_or_else(|_| panic!("non-MCP output on stdout: {msg}"));
        assert_eq!(resp["id"], id, "{resp}");
        assert!(resp.get("error").is_none(), "request {id} -> {resp}");
        resp["result"].clone()
    }

    async fn call(&mut self, name: &str, arguments: Value) -> Value {
        self.request("tools/call", json!({"name":name,"arguments":arguments}))
            .await
    }

    async fn text(&mut self, name: &str, arguments: Value) -> String {
        let context = (name == "wait_for").then(|| arguments.to_string());
        let result = self.call(name, arguments).await;
        assert_ne!(
            result["isError"],
            true,
            "{name} {} -> {result}",
            context.as_deref().unwrap_or_default()
        );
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
        #[cfg(target_os = "linux")]
        assert_eq!(
            std::fs::read_dir(self.temp.path().join("Downloads"))
                .unwrap()
                .next()
                .map(|entry| entry.unwrap().file_name()),
            None,
            "an MCP session saved a page download"
        );
        for entry in self.temp.path().read_dir().unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy();
            assert!(
                !name.starts_with("bun-private-") && !name.starts_with("bun-webkit-"),
                "temporary WebView files were left behind at {}",
                path.display()
            );
        }
    }
}

#[cfg(windows)]
#[tokio::test]
async fn internal_tabs_skip_the_webview_proxy_but_pages_still_use_it() {
    let proxy = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = proxy.local_addr().unwrap();
    // Exempt the Dioxus event socket. Route a second loopback address through
    // the fixture so a proxy disabled for all WebViews cannot pass this test.
    let mut client = Client::launch(None, |cmd| {
        cmd.env(
            "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS",
            format!("--proxy-server=http://{addr} --proxy-bypass-list=<-loopback>;127.0.0.1"),
        );
    })
    .await;
    assert_eq!(client.tabs().await[0]["url"], "bun://newtab");
    client.text("new_tab", json!({})).await;
    assert_eq!(client.tabs().await.len(), 2);
    // A speculative TCP connection need not send an HTTP request.
    let early = timeout(Duration::from_millis(250), proxy.accept()).await;
    let preconnected = early.is_ok();
    drop(early);

    let url = format!("http://127.0.0.2:{}/page", addr.port());
    let target = url.clone();
    let server = Router::new().fallback(get(move |uri: axum::http::Uri| async move {
        if uri.to_string() == target {
            Html("<h1>Page via proxy</h1>")
        } else {
            Html("")
        }
    }));
    tokio::spawn(async move { axum::serve(proxy, server).await.unwrap() });
    client.text("open_url", json!({"url":url})).await;
    assert_eq!(client.text("get_text", json!({})).await, "Page via proxy");
    client.finish().await;
    assert!(!preconnected, "internal WebView opened a proxy connection");
}

#[tokio::test]
async fn attachment_navigation_returns_an_mcp_error_without_saving_a_file() {
    let dir = tempfile::tempdir().unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}/", listener.local_addr().unwrap());
    let url = format!("{origin}attachment");
    let server = axum::Router::new()
        .route(
            "/",
            axum::routing::get(|| async {
                axum::response::Html("<title>Source</title><p>original page</p>")
            }),
        )
        .route(
            "/attachment",
            axum::routing::get(|| async {
                (
                    [("content-disposition", "attachment; filename=from-mcp.bin")],
                    "sample",
                )
            }),
        );
    tokio::spawn(async move { axum::serve(listener, server).await.unwrap() });
    let mut client = Client::with_profile(Some(dir.path())).await;
    client.text("open_url", json!({"url":origin})).await;
    let result = timeout(
        Duration::from_secs(45),
        client.call("open_url", json!({"url":url})),
    )
    .await
    .expect("an attachment must complete the pending navigation");
    assert_eq!(result["isError"], true, "{result}");
    assert_eq!(client.tabs().await[0]["loading"], false);
    assert_eq!(client.tabs().await[0]["url"], origin);
    assert!(client
        .text("get_text", json!({}))
        .await
        .contains("original page"));
    client.finish().await;
    let profile = bun_browser::profile::Profile::open(dir.path()).unwrap();
    assert!(profile.downloads().unwrap().items.is_empty());
}

#[tokio::test]
async fn commands_during_navigation_cannot_run_in_the_next_document() {
    use std::sync::Arc;
    use tokio::sync::Notify;
    let origin = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/pending", origin.local_addr().unwrap());
    // Wait for the HTTP request, not the first accepted socket. A WebView
    // can open multiple TCP connections and leave a speculative one idle.
    let started = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    let app = Router::new().route(
        "/pending",
        get({
            let started = started.clone();
            let release = release.clone();
            move || async move {
                started.notify_one();
                release.notified().await;
                Html("<p>ok</p>")
            }
        }),
    );
    tokio::spawn(async move { axum::serve(origin, app).await.unwrap() });
    let mut client = Client::start().await;
    client.tabs().await;
    let pending = client
        .send(
            "tools/call",
            json!({"name":"open_url","arguments":{"url":url}}),
        )
        .await;
    // Hold the first response until these commands return. Wry can otherwise
    // queue a script without its callback and execute it in a different page.
    timeout(Duration::from_secs(60), started.notified())
        .await
        .expect("WebView did not request /pending");
    for (name, args) in [
        (
            "execute_js",
            json!({"expression":"window.unexpected = true"}),
        ),
        ("screenshot", json!({})),
    ] {
        let response = client.call(name, args).await;
        assert_eq!(response["isError"], true, "{name}");
        assert!(
            response["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("loading"),
            "{response}"
        );
    }
    // A read-only waiter may recheck the same tab, but must not submit
    // JavaScript to the loading document, or outlive its own deadline.
    let wait = client
        .call("wait_for", json!({"text":"ok","timeout_ms":250}))
        .await;
    assert_eq!(wait["isError"], true, "{wait}");
    assert_eq!(wait["content"][0]["text"], "wait timed out");
    release.notify_one();
    assert_eq!(client.receive(pending).await["isError"], false);
    assert_eq!(
        client
            .text("execute_js", json!({"expression":"!!window.unexpected"}))
            .await,
        "false"
    );
    client.finish().await;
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
async fn fragment_navigation_and_history_finish_without_a_new_document() {
    let url = format!("{}/one", fixture().await);
    let mut client = Client::start().await;
    client.text("open_url", json!({"url":url})).await;
    client
        .text(
            "execute_js",
            json!({"expression":"window.fixtureMarker = 928"}),
        )
        .await;
    let fragment = format!("{url}#submit");
    for (tool, args, expected) in [
        ("open_url", json!({"url":fragment}), &fragment),
        ("back", json!({}), &url),
        ("forward", json!({}), &fragment),
    ] {
        let response = timeout(Duration::from_secs(15), client.text(tool, args))
            .await
            .unwrap_or_else(|_| panic!("no completion for {tool} to {expected}"));
        let tab: Value = serde_json::from_str(&response).unwrap();
        assert_eq!(tab["loading"], false, "{tool}: {tab}");
        assert_eq!(tab["url"], *expected, "{tool}: {tab}");
        assert_eq!(
            client
                .text("execute_js", json!({"expression":"window.fixtureMarker"}))
                .await,
            "928"
        );
    }
    client.finish().await;
}

#[tokio::test]
async fn request_policy_is_enforced_on_the_first_navigation() {
    use axum::http::HeaderMap;
    use bun_browser::profile::Profile;
    use bun_core::settings::Settings;
    use std::sync::{Arc, Mutex};
    let seen = Arc::new(Mutex::new(Vec::new()));
    let requests = seen.clone();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = Router::new()
        .route(
            "/page",
            get(|| async {
                Html(
                    r#"<!doctype html><title>Policy</title>
            <script src="/ads/cbr.js"></script><script src="/bun-deny.js"></script>
            <script src="/bun-allow.js"></script><iframe src="/topad.html"></iframe>
            <iframe src="/article"></iframe><p>Ready</p>
            <script>
            Promise.allSettled([fetch('/offer?read'), fetch('/offer?submit',{method:'POST'})])
              .then(()=>document.querySelector('p').id='loaded');
            </script>"#,
                )
            }),
        )
        .route(
            "/article",
            get(|| async {
                Html(
                    r#"<!doctype html><script src="/bun-deny.js?frame"></script>
            <script src="/frame-allow.js"></script>"#,
                )
            }),
        )
        .fallback(axum::routing::any(
            move |uri: axum::http::Uri, headers: HeaderMap| {
                let requests = requests.clone();
                async move {
                    requests.lock().unwrap().push((uri.to_string(), headers));
                    let mime = if uri.path().ends_with(".html") {
                        "text/html"
                    } else {
                        "text/javascript"
                    };
                    ([("content-type", mime)], "window.fromServer = true;")
                }
            },
        ));
    tokio::spawn(async move { axum::serve(listener, server).await.unwrap() });
    let dir = tempfile::tempdir().unwrap();
    let db = Profile::open(dir.path()).unwrap();
    db.save_settings(&Settings {
        custom_filters: "/bun-deny.js$script\n/offer?$xhr,method=post".into(),
        send_dnt: true,
        ..Default::default()
    })
    .unwrap();
    let mut client = Client::with_profile(Some(dir.path())).await;
    client
        .text("open_url", json!({"url":format!("{base}/page")}))
        .await;
    client.text("wait_for", json!({"selector":"#loaded"})).await;
    client
        .text(
            "open_url",
            json!({"url":format!("{base}/topad.html?direct#content")}),
        )
        .await;
    client.finish().await;
    let requests = seen.lock().unwrap();
    assert!(
        !requests.iter().any(|(path, _)| path == "/ads/cbr.js"),
        "EasyList was not active when the first document loaded"
    );
    assert!(
        !requests
            .iter()
            .any(|(path, _)| path.starts_with("/bun-deny.js")),
        "blocked script reached origin"
    );
    assert!(
        !requests.iter().any(|(path, _)| path == "/topad.html"),
        "EasyList subdocument rule missed an advertising frame"
    );
    assert!(requests
        .iter()
        .any(|(path, _)| path == "/topad.html?direct"));
    assert!(requests.iter().any(|(path, _)| path == "/frame-allow.js"));
    assert!(requests.iter().any(|(path, _)| path == "/offer?read"));
    assert!(!requests.iter().any(|(path, _)| path == "/offer?submit"));
    let (_, headers) = requests
        .iter()
        .find(|(path, _)| path == "/bun-allow.js")
        .expect("allowed script was lost");
    assert_eq!(headers.get("DNT").unwrap(), "1");
    assert_eq!(headers.get("Sec-GPC").unwrap(), "1");
}

#[tokio::test]
async fn shield_hides_inline_and_late_ads_in_pages_and_frames() {
    // EasyList disables generic hiding on 127.0.0.1 and localhost.
    let listener = TcpListener::bind("127.0.0.2:0").await.unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let server = Router::new()
        .route("/", get(|| async { Html(
            r#"<!doctype html><meta http-equiv="Content-Security-Policy" content="style-src 'none'">
            <script>history.replaceState(null, '', '/feed')</script>
            <main>Article</main><div class="ad-slot">Banner</div><div id="ad_banner">Banner</div>
            <div class="ad-wrapper">Allowed</div><div data-ad-name="side">Sidebar</div>
            <ins class="adsbygoogle">AdSense</ins><ins class="adsbygoogle" data-ad-slot="123">Allowed slot</ins>
            <div id="yandex_rtb_R-A-1234-1">RTB</div><div id="adfox_12345">AdFox</div>
            <iframe src="/article"></iframe>"#
        )}))
        .route("/article", get(|| async { Html(
            r#"<!doctype html><p>Text</p><div class="ad-unit">Frame ad</div>"#
        )}));
    tokio::spawn(async move { axum::serve(listener, server).await.unwrap() });
    let dir = tempfile::tempdir().unwrap();
    bun_browser::profile::Profile::open(dir.path())
        .unwrap()
        .save_settings(&bun_core::settings::Settings {
            custom_filters:
                "127.0.0.2#@#.ad-wrapper\n127.0.0.2#@#ins.adsbygoogle[data-ad-slot]\n##.custom-slot"
                    .into(),
            ..Default::default()
        })
        .unwrap();
    let mut client = Client::with_profile(Some(dir.path())).await;
    client.text("open_url", json!({"url":url})).await;
    let visible = client
        .text("execute_js", json!({"expression":r#"(()=>{
            const late=document.createElement('div');
            late.className='ad-leaderboard'; late.textContent='Late'; document.body.append(late);
            const custom=document.createElement('div');
            custom.className='custom-slot'; custom.textContent='Custom'; document.body.append(custom);
            const frame=document.querySelector('iframe').contentDocument;
            return [...document.querySelectorAll('main,div,ins'), ...frame.querySelectorAll('p,div')]
                .filter(el=>el.getClientRects().length).map(el=>el.textContent).join(',');
        })()"#}))
        .await;
    client.finish().await;
    assert_eq!(visible, "Article,Allowed,Allowed slot,Text");
}

#[tokio::test]
#[cfg(windows)]
async fn shield_drops_ad_popups_and_keeps_regular_links() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (sent, mut reached) = tokio::sync::mpsc::channel(4);
    let server = Router::new()
        .route(
            "/",
            get(|| async {
                Html(
                    r#"<!doctype html><script>
                        window.open('/ad/window.php?slot=1');
                        window.open('/pop');
                    </script>
            <a id="link" href="/article" target="_blank">Article</a>"#,
                )
            }),
        )
        .fallback(get(move |uri: axum::http::Uri| {
            let sent = sent.clone();
            async move {
                if uri.path() != "/favicon.ico" {
                    let _ = sent.send(uri.path().to_owned()).await;
                }
                Html("<!doctype html><p>Article</p>")
            }
        }));
    tokio::spawn(async move { axum::serve(listener, server).await.unwrap() });
    let mut client = Client::start().await;
    let tab = client.tabs().await[0]["id"].clone();
    client
        .text("open_url", json!({"url":format!("{base}/")}))
        .await;
    client
        .text("click", json!({"tab_id":tab,"selector":"#link"}))
        .await;
    let destination = timeout(Duration::from_secs(10), reached.recv())
        .await
        .unwrap();
    let tabs = client.tabs().await;
    client.finish().await;
    assert_eq!(destination.as_deref(), Some("/article"));
    assert_eq!(tabs.len(), 2, "{tabs:?}");

    // Pausing Shield for the opener must also allow its automatic windows.
    let dir = tempfile::tempdir().unwrap();
    bun_browser::profile::Profile::open(dir.path())
        .unwrap()
        .save_settings(&bun_core::settings::Settings {
            disabled_sites: vec!["127.0.0.1".into()],
            ..Default::default()
        })
        .unwrap();
    let mut client = Client::with_profile(Some(dir.path())).await;
    client
        .text("open_url", json!({"url":format!("{base}/")}))
        .await;
    let destination = timeout(Duration::from_secs(10), reached.recv())
        .await
        .unwrap();
    client.finish().await;
    assert!(matches!(
        destination.as_deref(),
        Some("/ad/window.php" | "/pop")
    ));
}

#[tokio::test]
async fn third_party_frames_cannot_read_or_send_first_party_cookies() {
    check_frame_cookies(true).await;
}

#[tokio::test]
async fn third_party_cookie_fixture_is_visible_when_protection_is_off() {
    check_frame_cookies(false).await;
}

async fn check_frame_cookies(restrict: bool) {
    use axum::http::HeaderMap;
    use bun_browser::profile::Profile;
    use bun_core::settings::Settings;
    use std::sync::{Arc, Mutex};
    let origin = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = origin.local_addr().unwrap().port();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let record = seen.clone();
    let server=Router::new()
        .route("/set",get(||async{Html("<p>First party</p>")}))
        .route("/third",get(move ||async move {Html(format!(
            "<script>window.onmessage=e=>document.body.textContent='result:'+e.data;</script><iframe src='http://localhost:{port}/frame'></iframe>"
        ))}))
        .route("/frame",get(move |headers:HeaderMap|{
            let record=record.clone();
            async move {
                record.lock().unwrap().push(headers);
                Html("<script>parent.postMessage(document.cookie,'*')</script>")
            }
        }));
    tokio::spawn(async move { axum::serve(origin, server).await.unwrap() });
    let root = tempfile::tempdir().unwrap();
    Profile::open(root.path())
        .unwrap()
        .save_settings(&Settings {
            block_third_party_cookies: restrict,
            ..Default::default()
        })
        .unwrap();
    let mut client = Client::with_profile(Some(root.path())).await;
    client
        .text(
            "open_url",
            json!({"url":format!("http://localhost:{port}/set")}),
        )
        .await;
    // On HTTP localhost WebKitGTK rejects Secure cookies, whereas WebView2
    // requires Secure for SameSite=None. Check both first-party acceptance
    // and the unprotected cross-site control on each engine.
    let secure = if cfg!(windows) { " Secure;" } else { "" };
    let cookie = client
        .text(
            "execute_js",
            json!({"expression":format!(
                "(document.cookie='fixture=private; SameSite=None;{secure} Path=/',document.cookie)"
            )}),
        )
        .await;
    assert!(
        cookie.contains("fixture=private"),
        "first party: {cookie:?}"
    );
    client
        .text(
            "open_url",
            json!({"url":format!("http://127.0.0.1:{port}/third")}),
        )
        .await;
    client.text("wait_for", json!({"text":"result:"})).await;
    let response = client.text("get_text", json!({})).await;
    assert_eq!(
        response.contains("fixture=private"),
        !restrict,
        "unexpected third-party document.cookie with restriction={restrict}: {response}"
    );
    client.finish().await;
    let seen = seen.lock().unwrap();
    assert!(!seen.is_empty());
    for headers in seen.iter() {
        let cookie = headers.get("cookie").map(|h| h.to_str().unwrap());
        assert_eq!(
            cookie,
            (!restrict).then_some("fixture=private"),
            "unexpected iframe Cookie header with restriction={restrict}"
        );
    }
}

#[tokio::test]
async fn webview_does_not_fall_back_to_system_dns_in_strict_mode() {
    use bun_browser::profile::Profile;
    use bun_core::settings::{DohProvider, NetworkSettings, Settings};
    let dir = tempfile::tempdir().unwrap();
    let db = Profile::open(dir.path()).unwrap();
    let origin = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = origin.local_addr().unwrap().port();
    let resolver = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let doh_url = format!("https://{}/dns-query", resolver.local_addr().unwrap());
    db.save_settings(&Settings {
        network: NetworkSettings {
            doh_enabled: true,
            doh_strict: true,
            doh_provider: DohProvider::Custom,
            doh_url,
            ..Default::default()
        },
        ..Default::default()
    })
    .unwrap();
    let mut client = Client::with_profile(Some(dir.path())).await;
    let response = {
        let request = client.call(
            "open_url",
            json!({"url":format!("http://localhost:{port}/probe")}),
        );
        tokio::pin!(request);
        let mut attempted = false;
        let response = loop {
            tokio::select! {
                res = &mut request => break res,
                _ = origin.accept() => panic!("WebView bypassed strict DNS"),
                connection = resolver.accept() => {
                    drop(connection.unwrap());
                    attempted = true;
                }
            }
        };
        assert!(attempted, "the WebView never used the configured DoH route");
        response
    };
    assert_eq!(response["isError"], true, "{response}");
    client.finish().await;
}

#[tokio::test]
async fn webview_uses_local_socks_even_for_loopback_and_stops_on_failure() {
    use bun_browser::profile::Profile;
    use bun_core::settings::{NetworkSettings, Settings};
    use tokio::io::AsyncReadExt;
    // Never use an existing Tor service. This test owns both endpoints.
    let proxy = TcpListener::bind("127.0.0.1:9050")
        .await
        .expect("test needs free loopback port 9050");
    let origin = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = origin.local_addr().unwrap().port();
    let dir = tempfile::tempdir().unwrap();
    Profile::open(dir.path())
        .unwrap()
        .save_settings(&Settings {
            network: NetworkSettings {
                tor_enabled: true,
                ..Default::default()
            },
            ..Default::default()
        })
        .unwrap();
    let mut client = Client::with_profile(Some(dir.path())).await;
    let tunnel = move |mut socket: tokio::net::TcpStream| async move {
        assert_eq!(socket.read_u8().await.unwrap(), 5);
        let mut methods = vec![0; socket.read_u8().await.unwrap() as usize];
        socket.read_exact(&mut methods).await.unwrap();
        assert!(methods.contains(&0));
        socket.write_all(&[5, 0]).await.unwrap();
        let mut header = [0; 4];
        socket.read_exact(&mut header).await.unwrap();
        assert_eq!(header[..3], [5, 1, 0]);
        match header[3] {
            1 => assert_eq!(socket.read_u32().await.unwrap(), 0x7f000001),
            3 => {
                let mut host = vec![0; socket.read_u8().await.unwrap() as usize];
                socket.read_exact(&mut host).await.unwrap();
                assert_eq!(host, b"127.0.0.1");
            }
            other => panic!("unexpected SOCKS address type: {other}"),
        }
        assert_eq!(socket.read_u16().await.unwrap(), port);
        socket
            .write_all(&[5, 0, 0, 1, 127, 0, 0, 1, 0, 0])
            .await
            .unwrap();
        let mut request = String::new();
        let bytes = BufReader::new(&mut socket)
            .read_line(&mut request)
            .await
            .unwrap();
        if bytes == 0 {
            return false; // unused speculative connection
        }
        if request.starts_with("GET /favicon.ico ") {
            socket
                .write_all(
                    b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .await
                .unwrap();
            return false;
        }
        assert!(request.starts_with("GET /route "), "{request:?}");
        socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 12\r\nConnection: close\r\n\r\n<p>proxy</p>").await.unwrap();
        true
    };
    let server = async {
        let mut connections = tokio::task::JoinSet::new();
        loop {
            tokio::select! {
                incoming = proxy.accept() => {
                    connections.spawn(tunnel(incoming.unwrap().0));
                }
                Some(result) = connections.join_next(), if !connections.is_empty() => {
                    if result.unwrap(){break;}
                }
            }
        }
    };
    let url = format!("http://127.0.0.1:{port}/route");
    tokio::select! {
        _ = origin.accept() => panic!("WebView bypassed SOCKS"),
        result = timeout(Duration::from_secs(65), async {
            tokio::join!(server, client.text("open_url", json!({"url":url})))
        }) => { result.unwrap(); }
    };
    assert_eq!(client.text("get_text", json!({})).await.trim(), "proxy");
    drop(proxy);
    tokio::select! {
        _ = origin.accept() => panic!("direct fallback after SOCKS shutdown"),
        response = client.call("open_url",json!({"url":format!("{url}-offline")})) => {
            assert_eq!(response["isError"], true, "{response}");
        }
    }
    client.finish().await;
}

fn decode_screenshot(shot: &Value) {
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
}

#[tokio::test]
async fn http_sse_controls_a_live_page_and_returns_a_decodable_screenshot() {
    let temp = tempfile::tempdir().unwrap();
    let exe = std::env::var_os("BUN_TEST_BINARY")
        .unwrap_or_else(|| env!("CARGO_BIN_EXE_bun-browser").into());
    let mut app = Command::new(exe)
        .env_remove("BUN_TOR_DIR")
        .env("TEMP", temp.path())
        .env("TMP", temp.path())
        .env("TMPDIR", temp.path())
        .args(["--mcp", "http", "--port", "0"])
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut logs = BufReader::new(app.stderr.take().unwrap()).lines();
    let line = timeout(Duration::from_secs(60), logs.next_line())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let endpoint = line.strip_prefix("MCP ").expect("MCP server address");
    assert!(endpoint.starts_with("http://127.0.0.1:") && endpoint.ends_with("/mcp"));
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(90))
        .build()
        .unwrap();
    let post = client
        .post(endpoint)
        .header("Accept", "application/json, text/event-stream");
    let init = post
        .try_clone()
        .unwrap()
        .json(&json!({
            "jsonrpc":"2.0","id":1,"method":"initialize","params":{
                "protocolVersion":"2025-06-18","capabilities":{},
                "clientInfo":{"name":"bun-http-test","version":"1"}
            }
        }))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    let post = post
        .header("Mcp-Session-Id", init.headers()["mcp-session-id"].clone())
        .header("MCP-Protocol-Version", "2025-06-18");
    assert!(init.text().await.unwrap().contains("bun-browser"));
    let ready = post
        .try_clone()
        .unwrap()
        .json(&json!({
            "jsonrpc":"2.0","method":"notifications/initialized"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(ready.status(), reqwest::StatusCode::ACCEPTED);
    let base = fixture().await;
    for (id, name, args) in [
        (2, "open_url", json!({"url":format!("{base}/one")})),
        (3, "get_text", json!({"selector":"h1"})),
        (4, "screenshot", json!({})),
    ] {
        let response = post
            .try_clone()
            .unwrap()
            .json(&json!({
                "jsonrpc":"2.0","id":id,"method":"tools/call",
                "params":{"name":name,"arguments":args}
            }))
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap();
        assert!(response.headers()["content-type"]
            .to_str()
            .unwrap()
            .starts_with("text/event-stream"));
        let stream = response.text().await.unwrap();
        let event = stream
            .lines()
            .filter_map(|line| line.strip_prefix("data:"))
            .filter_map(|data| serde_json::from_str::<Value>(data).ok())
            .find(|msg| msg["id"] == id)
            .expect("SSE reply with the matching request ID");
        let result = &event["result"];
        assert!(
            result["content"].is_array() && result["isError"] != true,
            "{name}: {event}"
        );
        if name == "get_text" {
            assert_eq!(result["content"][0]["text"], "Привет, Bun");
        } else if name == "screenshot" {
            decode_screenshot(result);
        }
    }
    app.kill().await.unwrap();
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
    decode_screenshot(&client.call("screenshot", json!({})).await);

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
    let invalid = client.call("wait_for", json!({"selector":"["})).await;
    assert_eq!(invalid["isError"], true);
    assert!(
        invalid["content"][0]["text"]
            .as_str()
            .unwrap()
            .starts_with("JavaScript:"),
        "{invalid}"
    );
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
        .text(
            "execute_js",
            json!({"expression":"(localStorage.setItem('test','shared'), document.cookie='fixture=shared; Path=/')"}),
        )
        .await;
    client
        .text("new_tab", json!({"url":format!("{base}/one")}))
        .await;
    let tabs = client.tabs().await;
    assert_eq!(tabs.len(), 2);
    assert_eq!(tabs[1]["active"], true);
    assert!(client
        .text("execute_js", json!({"expression":"document.cookie"}))
        .await
        .contains("fixture=shared"));
    assert_eq!(
        client
            .text(
                "execute_js",
                json!({"expression":"localStorage.getItem('test')"})
            )
            .await,
        "shared"
    );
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
    let unused = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let unreachable = format!("http://{}/closed", unused.local_addr().unwrap());
    drop(unused);
    let failed = client.call("open_url", json!({"url":unreachable})).await;
    assert_eq!(
        failed["isError"], true,
        "failed native navigation: {failed}"
    );
    client.finish().await;
}
