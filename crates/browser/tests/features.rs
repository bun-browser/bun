#![cfg(all(target_arch = "x86_64", any(windows, target_os = "linux")))]
use axum::{routing::get, Router};
use bun_browser::{
    download::{save, Control},
    profile::Profile,
    service::NativeClient,
    shield::Shield,
};
use bun_core::{
    library::HistoryEntry,
    session::{Session, SessionTab, SessionWindow},
    settings::Settings,
};
use tokio::sync::watch;

#[cfg(target_os = "linux")]
#[test]
fn newly_created_profiles_are_private_to_the_user() {
    use std::os::unix::fs::PermissionsExt;
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("profiles/default");
    let db = Profile::open(&root).unwrap();
    assert_eq!(root.metadata().unwrap().permissions().mode() & 0o077, 0);
    assert!(db.root.join("bun.sqlite3").is_file());
}

#[test]
fn applying_selected_key_parts_preserves_unselected_data() {
    use bun_browser::profile::{ImportOptions, TabImport};
    use bun_core::url::{DONATE_URL, NEWTAB_URL};
    let temp = tempfile::tempdir().unwrap();
    let db = Profile::open(temp.path()).unwrap();
    let session = |url: &str| Session {
        version: Session::VERSION,
        windows: vec![SessionWindow {
            tabs: vec![SessionTab {
                url: url.into(),
                title: String::new(),
            }],
            ..Default::default()
        }],
    };
    let original = session(NEWTAB_URL);
    db.save_session(&original).unwrap();
    let mut bookmarks = db.bookmarks().unwrap();
    bookmarks.add("https://example.org/", "Local", 0);
    db.save_bookmarks(&bookmarks).unwrap();
    let key = bun_transfer::export_key_with_bookmarks(
        &Settings {
            language: "ru".into(),
            ..Default::default()
        },
        &session(DONATE_URL),
        Some(br#"{"version":1,"items":[]}"#),
        "2",
        1,
    )
    .unwrap();
    let mut options = ImportOptions {
        settings: true,
        bookmarks: false,
        tabs: TabImport::Keep,
    };
    db.import_selected(&key, None, options).unwrap();
    assert_eq!(db.bookmarks().unwrap(), bookmarks);
    assert_eq!(db.settings().unwrap().language, "ru");
    assert_eq!(db.session().unwrap(), Some(original));
    options.settings = false;
    options.tabs = TabImport::Append;
    db.import_selected(&key, None, options).unwrap();
    let current = db.session().unwrap().unwrap();
    assert_eq!(current.windows[0].tabs.len(), 2);
    assert_eq!(current.windows[0].tabs[1].url, DONATE_URL);
    options.tabs = TabImport::Replace;
    options.bookmarks = true;
    db.import_selected(&key, None, options).unwrap();
    assert_eq!(db.session().unwrap().unwrap(), session(DONATE_URL));
    assert_eq!(db.bookmarks().unwrap().items.len(), 0);
}

#[test]
fn snapshot_restores_multiple_windows_and_checks_site_data_before_committing() {
    let temp = tempfile::tempdir().unwrap();
    let db = Profile::open(temp.path()).unwrap();
    let session = Session {
        version: Session::VERSION,
        windows: ["https://example.org/one", "https://example.net/two"]
            .map(|url| SessionWindow {
                tabs: vec![SessionTab {
                    url: url.into(),
                    title: url.into(),
                }],
                ..Default::default()
            })
            .into(),
    };
    let make = |json: &[u8]| {
        bun_transfer::export_snapshot(
            &serde_json::to_vec(&Settings {
                language: "ja".into(),
                ..Default::default()
            })
            .unwrap(),
            &serde_json::to_vec(&session).unwrap(),
            &[],
            &[bun_transfer::StorageFile {
                path: "Bun Library/local-storage.json".into(),
                bytes: json.to_vec(),
            }],
            Some("test passphrase"),
            "2",
            1,
        )
        .unwrap()
    };
    let malicious = make(br#"{"file:///":"bad"}"#);
    let original = db.settings().unwrap();
    assert!(db
        .import_bundle(&malicious, Some("test passphrase"))
        .is_err());
    assert_eq!(db.settings().unwrap(), original);
    assert!(db.session().unwrap().is_none());
    let archive = make(br#"{"https://example.org":[["color","blue"]]}"#);
    let (restored, sites) = db.import_bundle(&archive, Some("test passphrase")).unwrap();
    assert_eq!(restored, session);
    assert_eq!(db.session().unwrap(), Some(session));
    assert_eq!(sites.local_storage["https://example.org"][0].1, "blue");
    assert_eq!(db.settings().unwrap().language, "ja");
}

#[test]
fn import_is_atomic_and_restores_sqlite_library() {
    let temp = tempfile::tempdir().unwrap();
    let db = Profile::open(temp.path()).unwrap();
    let mut bookmarks = db.bookmarks().unwrap();
    bookmarks.add("https://example.org/", "Example", 11);
    db.save_bookmarks(&bookmarks).unwrap();
    db.visit(&HistoryEntry {
        title: "Visited".into(),
        url: "https://example.org/".into(),
        visited_at: 12,
    })
    .unwrap();
    let session = Session {
        version: Session::VERSION,
        windows: vec![Default::default()],
    };
    let key = db.export_bundle(&session, false, None).unwrap();
    let snapshot = db
        .export_bundle(&session, true, Some("local passphrase"))
        .unwrap();
    db.clear_history().unwrap();
    db.save_bookmarks(&Default::default()).unwrap();
    assert!(db.import_bundle(&snapshot, Some("wrong")).is_err());
    assert!(db.bookmarks().unwrap().items.is_empty());
    db.import_bundle(&key, None).unwrap();
    assert_eq!(db.bookmarks().unwrap(), bookmarks);
    assert!(db.history(5).unwrap().is_empty());
    db.import_bundle(&snapshot, Some("local passphrase"))
        .unwrap();
    assert_eq!(db.history(5).unwrap()[0].title, "Visited");
    let bad = bun_transfer::export_key_with_bookmarks(
        &Settings::default(),
        &session,
        Some(
            br#"{"version":1,"items":[{"id":99,"title":"bad","url":"file:///bad","createdAt":0}]}"#,
        ),
        "2",
        1,
    )
    .unwrap();
    assert!(db.import_bundle(&bad, None).is_err());
    assert_eq!(db.bookmarks().unwrap(), bookmarks);
    assert_eq!(db.history(5).unwrap().len(), 1);
}

#[tokio::test]
async fn download_respects_pause_cancel_and_existing_files() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sample.bin");
    let server = Router::new().route("/file", get(|| async { vec![7u8; 123456] }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/file", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, server).await.unwrap() });
    let (control, rx) = watch::channel(Control::Paused);
    let client = NativeClient::direct().unwrap();
    let mut copy = Box::pin(save(&client, &url, &path, rx.clone(), |_, _| {}));
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(100), &mut copy)
            .await
            .is_err()
    );
    assert!(!path.exists());
    control.send(Control::Running).unwrap();
    assert_eq!(copy.await.unwrap(), 123456);
    assert_eq!(std::fs::read(&path).unwrap(), vec![7; 123456]);
    std::fs::write(&path, "keep").unwrap();
    assert!(save(&client, &url, &path, rx.clone(), |_, _| {})
        .await
        .is_err());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "keep");
    control.send(Control::Cancelled).unwrap();
    let cancelled = dir.path().join("cancel.bin");
    assert!(save(&client, &url, &cancelled, rx, |_, _| {})
        .await
        .is_err());
    assert!(!cancelled.exists());
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn shield_filters_per_site_and_keeps_custom_rules_out_of_chrome() {
    let settings = Settings {
        custom_filters: "||tracker.test^$script\nexample.org##.banner".into(),
        disabled_sites: vec!["allowed.org".into()],
        ..Default::default()
    };
    let shield = Shield::new(&settings, &[]);
    let page = "https://example.org/";
    assert!(shield.blocks("https://tracker.test/a.js", page, "script"));
    assert!(!shield.blocks(
        "https://tracker.test/a.js",
        "https://allowed.org/",
        "script"
    ));
    assert!(!shield.blocks("https://tracker.test/a.js", page, "image"));
    assert!(shield.selectors(page).contains(&".banner".to_string()));
    assert!(shield.selectors("bun://newtab").is_empty());
    let script = "https://example.org/ads/cbr.js";
    assert!(shield.blocks(script, page, "script"));
    let allow = Shield::new(&settings, &["@@/ads/cbr.js$script"]);
    assert!(!allow.blocks(script, page, "script"));
    let disabled = Shield::new(
        &Settings {
            disabled_lists: vec!["easylist.txt".into()],
            ..settings
        },
        &[],
    );
    assert!(!disabled.blocks(script, page, "script"));
}
