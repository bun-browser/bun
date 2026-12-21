#![cfg(all(
    feature = "mcp",
    target_arch = "x86_64",
    any(windows, target_os = "linux")
))]
use bun_automation::{channel, mcp, Action, Output};
use serde_json::{json, Value};
use std::{net::SocketAddr, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
};

async fn post(address: SocketAddr, host: &str, headers: &str, msg: Value) -> String {
    let mut socket = TcpStream::connect(address).await.unwrap();
    let body = msg.to_string();
    let request = format!(
        "POST /mcp HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\nAccept: application/json, text/event-stream\r\n\
         Content-Type: application/json\r\n{headers}Content-Length: {}\r\n\r\n{body}",body.len());
    socket.write_all(request.as_bytes()).await.unwrap();
    let mut response = String::new();
    tokio::time::timeout(Duration::from_secs(8), socket.read_to_string(&mut response))
        .await
        .unwrap()
        .unwrap();
    response
}

fn header<'a>(response: &'a str, name: &str) -> &'a str {
    response
        .lines()
        .find_map(|line| {
            let (key, value) = line.split_once(':')?;
            key.eq_ignore_ascii_case(name).then_some(value.trim())
        })
        .unwrap_or_else(|| panic!("missing header {name}: {response}"))
}

#[tokio::test]
async fn local_http_negotiates_sse_and_rejects_browser_origins_and_rebinding() {
    let (commands, mut inbox) = channel();
    let server = mcp::HttpServer::bind(0, commands).await.unwrap();
    let addr = server.address().unwrap();
    assert!(addr.ip().is_loopback());
    let host = addr.to_string();
    let running = tokio::spawn(server.run());
    let init = json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{
        "protocolVersion":"2025-06-18","capabilities":{},
        "clientInfo":{"name":"test","version":"1"}}});
    for (authority, headers) in [
        ("bad.example", ""),
        (&host, "Origin: https://bad.example\r\n"),
        (&host, "Origin: null\r\n"),
        (&host, "Sec-Fetch-Site: cross-site\r\n"),
    ] {
        let reply = post(addr, authority, headers, init.clone()).await;
        assert!(reply.starts_with("HTTP/1.1 403"), "{reply}");
    }
    let initialized = post(addr, &host, "", init).await;
    assert!(
        header(&initialized, "content-type").starts_with("text/event-stream"),
        "{initialized}"
    );
    assert!(initialized.contains("bun-browser"));
    let headers = format!(
        "Mcp-Session-Id: {}\r\nMCP-Protocol-Version: 2025-06-18\r\n",
        header(&initialized, "mcp-session-id")
    );
    let ready = post(
        addr,
        &host,
        &headers,
        json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
    )
    .await;
    assert!(ready.starts_with("HTTP/1.1 202"), "{ready}");
    let ui = tokio::spawn(async move {
        let req = inbox.recv().await.unwrap();
        assert!(matches!(req.action, Action::List));
        req.reply
            .send(Ok(Output::Json(json!([{"id":42}]))))
            .unwrap();
    });
    let response = post(
        addr,
        &host,
        &headers,
        json!({"jsonrpc":"2.0","id":2,"method":"tools/call",
        "params":{"name":"list_tabs","arguments":{}}}),
    )
    .await;
    assert!(
        response.contains("data:") && response.contains("42"),
        "{response}"
    );
    ui.await.unwrap();
    running.abort();
}
