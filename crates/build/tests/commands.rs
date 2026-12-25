use std::process::Command;

#[cfg(windows)]
#[test]
fn bench_checks_inputs_before_opening_a_browser() {
    let dir = tempfile::tempdir().unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_bun-build"))
        .args(["bench", "--work"])
        .arg(dir.path())
        .args(["--tests", "speedometer"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("--speedometer"));
    assert_eq!(dir.path().read_dir().unwrap().count(), 0);
}

#[cfg(windows)]
#[test]
fn minimized_benchmark_requires_a_browser() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("missing-browser.exe");
    let out = Command::new(env!("CARGO_BIN_EXE_bun-build"))
        .args(["bench", "--work"])
        .arg(dir.path())
        .args(["--tests", "minimized", "--bun"])
        .arg(&missing)
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("missing-browser.exe"));
}

#[cfg(windows)]
#[test]
fn portable_test_rejects_an_empty_directory() {
    let dir = tempfile::tempdir().unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_bun-build"))
        .args(["test-portable", "--artifacts"])
        .arg(dir.path())
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("one portable"));
}

#[test]
fn release_checks_the_workspace_tag_and_manifest() {
    let exe = env!("CARGO_BIN_EXE_bun-build");
    let version = env!("CARGO_PKG_VERSION");
    let print = Command::new(exe)
        .args(["version", "--print"])
        .output()
        .unwrap();
    assert!(print.status.success(), "{:?}", print.stderr);
    assert_eq!(String::from_utf8(print.stdout).unwrap().trim(), version);
    let check = |tag: &str| {
        Command::new(exe)
            .args(["version", "--tag", tag])
            .output()
            .unwrap()
    };
    let result = check(&format!("v{version}"));
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(!check("v0.0.0").status.success());
}

#[test]
fn published_release_requires_all_assets() {
    let temp = tempfile::tempdir().unwrap();
    let event = temp.path().join("event.json");
    let v = env!("CARGO_PKG_VERSION");
    let mut assets = vec![
        format!("Bun-{v}.exe"),
        format!("BunSetup-{v}.exe"),
        format!("BunSetup-{v}-linux-x86_64.run"),
        format!("bun_{v}_amd64.deb"),
        format!("bun-{v}-1.x86_64.rpm"),
        format!("Bun-{v}-x86_64.AppImage"),
        "SHA256SUMS".into(),
    ];
    let check = |files: &[String]| {
        let payload = serde_json::json!({"release":{
            "name":format!("Bun Browser {v}"), "tag_name":format!("v{v}"),
            "assets":files.iter().map(|name|serde_json::json!({"name":name})).collect::<Vec<_>>(),
        }});
        std::fs::write(&event, serde_json::to_vec(&payload).unwrap()).unwrap();
        Command::new(env!("CARGO_BIN_EXE_bun-build"))
            .args(["version", "--ci"])
            .env("GITHUB_REF_TYPE", "tag")
            .env("GITHUB_REF_NAME", format!("v{v}"))
            .env("GITHUB_EVENT_NAME", "release")
            .env("GITHUB_EVENT_PATH", &event)
            .output()
            .unwrap()
    };
    let valid = check(&assets);
    assert!(
        valid.status.success(),
        "{}",
        String::from_utf8_lossy(&valid.stderr)
    );
    assets.pop();
    let missing = check(&assets);
    assert!(!missing.status.success());
    assert!(String::from_utf8_lossy(&missing.stderr).contains("missing SHA256SUMS"));
}

#[test]
fn charts_reproduce_the_published_figures() {
    let dir = tempfile::tempdir().unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_bun-build"))
        .args(["charts", "--out"])
        .arg(dir.path())
        .status()
        .unwrap();
    assert!(result.success());
    for chart in [
        "memory-ten-sites.svg",
        "memory-one-tab.svg",
        "speedometer.svg",
    ] {
        assert_eq!(
            std::fs::read(dir.path().join(chart)).unwrap(),
            std::fs::read(format!("../../docs/assets/bench/{chart}")).unwrap()
        );
    }
}
