//! Drive the real Dioxus controls in an isolated test process. No production
//! IPC channel can inspect browser chrome. Only state and behavior are checked.
use super::*;
use bun_core::settings::{SearchEngine, SurfaceStyle};
use std::process::Command;

const ROOT: &str = "BUN_TEST_CHROME_ROOT";

#[test]
fn desktop_controls_change_a_real_profile() {
    // Tao owns the process once the event loop starts.
    let Some(path) = std::env::var_os(ROOT) else {
        let dir = tempfile::tempdir().unwrap();
        let status = Command::new(std::env::current_exe().unwrap())
            .env(ROOT, dir.path())
            .args([
                "--exact",
                "ui::controls_test::desktop_controls_change_a_real_profile",
                "--nocapture",
            ])
            .status()
            .unwrap();
        assert!(status.success(), "desktop test exited with {status}");
        let db = Profile::open(dir.path()).unwrap();
        assert_eq!(db.get::<bool>("controls_verified").unwrap(), Some(true));
        assert_eq!(
            db.settings().unwrap().search_engine,
            SearchEngine::DuckDuckGo
        );
        assert_eq!(
            db.settings().unwrap().ui.surface_style,
            SurfaceStyle::Pastel
        );
        assert_eq!(db.settings().unwrap().ui.sidebar_side, SidebarSide::Right);
        assert_eq!(db.bookmarks().unwrap().items.len(), 1);
        assert!(db.bookmarks().unwrap().items[0]
            .icon
            .as_deref()
            .is_some_and(|s| s.starts_with("data:image/png;base64,iVBOR")));
        assert_eq!(db.history(5).unwrap().len(), 2);
        assert_eq!(db.session().unwrap().unwrap().windows.len(), 2);
        let extensions = db.get::<serde_json::Value>("extensions").unwrap().unwrap();
        assert_eq!(extensions[0]["storage"]["count"], 2);
        return;
    };
    std::panic::set_hook(Box::new(|err| {
        eprintln!("{err}");
        std::process::exit(1);
    }));
    // The full flow creates several WebKit processes, imports an encrypted
    // snapshot and opens two windows. Keep the individual control deadlines.
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(300));
        eprintln!(
            "desktop controls stopped responding at {}",
            *STEP.lock().unwrap()
        );
        std::process::exit(2);
    });
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let _guard = runtime.enter();
    let profile = Profile::open(Path::new(&path)).unwrap();
    profile
        .save_settings(&Settings {
            language: "en".into(),
            ..Default::default()
        })
        .unwrap();
    let service = runtime.block_on(LocalService::start(&profile)).unwrap();
    launch(profile, service, None, None, None).unwrap();
}

pub(super) fn test_loop(cfg: Config) -> Config {
    use dioxus_desktop::tao::event_loop::EventLoopBuilder;
    #[cfg(target_os = "linux")]
    use dioxus_desktop::tao::platform::unix::EventLoopBuilderExtUnix;
    #[cfg(windows)]
    use dioxus_desktop::tao::platform::windows::EventLoopBuilderExtWindows;
    cfg.with_event_loop(
        EventLoopBuilder::with_user_event()
            .with_any_thread(true)
            .build(),
    )
}

static STEP: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

async fn until(window: &DesktopContext, predicate: &str) {
    *STEP.lock().unwrap() = predicate.into();
    let script=format!("(()=>{{const q=s=>document.querySelector(s),all=s=>[...document.querySelectorAll(s)]; return !!({predicate})}})()");
    let result = tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            let (send, mut recv) = tokio::sync::mpsc::channel(1);
            window
                .webview
                .evaluate_script_with_callback(&script, move |v| {
                    let _ = send.try_send(v == "true");
                })
                .unwrap();
            if recv.recv().await.unwrap_or(false) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
    })
    .await;
    assert!(result.is_ok(), "control condition failed: {predicate}");
}

async fn evaluate(state: Signal<State>, expression: &str) -> serde_json::Value {
    let (sender, receiver) = tokio::sync::oneshot::channel();
    state
        .read()
        .tabs
        .active_page()
        .unwrap()
        .evaluate(expression, sender);
    let bun_automation::Output::Json(result) = receiver.await.unwrap().unwrap() else {
        panic!("expected a JSON response")
    };
    result
}

async fn click(window: &DesktopContext, selector: &str) {
    let element = format!("q({})", serde_json::json!(selector));
    until(window,&format!("{element} && !{element}.disabled && !{element}.closest('[inert]') && ({element}.click(),true)")).await;
}

