#![cfg(all(target_arch = "x86_64", any(windows, target_os = "linux")))]
use bun_browser::registration::Registration;

#[test]
fn handlers_pass_one_url_after_the_end_of_options() {
    let exe = r"C:\Program Files\Bun\browser.exe";
    let registration = Registration::new(exe).unwrap();
    assert_eq!(
        registration.windows_command(),
        r#""C:\Program Files\Bun\browser.exe" -- "%1""#
    );
    let desktop = Registration::new("/home/test/100% ready/$user/bun-browser")
        .unwrap()
        .linux_entry();
    assert!(desktop.contains("Exec=\"/home/test/100%% ready/\\\\$user/bun-browser\" -- %u\n"));
    assert!(desktop.contains("x-scheme-handler/http;x-scheme-handler/https;"));
    assert!(Registration::new("x\nExec=another").is_err());
    assert!(Registration::new("x\" --mcp http").is_err());
    let plist = Registration::mac_info();
    assert!(
        plist.contains("<key>CFBundleURLSchemes</key>") && plist.contains("<string>https</string>")
    );
}

#[test]
fn clients_use_the_supported_transports_and_local_address() {
    let claude: serde_json::Value =
        serde_json::from_str(include_str!("../../../configs/claude_desktop_config.json")).unwrap();
    let local: serde_json::Value =
        serde_json::from_str(include_str!("../../../configs/opencode.json")).unwrap();
    let http: serde_json::Value =
        serde_json::from_str(include_str!("../../../configs/opencode-http.json")).unwrap();
    let codex: toml::Value = toml::from_str(include_str!("../../../configs/codex.toml")).unwrap();
    let remote: toml::Value =
        toml::from_str(include_str!("../../../configs/codex-http.toml")).unwrap();
    let command = &claude["mcpServers"]["bun-browser"];
    assert_eq!(command["command"], "bun-browser");
    assert_eq!(command["args"], serde_json::json!(["--mcp", "stdio"]));
    assert_eq!(
        local["mcp"]["servers"]["bun-browser"]["command"],
        serde_json::json!(["bun-browser", "--mcp", "stdio"])
    );
    assert_eq!(
        codex["mcp_servers"]["bun-browser"]["command"].as_str(),
        Some("bun-browser")
    );
    assert_eq!(
        codex["mcp_servers"]["bun-browser"]["args"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s.as_str().unwrap())
            .collect::<Vec<_>>(),
        ["--mcp", "stdio"]
    );
    assert_eq!(
        http["mcp"]["servers"]["bun-browser"]["url"],
        "http://127.0.0.1:39847/mcp"
    );
    assert_eq!(
        remote["mcp_servers"]["bun-browser"]["url"].as_str(),
        Some("http://127.0.0.1:39847/mcp")
    );
}
