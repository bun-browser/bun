#![cfg(all(
    feature = "mcp",
    target_arch = "x86_64",
    any(windows, target_os = "linux")
))]
use bun_automation::{channel, mcp, Action, Output};
use serde_json::{json, Value};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

#[tokio::test]
async fn desktop_client_discovers_tools_and_receives_ui_results() {
    let (client, server) = tokio::io::duplex(128 * 1024);
    let (tx, mut requests) = channel();
    let running = tokio::spawn(mcp::serve_io(tx, tokio::io::split(server)));
    let (reader, mut writer) = tokio::io::split(client);
    let mut lines = BufReader::new(reader).lines();
    let requests_to_send = [
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{
            "protocolVersion":"2025-06-18","capabilities":{},
            "clientInfo":{"name":"desktop-test","version":"1"}}}),
        json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
        json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
        json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{
            "name":"open_url","arguments":{"url":"file:///private.txt"}}}),
        json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{
            "name":"open_url","arguments":{"tab_id":3,"url":"https://example.test/a"}}}),
        json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":{
            "name":"get_text","arguments":{"tab_id":11}}}),
    ];
    let ui = tokio::spawn(async move {
        let open = requests.recv().await.unwrap();
        assert_eq!(open.tab, Some(3));
        assert!(matches!(open.action, Action::Open(ref url) if url == "https://example.test/a"));
        open.reply.send(Ok(Output::Json(json!({"id":3})))).unwrap();
        let missing = requests.recv().await.unwrap();
        assert_eq!(missing.tab, Some(11));
        missing
            .reply
            .send(Err(anyhow::anyhow!("unknown tab")))
            .unwrap();
    });
    for msg in requests_to_send {
        writer
            .write_all(format!("{msg}\n").as_bytes())
            .await
            .unwrap();
        let Some(id) = msg["id"].as_u64() else {
            continue;
        };
        let line = tokio::time::timeout(Duration::from_secs(8), lines.next_line())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        let resp: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(resp["id"], id);
        assert!(resp.get("error").is_none(), "{resp}");
        let result = &resp["result"];
        match id {
            1 => assert!(result["capabilities"]["tools"].is_object(), "{result}"),
            2 => {
                let tools = result["tools"].as_array().unwrap();
                for name in [
                    "list_tabs",
                    "open_url",
                    "get_text",
                    "get_html",
                    "screenshot",
                    "execute_js",
                    "new_tab",
                    "select_tab",
                    "close_tab",
                    "back",
                    "forward",
                    "reload",
                    "stop",
                    "inspect",
                    "click",
                    "fill",
                    "scroll",
                    "wait_for",
                ] {
                    let tool = tools
                        .iter()
                        .find(|t| t["name"] == name)
                        .unwrap_or_else(|| panic!("missing: {name}"));
                    assert_eq!(tool["inputSchema"]["type"], "object");
                }
            }
            3 | 5 => assert_eq!(result["isError"], true, "{result}"),
            4 => assert_eq!(result["content"][0]["text"], r#"{"id":3}"#),
            _ => unreachable!(),
        }
    }
    ui.await.unwrap();
    drop(writer);
    drop(lines);
    tokio::time::timeout(Duration::from_secs(5), running)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
}