async fn extension_popup(mut state: Signal<State>, window: &DesktopContext) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("manifest.json"),r#"{"manifest_version":3,"name":"Counter","version":"1","action":{"default_popup":"popup.html"},"content_scripts":[{"matches":["http://127.0.0.1/*"],"js":["page.js"]}]}"#).unwrap();
    std::fs::write(
        root.join("popup.html"),
        r#"<!doctype html><body><script src="panel.js"></script></body>"#,
    )
    .unwrap();
    std::fs::write(
        root.join("page.js"),
        "document.body.dataset.extension='local'",
    )
    .unwrap();
    std::fs::write(
        root.join("panel.js"),
        r#"
        chrome.storage.local.get({count:0}).then(({count})=>{
            if(chrome.runtime.getManifest().name!=='Counter')return;
            chrome.storage.local.set({count:count+1});
            window.resizeTo(320+count, 200);
        });
    "#,
    )
    .unwrap();
    {
        let mut ui = state.write();
        ui.extensions
            .push(extensions::Extension::read(root).unwrap());
        ui.save_extensions();
    }
    // Drop the package directory. The dedicated popup must load its assets
    // from the installed copy and have working storage on the second open.
    drop(dir);
    for width in [320, 321] {
        click(window, ".ext-tool-btn[aria-label='Counter']").await;
        until(window, "q('.extension-panel')").await;
        tokio::time::timeout(Duration::from_secs(30), async {
            while state.read().popup.size != (width, 200) {
                tokio::time::sleep(Duration::from_millis(40)).await;
            }
        })
        .await
        .expect("extension script resized its popup");
        click(window, ".extension-panel button").await;
        until(window, "!q('.extension-panel')").await;
    }
}

