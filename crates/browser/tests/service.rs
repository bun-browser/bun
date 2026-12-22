#![cfg(all(target_arch = "x86_64", any(windows, target_os = "linux")))]
use bun_browser::{
    profile::Profile,
    service::{LocalService, NativeClient},
};
use bun_core::{
    library::{Bookmarks, HistoryEntry},
    settings::Settings,
};
use reqwest::{header, StatusCode};
use serde_json::Value;
use tokio::task::JoinSet;

#[test]
fn sqlite_imports_a_legacy_profile_once_and_persists_edits() -> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let mut bookmarks = Bookmarks::default();
    bookmarks.add("https://example.org/", "First", 1);
    bookmarks.save(&root.join("bookmarks.json"))?;
    std::fs::write(
        root.join("settings.json"),
        r##"{"language":"ru","ui":{"sidebarWidth":900,"accentColor":"#ABC"}}"##,
    )?;
    std::fs::write(
        root.join("history.jsonl"),
        concat!(
            "{\"url\":\"https://example.org/\",\"title\":\"Old\",\"visitedAt\":10}\n",
            "{\"url\":\"file:///private.txt\",\"title\":\"Not a page\",\"visitedAt\":11}\n",
            "truncated"
        ),
    )?;
    let db = Profile::open(root)?;
    let settings = db.settings()?;
    assert_eq!(settings.language, "ru");
    assert_eq!(settings.ui.sidebar_width, 480);
    assert_eq!(settings.ui.accent_color, "#aabbcc");
    assert_eq!(db.bookmarks()?, bookmarks);
    assert_eq!(db.history(100)?.len(), 1);
    let visit = HistoryEntry {
        url: "https://example.org/a".into(),
        title: "Тест".into(),
        visited_at: 12,
    };
    db.visit(&visit)?;
    assert_eq!(db.history(1)?.as_slice(), std::slice::from_ref(&visit));
    db.delete_visit(&visit)?;
    db.save_settings(&Settings {
        language: "ja".into(),
        ..settings
    })?;
    bookmarks.rename(1, "New");
    db.save_bookmarks(&bookmarks)?;
    drop(db);
    let reopened = Profile::open(root)?;
    assert_eq!(reopened.settings()?.language, "ja");
    assert_eq!(reopened.bookmarks()?, bookmarks);
    assert_eq!(reopened.history(100)?[0].title, "Old");
    reopened.clear_history()?;
    assert!(reopened.history(1)?.is_empty());
    assert!(root.join("bookmarks.json").exists());
    assert!(root.join("bun.sqlite3").is_file());
    let empty = Profile::open(&root.join("other"))?;
    assert!(empty.bookmarks()?.items.is_empty());
    assert!(!empty.settings()?.network.doh_enabled);
    Ok(())
}

#[tokio::test]
async fn worker_counter_is_local_atomic_and_durable() -> anyhow::Result<()> {
    let root = tempfile::tempdir()?;
    let db = Profile::open(root.path())?;
    let server = LocalService::start(&db).await?;
    let base = server.origin();
    assert!(base.starts_with("http://127.0.0.1:"));
    let client = reqwest::Client::builder().no_proxy().build()?;
    let read = format!("{base}/api/visits");
    let write = format!("{base}/api/hit");
    assert_eq!(
        client.get(&read).send().await?.json::<Value>().await?["visits"],
        0
    );
    assert_eq!(
        client.get(&write).send().await?.status(),
        StatusCode::METHOD_NOT_ALLOWED
    );
    for request in [
        client.post(&write),
        client
            .post(&write)
            .header(header::ORIGIN, "https://other.invalid"),
        client.get(&read).header(header::HOST, "other.invalid"),
        client.get(&read).header("Sec-Fetch-Site", "cross-site"),
    ] {
        assert_eq!(request.send().await?.status(), StatusCode::FORBIDDEN);
    }
    let mut tasks = JoinSet::new();
    for _ in 0..16 {
        let hit = client.post(&write).header(header::ORIGIN, base);
        tasks.spawn(async move { hit.send().await?.error_for_status()?.json::<Value>().await });
    }
    let mut results = Vec::new();
    while let Some(done) = tasks.join_next().await {
        results.push(done??["visits"].as_u64().unwrap());
    }
    results.sort_unstable();
    assert_eq!(results, (1..=16).collect::<Vec<_>>());
    let head = client.head(&read).send().await?;
    assert_eq!(head.headers()[header::CACHE_CONTROL], "no-store");
    assert!(head.bytes().await?.is_empty());
    drop(server);
    drop(db);
    let restarted = LocalService::start(&Profile::open(root.path())?).await?;
    let native = NativeClient::direct()?;
    let base = restarted.origin();
    let count = native.fetch(&format!("{base}/api/visits"), 1024).await?;
    assert_eq!(serde_json::from_slice::<Value>(&count)?["visits"], 16);
    let security = format!("{base}/.well-known/security.txt");
    assert!(String::from_utf8(native.fetch(&security, 4096).await?)?
        .contains("Contact: https://github.com/bun-browser/bun/"));
    assert!(native.fetch(&security, 8).await.is_err());
    assert!(native.fetch("file:///private.txt", 4096).await.is_err());
    assert!(native
        .fetch(&format!("{base}/bun.sqlite3"), 4096)
        .await
        .is_err());
    assert!(native
        .fetch(&format!("{base}/assets/bun-icon.png"), 65536)
        .await?
        .starts_with(b"\x89PNG"));
    Ok(())
}