pub(super) async fn exercise(mut state: Signal<State>) {
    let win = state.read().window.clone();
    click(&win, ".welcome-actions .primary").await;
    click(&win, ".new-tab").await;
    until(&win, "all('.tab').length===2").await;
    click(&win, ".tab.active .tab-close").await;
    until(&win, "all('.tab').length===1").await;
    click(&win, "button[aria-label='Menu']").await;
    click(&win, ".menu-item:nth-of-type(7)").await;
    click(&win, ".engine-card:nth-of-type(2)").await;
    until(&win, "q('.engine-card:nth-of-type(2).active')").await;
    for (index, section) in Section::ALL.iter().enumerate() {
        click(&win, &format!(".set-nav-item:nth-of-type({})", index + 1)).await;
        until(
            &win,
            &format!(
                "q('.set-title')?.textContent==={}",
                serde_json::json!(section.label())
            ),
        )
        .await;
        if *section == Section::Appearance {
            click(&win, ".finish-card:nth-of-type(3)").await;
            click(&win, ".layout-card:nth-of-type(3)").await;
            until(&win, "q('.shell.side-right') && q('.theme-seg')").await;
        }
        if *section == Section::Help {
            until(&win, "all('.help-chip').length===15").await;
            click(&win, ".help-chip:nth-of-type(13)").await;
            until(
                &win,
                "q('.help-card kbd') && !q('.help-card').textContent.includes('docs.')",
            )
            .await;
        }
    }
    click(&win, ".set-close").await;
    extension_popup(state, &win).await;
    click(&win, ".support-corner-btn").await;
    until(&win, "all('.support-qr').length===2").await;
    click(&win, ".tab.active .tab-close").await;
    until(&win, "all('.tab').length===1").await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let router = axum::Router::new().route(
        "/",
        axum::routing::get(|| async {
            axum::response::Html("<title>Fixture</title><link rel='icon' type='image/png' href='/site.png'><p>Bun bun</p>")
        }),
    ).route("/site.png",axum::routing::get(||async {
        ([("content-type","image/png")],include_bytes!("../../../../assets/bun-icon-256.png").as_slice())
    }));
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    until(&win,&format!("(q('.omni-input').value='{url}',q('.omni-input').dispatchEvent(new Event('input',{{bubbles:true}})))")).await;
    until(&win,&format!("q('.omni-input').value==='{url}' && (q('.omni-input').dispatchEvent(new KeyboardEvent('keydown',{{key:'Enter',code:'Enter',bubbles:true}})),true)")).await;
    until(
        &win,
        "q('.tab-title')?.textContent==='Fixture' && !q('.tab-glyph.spinning')",
    )
    .await;
    assert_eq!(
        evaluate(state, "document.body.dataset.extension").await,
        "local"
    );
    click(&win, "button[aria-label='Bookmark this page']").await;
    click(&win, ".bookmarks-corner-btn").await;
    until(
        &win,
        "q('.bm-tile .bm-icon img') && q('.bm-name').textContent==='Fixture'",
    )
    .await;
    click(&win, ".popup-layer").await;
    until(&win, "!q('.bm-panel')").await;
    state.write().shortcut(Shortcut::Find);
    until(&win,"q('.find-input') && (q('.find-input').value='Bun',q('.find-input').dispatchEvent(new Event('input',{bubbles:true})))").await;
    until(&win, "q('.find-count')?.textContent==='1/2'").await;
    click(&win, ".find-btn.text").await;
    until(&win, "q('.find-count')?.textContent==='1/1'").await;
    click(&win, ".find-btn:last-child").await;
    for (item, selector) in [
        (3, ".lib-row"),
        (4, ".library-grow"),
        (5, ".ext-head-actions"),
    ] {
        click(&win, "button[aria-label='Menu']").await;
        click(&win, &format!(".menu-item:nth-of-type({item})")).await;
        until(&win, &format!("q('{selector}')")).await;
        click(&win, ".library-window .panel-close").await;
    }
    until(&win, "!q('.library-window')").await;
    state.write().shortcut(Shortcut::NewWindow);
    tokio::time::timeout(Duration::from_secs(30), async {
        while state.read().desktop.session().windows.len() < 2 {
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
    })
    .await
    .expect("second window");
    // Verify the same encrypted archive and import path as Settings, without
    // native file pickers, a network service or a screenshot comparison.
    let desktop = state.read().desktop.clone();
    let origin = url.trim_end_matches('/');
    evaluate(
        state,
        "(localStorage.setItem('test','restored'), document.cookie='bun=private; Path=/',true)",
    )
    .await;
    *STEP.lock().unwrap() = "capture website data".into();
    let sites = desktop.pages.capture_sites().await.unwrap();
    assert_eq!(sites.local_storage[origin][0].1, "restored");
    assert!(sites.cookies.iter().any(|c| c.name == "bun"));
    let pass = "fixture password";
    let bytes = desktop
        .db
        .export_with_sites(&desktop.session(), true, Some(pass), &sites)
        .unwrap();
    assert_eq!(evaluate(state,"(localStorage.removeItem('test'),document.cookie='bun=; Max-Age=0; Path=/',[localStorage.getItem('test'),document.cookie])").await,serde_json::json!([null,""]));
    *STEP.lock().unwrap() = "restore snapshot".into();
    settings::apply_bundle(
        state,
        bytes,
        Some(pass.into()),
        crate::profile::ImportOptions::ALL,
    )
    .await
    .unwrap();
    assert!(state.read().tabs.active().suspended);
    assert!(desktop
        .pages
        .storage_script("https://example.net/")
        .is_none());
    // Preparing a script cannot consume the imported values. They must be
    // available until the target WebView acknowledges a successful write.
    let prepared = desktop.pages.storage_script(&url).unwrap();
    assert_eq!(desktop.pages.storage_script(&url), Some(prepared));
    let tab = state.read().tabs.active().id;
    state.read().act(Action::Activate(tab));
    tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            let ready = {
                let ui = state.read();
                !ui.tabs.active().suspended
                    && !ui.tabs.active().loading
                    && desktop.session().windows.len() == 2
            };
            if ready {
                break;
            }
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
    })
    .await
    .expect("restored both windows");
    let writing = || {
        desktop
            .pages
            .apply_storage(&url, state.read().tabs.active_page().unwrap())
    };
    tokio::time::timeout(Duration::from_secs(10), async {
        while desktop.pages.storage_script(&url).is_some() {
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
    })
    .await
    .expect("storage write acknowledged");
    assert_eq!(
        evaluate(state, "[localStorage.getItem('test'),document.cookie]").await,
        serde_json::json!(["restored", "bun=private"])
    );
    assert!(writing().is_none());
    let restore = |value: &str| {
        desktop.pages.restore_sites(crate::profile::SiteData {
            local_storage: [(origin.to_owned(), vec![("test".into(), value.into())])].into(),
            ..Default::default()
        })
    };
    restore("retry");
    evaluate(state, "(window.originalSet=Storage.prototype.setItem,Storage.prototype.setItem=()=>{throw Error('quota')},true)").await;
    let blocked = writing().unwrap();
    assert!(writing().is_none(), "two simultaneous writes to one origin");
    assert!(blocked.await.is_err());
    evaluate(state, "(Storage.prototype.setItem=window.originalSet,true)").await;
    let retry = writing().expect("failed write retained");
    restore("newer snapshot");
    retry.await.unwrap();
    assert_eq!(
        evaluate(state, "localStorage.getItem('test')").await,
        "retry"
    );
    writing()
        .expect("a stale acknowledgement removed the newer snapshot")
        .await
        .unwrap();
    assert_eq!(
        evaluate(state, "localStorage.getItem('test')").await,
        "newer snapshot"
    );
    assert!(writing().is_none());
    let ui = state.read();
    assert!(ui.error.is_empty(), "{}", ui.error);
    ui.desktop.db.put("controls_verified", &true).unwrap();
    ui.desktop.quit(&win);
}
