//! Drive the real Dioxus controls in an isolated test process. No production
//! IPC channel can inspect browser chrome. Only state and behavior are checked.
use super::*;
use bun_core::settings::{SearchEngine, SurfaceStyle};
use std::process::Command;

const ROOT: &str = "BUN_TEST_CHROME_ROOT";
const RESUMED: &str = "BUN_TEST_CHROME_RESUMED";
const FIXTURE: &str = "BUN_TEST_CHROME_URL";
const MASTER: &str = "isolated fixture master";

pub(super) fn restart_command() -> Command {
    let mut command = Command::new(std::env::current_exe().unwrap());
    command.env(RESUMED, "1").args([
        "--exact",
        "ui::controls_test::desktop_controls_change_a_real_profile",
        "--nocapture",
    ]);
    command
}

#[test]
fn desktop_controls_change_a_real_profile() {
    // Tao owns the process once the event loop starts.
    let Some(path) = std::env::var_os(ROOT) else {
        let dir = tempfile::tempdir().unwrap();
        // Keep the same loopback origin available across a real restart.
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let status = Command::new(std::env::current_exe().unwrap())
            .env(ROOT, dir.path())
            .env("TMP", dir.path())
            .env("TEMP", dir.path())
            .env("TMPDIR", dir.path())
            .env_remove(RESUMED)
            .env(FIXTURE, runtime.block_on(serve_fixture()))
            .args([
                "--exact",
                "ui::controls_test::desktop_controls_change_a_real_profile",
                "--nocapture",
            ])
            .status()
            .unwrap();
        assert!(status.success(), "desktop test exited with {status}");
        assert!(
            !dir.path()
                .read_dir()
                .unwrap()
                .flatten()
                .any(|e| e.file_name().to_string_lossy().starts_with("bun-private-")),
            "a disposable profile survived browser shutdown"
        );
        let db = Profile::open(dir.path()).unwrap();
        assert_eq!(db.get::<bool>("controls_verified").unwrap(), Some(true));
        assert!(!db.keep_on_exit().unwrap().cookies);
        assert!(!db.keep_on_exit().unwrap().passwords);
        let vault = crate::vault::Vault::new(dir.path());
        vault.unlock_at(MASTER, false, vault.generation()).unwrap();
        assert!(vault.list(0).unwrap().is_empty());
        #[cfg(windows)]
        assert!(!dir
            .path()
            .join("web/EBWebView/Default/Network/Cookies")
            .exists());
        assert_ne!(
            db.get::<u32>("before_restart").unwrap().unwrap(),
            db.get::<u32>("after_restart").unwrap().unwrap()
        );
        assert_ne!(
            db.get::<u32>("after_restart").unwrap().unwrap(),
            db.get::<u32>("after_export").unwrap().unwrap()
        );
        let exported = bun_transfer::read_snapshot(
            &std::fs::read(dir.path().join("snapshot.bun")).unwrap(),
            Some("second password"),
        )
        .unwrap();
        assert_eq!(exported.session.windows.len(), 2);
        assert!(exported
            .cookies
            .iter()
            .any(|c| c.name == "bun" && c.value == "private"));
        assert!(exported
            .storage
            .iter()
            .any(|file| file.path == bun_transfer::LOCAL_STORAGE
                && std::str::from_utf8(&file.bytes)
                    .unwrap()
                    .contains("restored")));
        assert!(db
            .get::<Option<settings::TransferNotice>>("transfer_notice")
            .unwrap()
            .flatten()
            .is_none());
        assert!(db.get::<Vec<u8>>("resume_transfer").unwrap().is_none());
        assert_eq!(
            db.settings().unwrap().search_engine,
            SearchEngine::DuckDuckGo
        );
        assert_eq!(
            db.settings().unwrap().ui.surface_style,
            SurfaceStyle::Pastel
        );
        assert_eq!(db.settings().unwrap().ui.sidebar_side, SidebarSide::Right);
        let marks = db.bookmarks().unwrap();
        assert_eq!(
            marks
                .display_order()
                .map(|m| m.title.as_str())
                .collect::<Vec<_>>(),
            ["Fixture", "Two", "One", "Three"]
        );
        assert!(marks
            .display_order()
            .next()
            .unwrap()
            .icon
            .as_deref()
            .is_some_and(|s| s.starts_with("data:image/png;base64,iVBOR")));
        // Includes one reload after discarding an empty, inactive page.
        assert_eq!(db.history(100).unwrap().len(), 5);
        assert_eq!(db.session().unwrap().unwrap().windows.len(), 2);
        assert_eq!(stored_counter(&db), 2);
        let backups = dir
            .path()
            .join("backups")
            .read_dir()
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert_eq!(backups.len(), 1);
        let previous = bun_transfer::read_snapshot(
            &std::fs::read(backups[0].path()).unwrap(),
            Some("recovery password"),
        )
        .unwrap();
        assert_ne!(
            previous.settings.downloads_ask,
            db.settings().unwrap().downloads_ask
        );
        assert_eq!(previous.session.windows.len(), 2);
        assert!(previous.cookies.iter().all(|cookie| cookie.name != "bun"));
        return;
    };
    std::panic::set_hook(Box::new(|err| {
        eprintln!("{err}");
        std::process::exit(1);
    }));
    // Each restarted desktop has its own watchdog. The previous process
    // waits for its successor after the event loop has already stopped.
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(if cfg!(target_os = "linux") {
            600
        } else {
            300
        }));
        if RESTARTED.load(std::sync::atomic::Ordering::Acquire) {
            return;
        }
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
    if std::env::var_os(RESUMED).is_none() {
        profile
            .save_settings(&Settings {
                language: "en".into(),
                ..Default::default()
            })
            .unwrap();
    }
    let service = runtime.block_on(LocalService::start(&profile)).unwrap();
    launch(
        profile,
        service,
        None,
        None,
        None,
        std::env::var_os(RESUMED).is_some(),
    )
    .unwrap();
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
pub(super) static RESTARTED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

async fn until(window: &DesktopContext, predicate: &str) {
    wait_control(window, predicate, Duration::from_secs(30)).await;
}

async fn wait_control(window: &DesktopContext, predicate: &str, limit: Duration) {
    *STEP.lock().unwrap() = predicate.into();
    let script=format!("(()=>{{const q=s=>document.querySelector(s),all=s=>[...document.querySelectorAll(s)]; return !!({predicate})}})()");
    let result = tokio::time::timeout(limit, async {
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

// Only write the system clipboard when running under a disposable X server.
#[cfg(target_os = "linux")]
fn isolated_clipboard() -> Option<gtk::Clipboard> {
    (std::env::var("BUN_TEST_ISOLATED_CLIPBOARD").as_deref() == Ok("1"))
        .then(|| gtk::Clipboard::get(&gtk::gdk::SELECTION_CLIPBOARD))
}

async fn key(window: &DesktopContext, key: &str, expected_focus: &str) {
    until(window, &format!("(document.activeElement.dispatchEvent(new KeyboardEvent('keydown',{{key:'{key}',code:'{key}',bubbles:true,cancelable:true}})),true)")).await;
    until(
        window,
        &format!("document.activeElement.matches('{expected_focus}')"),
    )
    .await;
}

fn stored_counter(db: &Profile) -> serde_json::Value {
    let installed = db
        .get::<Vec<extensions::Extension>>("extensions")
        .unwrap()
        .unwrap();
    installed[0]
        .storage_request(db, crate::engine::StorageOp::Get)
        .unwrap()["count"]
        .clone()
}

async fn extension_popup(mut state: Signal<State>, window: &DesktopContext) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("manifest.json"),r#"{"manifest_version":3,"name":"__MSG_title__","default_locale":"en","version":"1","permissions":["storage"],"action":{"default_popup":"popup.html"},"background":{"service_worker":"background.js"},"content_scripts":[{"matches":["http://127.0.0.1/*"],"js":["page.js"]}]}"#).unwrap();
    std::fs::create_dir_all(root.join("_locales/en")).unwrap();
    std::fs::write(
        root.join("_locales/en/messages.json"),
        r#"{"title":{"message":"Counter"}}"#,
    )
    .unwrap();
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
        root.join("background.js"),
        r#"
        var backgroundCounter=0;
        chrome.runtime.onMessage.addListener(async message=>{
            const {nested}=await chrome.storage.local.get("nested");
            return {flag:nested.flag, text:message.text, index:++backgroundCounter};
        });
    "#,
    )
    .unwrap();
    std::fs::write(
        root.join("panel.js"),
        r#"
        chrome.storage.local.get({count:0}).then(async ({count})=>{
            if(chrome.runtime.getManifest().name!=='Counter')return;
            if(chrome.i18n.getMessage('title')!=='Counter' || chrome.i18n.getUILanguage()!=='en')return;
            const [tab]=await chrome.tabs.query({active:true});
            if(!tab.active || !tab.id || 'url' in tab || 'title' in tab)return;
            const local=chrome.storage.local;
            await local.set({nested:{flag:1},discard:true});
            const copy=await local.get('nested');
            copy.nested.flag=9;
            await local.remove('discard');
            const check=await new Promise(resolve=>local.get(null,resolve));
            if(check.nested.flag!==1 || 'discard' in check){
                window.resizeTo(190,100);return;
            }
            const send=chrome.runtime.sendMessage;
            if(!send){window.resizeTo(191,100);return;}
            const one=await send({text:'hello'});
            const two=await new Promise(resolve=>send({text:'again'},resolve));
            if(one?.flag!==1 || one.text!=='hello' || one.index!==1 ||
              two?.index!==2 || two.text!=='again' || 'backgroundCounter' in window){
                window.resizeTo(191,100);return;
            }
            await chrome.action.setBadgeText({text:String(count+1)});
            await local.set({count:count+1});
            window.resizeTo(320+count, 200);
        });
    "#,
    )
    .unwrap();
    {
        let mut ui = state.write();
        let extension = extensions::Extension::read(root).unwrap();
        assert_eq!(extension.name, "Counter");
        ui.extensions.push(extension);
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
                assert_ne!(
                    state.read().popup.size,
                    (191, 100),
                    "background message missing"
                );
                assert_ne!(
                    state.read().popup.size,
                    (190, 100),
                    "storage.get must return a copy"
                );
                tokio::time::sleep(Duration::from_millis(40)).await;
            }
        })
        .await
        .expect("extension script resized its popup");
        until(
            window,
            &format!("q('.ext-badge')?.textContent==='{}'", width - 319),
        )
        .await;
        // A popup can remain open until the user quits the application.
        // Writes must survive without an explicit click on Close.
        assert_eq!(stored_counter(&state.read().desktop.db), width - 319);
        click(window, ".extension-panel button").await;
        until(window, "!q('.extension-panel')").await;
    }
}

fn install_messenger(mut state: Signal<State>) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("manifest.json"),r#"{"manifest_version":3,"name":"Messenger","version":"1","permissions":["tabs"],"action":{"default_popup":"popup.html"},"content_scripts":[{"matches":["http://127.0.0.1/*"],"js":["message.js"]}]}"#).unwrap();
    std::fs::write(
        root.join("popup.html"),
        r#"<!doctype html><body><script src="panel.js"></script></body>"#,
    )
    .unwrap();
    std::fs::write(
        root.join("message.js"),
        r#"
        chrome.runtime.onMessage.addListener((message,sender,reply)=>{
            document.body.dataset.message=message.text;
            reply({value:message.text});
        });
    "#,
    )
    .unwrap();
    std::fs::write(
        root.join("panel.js"),
        r#"
        (async()=>{
            if(chrome.storage?.local)return;
            const [tab]=await chrome.tabs.query({active:true});
            if(!tab.url.startsWith('http://127.0.0.1:') || tab.title!=='Fixture')return;
            const message={text:'local " message'};
            const answer=await chrome.tabs.sendMessage(tab.id,message);
            if(answer.value!==message.text)return;
            if(await chrome.tabs.create({url:'file:///forbidden'}))return;
            const created=await chrome.tabs.create({});
            if(created.active && created.id!==tab.id)window.close();
        })();
    "#,
    )
    .unwrap();
    let mut ui = state.write();
    ui.extensions
        .push(extensions::Extension::read(root).unwrap());
    ui.save_extensions();
}

fn drag_event(selector: &str, kind: &str, at: f64) -> String {
    format!(
        r#"(()=>{{
                const node=q('{selector}'), rect=node.getBoundingClientRect();
                node.dispatchEvent(new DragEvent('{kind}',{{bubbles:true,cancelable:true,
                    clientX:rect.left+rect.width*{at},clientY:rect.top+rect.height/2,
                    dataTransfer:new DataTransfer()}}));
                return true
            }})()"#
    )
}

// Exercise the real WebView's event conversion and Dioxus bubbling.
async fn drag(window: &DesktopContext, from: &str, to: &str, at: f64, marker: &str) {
    until(window, &drag_event(from, "dragstart", at)).await;
    until(window, &format!("q('{from}.dragging')")).await;
    until(window, &drag_event(to, "dragover", at)).await;
    until(window, &format!("q('{to}.{marker}')")).await;
    until(window, &drag_event(to, "drop", at)).await;
    until(
        window,
        "!q('.tab.dragging,.strip-drop,.bm-tile.dragging,.bm-tile.drop-target')",
    )
    .await;
}

async fn reorder_bookmarks(mut state: Signal<State>, window: &DesktopContext) {
    {
        let mut ui = state.write();
        for title in ["One", "Two", "Three"] {
            ui.bookmarks
                .add(format!("https://example.test/{title}"), title, 1);
        }
        ui.bookmarks_changed();
    }
    let order =
        |names: &str| format!("all('.bm-name').map(n=>n.textContent).join(',')==='{names}'");
    let first = ".bm-cell:first-child .bm-tile";
    let last = ".bm-cell:last-child .bm-tile";
    until(window, &order("Three,Two,One,Fixture")).await;
    drag(
        window,
        first,
        ".bm-cell:nth-child(3) .bm-tile",
        0.5,
        "drop-target",
    )
    .await;
    until(window, &order("Two,One,Three,Fixture")).await;
    drag(window, last, first, 0.5, "drop-target").await;
    until(window, &order("Fixture,Two,One,Three")).await;
    // Cancelling a drag must clear the marker and leave the order intact.
    until(window, &drag_event(first, "dragstart", 0.5)).await;
    until(window, "q('.bm-tile.dragging')").await;
    until(window, &drag_event(".bm-grid", "dragover", 0.9)).await;
    until(window, &format!("q('{last}.drop-target')")).await;
    until(window, &drag_event(first, "dragend", 0.5)).await;
    until(
        window,
        "!q('.bm-tile.dragging,.bm-tile.drop-target') && all('.tab').length===1",
    )
    .await;
    until(window, &order("Fixture,Two,One,Three")).await;
    for (key, names) in [
        ("ArrowRight", "Two,Fixture,One,Three"),
        ("ArrowLeft", "Fixture,Two,One,Three"),
        ("ArrowDown", "Two,One,Three,Fixture"),
        ("ArrowUp", "Fixture,Two,One,Three"),
    ] {
        until(window, &format!("(q('.bm-tile:has(img)').dispatchEvent(new KeyboardEvent('keydown',{{key:'{key}',code:'{key}',ctrlKey:true,bubbles:true,cancelable:true}})),true)")).await;
        until(window, &order(names)).await;
        until(window, "document.activeElement===q('.bm-tile:has(img)')").await;
    }
    assert_eq!(
        state.read().desktop.db.bookmarks().unwrap(),
        state.read().bookmarks
    );
}

async fn resize_pointer(
    window: &DesktopContext,
    target: &str,
    phase: &str,
    id: i32,
    x: i32,
    button: u8,
) {
    until(window, &format!("(q('{target}').dispatchEvent(new PointerEvent('pointer{phase}',{{bubbles:true,cancelable:true,pointerId:{id},clientX:{x},button:{button}}})),true)")).await;
}

#[cfg(windows)]
fn check_page_corners(state: Signal<State>) {
    use ::windows::Win32::{
        Foundation::{HWND, POINT, RECT},
        Graphics::Gdi::{CreateRectRgn, DeleteObject, GetWindowRgn, PtInRegion, RGN_ERROR},
        UI::WindowsAndMessaging::{ChildWindowFromPointEx, GetClientRect, CWP_SKIPINVISIBLE},
    };
    use dioxus_desktop::tao::platform::windows::WindowExtWindows;

    let ui = state.read();
    let page = ui.page_viewport().bounds;
    let split = ui.tabs.split.is_some();
    let rounded = !ui.is_fullscreen() && ui.settings.ui.sidebar_side != SidebarSide::Top;
    for right in [false, true] {
        let edge = POINT {
            x: page.x + if right { page.w - 1 } else { 0 },
            y: page.y + page.h / 2,
        };
        // SAFETY: query the live child on the window thread and free our region copy.
        let corners = unsafe {
            let child =
                ChildWindowFromPointEx(HWND(ui.window.hwnd() as _), edge, CWP_SKIPINVISIBLE);
            let mut client = RECT::default();
            GetClientRect(child, &mut client).unwrap();
            assert_eq!(client.bottom, page.h);
            if !split {
                assert_eq!(client.right, page.w);
            }
            let clip = CreateRectRgn(0, 0, 0, 0);
            assert!(!clip.is_invalid());
            let clipped = GetWindowRgn(child, clip) != RGN_ERROR;
            let corners = [0, client.right - 1].map(|x| {
                [0, client.bottom - 1].map(|y| clipped && !PtInRegion(clip, x, y).as_bool())
            });
            let _ = DeleteObject(clip.into());
            corners
        };
        let outer = [rounded && ui.panel != Panel::Find, rounded];
        assert_eq!(corners[usize::from(right)], outer, "outer page corners");
        if split {
            assert_eq!(corners[usize::from(!right)], [false; 2], "split divider");
        }
    }
}

#[cfg(windows)]
async fn maximize_page(state: Signal<State>, window: &DesktopContext) {
    let original = state.read().page_viewport();
    let view = state.read().tabs.active_view();
    for selector in [".tabs", ".toolbar", ".brand-row", ".window-controls"] {
        let maximized = window.is_maximized();
        until(
            window,
            &format!(
                "(q('{selector}').dispatchEvent(new MouseEvent('dblclick',{{bubbles:true}})),true)"
            ),
        )
        .await;
        tokio::time::timeout(Duration::from_secs(5), async {
            while window.is_maximized() == maximized {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("double-click on {selector} did not toggle maximize"));
        // Check the actual child HWND before another action can repair its bounds.
        check_page_corners(state);
    }
    assert_eq!(state.read().page_viewport(), original);
    assert_eq!(state.read().tabs.active_view(), view);
}

#[cfg(windows)]
async fn page_fullscreen(mut state: Signal<State>, window: &DesktopContext) {
    let view = state.read().tabs.active_view().unwrap();
    let original = state.read().page_viewport();
    let mut notify = move |entered| {
        state
            .write()
            .event(Event::PageFullscreen(view, entered))
            .unwrap();
    };
    notify(true);
    until(
        window,
        "q('.shell.fullscreen') && getComputedStyle(q('.toolbar')).display==='none'",
    )
    .await;
    let size = window.current_monitor().unwrap().size();
    assert_eq!(
        state.read().page_viewport(),
        Viewport {
            bounds: Rect::new(0, 0, size.width as i32, size.height as i32),
            clip: None,
        }
    );
    check_page_corners(state);
    state.write().shortcut(Shortcut::Escape);
    until(window, "!q('.shell.fullscreen')").await;
    assert_eq!(state.read().page_viewport(), original);
    check_page_corners(state);

    // A maximized window normally reserves space for the taskbar.
    let maximized = window.is_maximized();
    window.set_maximized(true);
    let work_area = window.inner_size();
    state.write().shortcut(Shortcut::Fullscreen);
    assert_eq!(window.inner_size(), size);
    // Exiting the player must preserve a preceding browser F11.
    notify(true);
    notify(false);
    assert!(window.fullscreen().is_some());
    state.write().shortcut(Shortcut::Fullscreen);
    assert!(!state.read().is_fullscreen());
    assert!(window.is_maximized());
    assert_eq!(window.inner_size(), work_area);
    window.set_maximized(maximized);
}

async fn scroll_tabs(mut state: Signal<State>, window: &DesktopContext) {
    let original = state.read().tabs.session();
    let mut many = original.clone();
    many.tabs.resize(48, original.tabs[0].clone());
    many.active = 47;
    state.write().tabs.restore(&many, true, false).unwrap();
    until(window, "all('.tab').length===48 && q('.tab:last-child.active') && q('.tabs').scrollLeft>0 && q('.tab.active').getBoundingClientRect().right<=q('.tabs').getBoundingClientRect().right+1").await;
    click(window, ".tab-scroll-back").await;
    until(window, "q('.tab-scroll-forward:enabled')").await;
    click(window, ".tab-scroll-forward").await;
    until(window, "q('.tab-scroll-forward:disabled')").await;
    click(window, ".tab:first-child").await;
    until(
        window,
        "q('.tab:first-child.active') && q('.tabs').scrollLeft<=2",
    )
    .await;
    until(window, "(!q('.tab-title').dispatchEvent(new WheelEvent('wheel',{deltaY:180,bubbles:true,cancelable:true})))").await;
    until(
        window,
        "q('.tabs').scrollLeft>=170 && q('.tab:first-child.active')",
    )
    .await;
    click(window, ".tab:nth-child(5) .tab-close").await;
    until(
        window,
        "all('.tab').length===47 && q('.tabs').scrollLeft>=170",
    )
    .await;
    click(window, ".new-tab").await;
    until(window, "all('.tab').length===48 && q('.tab:last-child.active') && q('.tab-scroll-forward:disabled')").await;
    for (side, class) in [
        (SidebarSide::Left, "side-left"),
        (SidebarSide::Right, "side-right"),
    ] {
        state.write().save_preferences(|p| p.ui.sidebar_side = side);
        until(window, &format!("q('.shell.{class}')")).await;
        until(window, "q('.tabs').scrollHeight>q('.tabs').clientHeight && q('.tabs').scrollTop>0 && q('.tab.active').getBoundingClientRect().bottom<=q('.tabs').getBoundingClientRect().bottom+1 && q('.sidebar-footer').getBoundingClientRect().bottom<=innerHeight+1").await;
    }
    state.write().tabs.restore(&original, true, false).unwrap();
    state.write().save_window().unwrap();
    state
        .write()
        .save_preferences(|p| p.ui.sidebar_side = SidebarSide::Top);
    until(window, "q('.shell.top') && all('.tab').length===1 && !q('.tab-scroll-back').offsetWidth && !q('.tab-scroll-forward').offsetWidth").await;
}

async fn sidebar_controls(state: Signal<State>, window: &DesktopContext) {
    let handle = ".sidebar-resizer";
    #[cfg(windows)]
    check_page_corners(state);
    until(window, "q('.shell.side-right:not([inert]) .sidebar-resizer') && (q('.sidebar-resizer').focus(),true)").await;
    key(window, "ArrowLeft", handle).await;
    assert_eq!(state.read().settings.ui.sidebar_width, 268);
    key(window, "ArrowRight", handle).await;
    assert_eq!(state.read().settings.ui.sidebar_width, 256);
    resize_pointer(window, handle, "down", 7, 620, 2).await;
    assert!(state.read().grip.is_none(), "right button started a resize");
    resize_pointer(window, handle, "down", 7, 620, 0).await;
    until(
        window,
        "q('.sidebar-resizer.active') && getComputedStyle(q('.viewport')).borderRadius==='16px'",
    )
    .await;
    resize_pointer(window, handle, "up", 8, 620, 0).await;
    resize_pointer(window, handle, "move", 7, 590, 0).await;
    resize_pointer(window, handle, "up", 7, 590, 0).await;
    until(window, "q('.sidebar-resizer:not(.active)')").await;
    #[cfg(windows)]
    check_page_corners(state);
    assert_eq!(
        state.read().desktop.db.settings().unwrap().ui.sidebar_width,
        286
    );
    until(
        window,
        "(q('.sidebar-resizer').dispatchEvent(new MouseEvent('dblclick',{bubbles:true})),true)",
    )
    .await;
    until(window, "q('.sidebar-resizer[aria-valuenow=\"256\"][aria-valuemin=\"180\"][aria-valuemax=\"480\"]')").await;
}

async fn password_controls(state: Signal<State>, window: &DesktopContext) {
    async fn press(window: &DesktopContext, label: &str) {
        let predicate=format!("all('.password-manager button').some(b=>b.textContent==='{label}' && !b.disabled && (b.click(),true))");
        wait_control(window, &predicate, Duration::from_secs(90)).await;
    }
    async fn fill(window: &DesktopContext, label: &str, value: &str) {
        until(window,&format!("all('.password-manager input').some(i=>i.getAttribute('aria-label')==='{label}' && (i.value='{value}',i.dispatchEvent(new Event('input',{{bubbles:true}})),true))")).await;
    }
    press(window, "Separate master-password vault").await;
    fill(window, "Master password", MASTER).await;
    press(window, "Apply protection").await;
    wait_control(
        window,
        "all('.password-manager button').some(b=>b.textContent==='Unlock' && !b.disabled)",
        Duration::from_secs(90),
    )
    .await;
    fill(window, "Master password", MASTER).await;
    press(window, "Unlock").await;
    wait_control(
        window,
        "q('.password-manager input[aria-label=Website]')",
        Duration::from_secs(90),
    )
    .await;
    until(window, "q('#csv-encoding')?.value==='unicode' && all('#csv-encoding option').length===3 && !all('.password-manager button').some(b=>/export/i.test(b.textContent))").await;
    until(window, "(q('#csv-encoding').value='1251',q('#csv-encoding').dispatchEvent(new Event('change',{bubbles:true})),true)").await;
    fill(window, "Website", "https://local.example/").await;
    fill(window, "Username", "fixture").await;
    fill(window, "Password", "visible-only-after-confirmation").await;
    press(window, "Save").await;
    until(window,"q('.password-manager').textContent.includes('local.example') && !q('.password-manager output') && all('.password-manager input').every(i=>!i.value)").await;
    press(window, "Reveal").await;
    until(window,"q('.password-manager [role=status]').textContent.includes('Master password required') && !q('.password-manager output')").await;
    fill(window, "Master password", MASTER).await;
    press(window, "Reveal").await;
    wait_control(
        window,
        "q('.password-manager output')?.textContent==='visible-only-after-confirmation'",
        Duration::from_secs(90),
    )
    .await;
    // Saving and revealing a login remounts the controls. The selected
    // encoding must survive that change, then apply to the next import.
    until(window, "q('#csv-encoding')?.value==='1251'").await;
    let path = state.read().desktop.db.root.join("import.csv");
    let import = "Chrome / Edge / Opera / Firefox / Zen · Import CSV";
    std::fs::write(
        &path,
        b"url,username,password\nhttps://ru.test,\xe8\xec\xff,fixture",
    )
    .unwrap();
    press(window, import).await;
    until(window, "q('.password-manager').textContent.includes('имя') && q('.password-manager [role=status]').textContent==='Imported: 1 · Skipped: 0' && !q('.password-manager output')").await;
    until(window, "(q('#csv-encoding').value='unicode',q('#csv-encoding').dispatchEvent(new Event('change',{bubbles:true})),true)").await;
    std::fs::write(&path, include_bytes!("../../tests/fixtures/zen.csv")).unwrap();
    press(window, import).await;
    until(window, "q('.password-manager').textContent.includes('test,имя') && q('.password-manager [role=status]').textContent==='Imported: 2 · Skipped: 0'").await;
    press(window, import).await;
    until(window, "q('.password-manager [role=status]').textContent==='Imported: 0 · Skipped: 2 (Already in vault: 2)' && !q('.password-manager').textContent.includes('✓')").await;
    std::fs::remove_file(path).unwrap();
    // Leave a revealed login visible for the session-lock regression below.
    fill(window, "Master password", MASTER).await;
    press(window, "Reveal").await;
    wait_control(
        window,
        "q('.password-manager output')",
        Duration::from_secs(90),
    )
    .await;
    #[cfg(windows)]
    {
        use dioxus_desktop::tao::platform::windows::WindowExtWindows;
        use windows_sys::Win32::UI::WindowsAndMessaging::{SendMessageW, WM_WTSSESSION_CHANGE};
        // SAFETY: exercise the window subclass on the owning UI thread,
        // without changing the state of the user's Windows session.
        unsafe {
            SendMessageW(window.hwnd() as _, WM_WTSSESSION_CHANGE, 7, 0);
        }
    }
    #[cfg(target_os = "linux")]
    {
        use gtk::{gio, glib::variant::ToVariant};
        let bus = gio::bus_get_sync(gio::BusType::Session, None::<&gio::Cancellable>).unwrap();
        let own = bus.unique_name().unwrap();
        // Address only this connection. Do not broadcast a desktop lock event.
        bus.emit_signal(
            Some(&own),
            "/org/freedesktop/ScreenSaver",
            "org.freedesktop.ScreenSaver",
            "ActiveChanged",
            Some(&(true,).to_variant()),
        )
        .unwrap();
    }
    until(window,"!q('.password-manager output') && !q('.password-manager').textContent.includes('local.example')").await;
    assert!(state
        .peek()
        .vault
        .get()
        .unwrap()
        .expire(std::time::Instant::now()));
}

async fn network_controls(mut state: Signal<State>, window: &DesktopContext) {
    let original = state.read().settings.network.clone();
    assert!(!original.doh_enabled && !original.tor_enabled);
    until(
        window,
        "q('.network-select')?.disabled && !q('[data-doh-url]')",
    )
    .await;
    click(window, ".network-head .toggle").await;
    until(window, "q('.network-select:enabled') && (q('.network-select').value='custom',q('.network-select').dispatchEvent(new Event('change',{bubbles:true})),true)").await;
    for (url, invalid) in [
        ("http://127.0.0.1/dns", true),
        ("https://127.0.0.1/dns", false),
    ] {
        until(window,&format!("q('[data-doh-url]') && (q('[data-doh-url]').value='{url}',q('[data-doh-url]').dispatchEvent(new Event('input',{{bubbles:true}})),true)")).await;
        until(window,"(q('[data-doh-url]').dispatchEvent(new KeyboardEvent('keydown',{key:'Enter',code:'Enter',bubbles:true,cancelable:true})),true)").await;
        until(
            window,
            if invalid {
                "q('.network-error')"
            } else {
                "!q('.network-error')"
            },
        )
        .await;
        let saved = state.read().desktop.db.settings().unwrap().network;
        assert_eq!(saved.doh_url, if invalid { "" } else { url });
    }
    click(window, ".tor-row .toggle").await;
    until(window, "q('.tor-row .toggle.on') && q('.network-select:disabled') && !q('.network-head .toggle.on')").await;
    assert_eq!(
        state.read().desktop.route.settings,
        original,
        "routes change only after a restart"
    );
    state.write().save_preferences(|p| p.network = original);
    until(
        window,
        "!q('.network-card .toggle.on') && !q('.network-status.warn')",
    )
    .await;
    until(window,"(q('.shield-url-input').value='http://127.0.0.1/filters.txt',q('.shield-url-input').dispatchEvent(new Event('input',{bubbles:true})))").await;
    until(window,"(q('.shield-url-input').dispatchEvent(new KeyboardEvent('keydown',{key:'Enter',code:'Enter',bubbles:true,cancelable:true})),true)").await;
    until(
        window,
        "q('.alert')?.textContent.includes('HTTPS filter list')",
    )
    .await;
    assert!(state.read().settings.custom_lists.is_empty());
    until(window, "q('[aria-describedby=\"shield-refresh-hint\"]')?.disabled && q('#shield-refresh-hint')?.textContent.includes('added and enabled')").await;
    click(window, ".alert").await;
}

#[cfg(windows)]
async fn minimize_and_restore(state: Signal<State>, window: &DesktopContext) {
    use ::windows::core::Interface;
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2_19, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW as LOW,
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL as NORMAL,
    };
    use wry::WebViewExtWindows;

    let view = state.read().tabs.active_view().unwrap();
    let shell = window.webview.webview().cast::<ICoreWebView2_19>().unwrap();
    for (minimized, expected) in [(true, LOW), (false, NORMAL)] {
        window.set_minimized(minimized);
        tokio::time::timeout(Duration::from_secs(10), async {
            while window.is_minimized() != minimized
                || state.read().tabs.visible_pages().count() != usize::from(!minimized)
            {
                tokio::time::sleep(Duration::from_millis(40)).await;
            }
        })
        .await
        .expect("native tab visibility did not follow the window");
        let mut level = NORMAL;
        // SAFETY: the live shell and output parameter belong to this UI thread.
        unsafe { shell.MemoryUsageTargetLevel(&mut level).unwrap() };
        assert_eq!(level, expected);
    }
    assert_eq!(state.read().tabs.active_view(), Some(view));
    until(window, "!document.hidden && q('.tab.active')").await;
}

async fn find_controls(mut state: Signal<State>, win: &DesktopContext) {
    state.write().shortcut(Shortcut::Find);
    until(win, "document.activeElement.matches('.find-input')").await;
    until(win,"(q('.find-input').value='Bun',q('.find-input').dispatchEvent(new Event('input',{bubbles:true})))").await;
    until(win, "q('.find-count')?.textContent==='1/2'").await;
    #[cfg(windows)]
    check_page_corners(state);
    key(win, "Enter", ".find-input").await;
    until(win, "q('.find-count')?.textContent==='2/2'").await;
    assert_eq!(evaluate(state, "getSelection().toString()").await, "bun");
    state.write().shortcut(Shortcut::FindNext(false));
    until(win, "q('.find-count')?.textContent==='1/2'").await;
    click(win, ".find-btn.text").await;
    until(win, "q('.find-count')?.textContent==='1/1'").await;
    state.write().shortcut(Shortcut::Find);
    until(win,"document.activeElement.matches('.find-input') && document.activeElement.selectionStart===0 && document.activeElement.selectionEnd===3").await;
    until(win,"(q('.find-input').value='[missing].*',q('.find-input').dispatchEvent(new Event('input',{bubbles:true})))").await;
    until(win, "q('.find-count.none')?.textContent==='No results'").await;
    assert_eq!(evaluate(state, "getSelection().toString()").await, "");
    until(win,"(q('.find-input').value='[Й].*🌿',q('.find-input').dispatchEvent(new Event('input',{bubbles:true})))").await;
    until(win, "q('.find-count')?.textContent==='1/1'").await;
    assert_eq!(
        evaluate(state, "getSelection().toString()").await,
        "[Й].*🌿"
    );
    until(win,"(q('.find-input').value='Bun',q('.find-input').dispatchEvent(new Event('input',{bubbles:true})),q('.find-btn:last-child').click(),true)").await;
    until(win, "!q('.findbar')").await;
    state.write().shortcut(Shortcut::FindNext(true));
    assert_eq!(state.read().panel, Panel::None);
    state.write().shortcut(Shortcut::Find);
    until(
        win,
        "q('.find-input')?.value==='' && !q('.find-count') && !q('.find-btn.text.on')",
    )
    .await;
    assert_eq!(evaluate(state, "getSelection().toString()").await, "");
    click(win, ".find-btn:last-child").await;
}

async fn menu_over_page(state: Signal<State>, window: &DesktopContext) {
    let panes = 1 + usize::from(state.read().tabs.split.is_some());
    let view = state.read().tabs.active_view().unwrap();
    let geometry = "[innerWidth,innerHeight,devicePixelRatio,scrollX,scrollY]";
    let before = evaluate(state, geometry).await;
    // Record presentations independently of the image load handlers. Check
    // both panes as soon as the last native child has been hidden.
    #[cfg(windows)]
    let paints = document::eval(
        r#"
        const seen = new WeakSet();
        const observer = new PerformanceObserver(entries => {
            for (const entry of entries.getEntries()) if (entry.element) seen.add(entry.element);
        });
        observer.observe({type:'element'});
        await dioxus.recv();
        observer.disconnect();
        return [...document.querySelectorAll('.page-preview')].every(img => seen.has(img));
        "#,
    );
    click(window, "button[aria-label='Menu']").await;
    until(
        window,
        &format!(
            "q('.menu') && all('.page-preview').length==={panes} && \
             all('.page-preview').every(img=>img.naturalWidth>0 && img.naturalHeight>0)"
        ),
    )
    .await;
    // A native child left on top would cover the menu even with a valid image.
    tokio::time::timeout(Duration::from_secs(5), async {
        while state.read().tabs.visible_pages().next().is_some() {
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
    })
    .await
    .expect("menu is still behind a native page");
    #[cfg(windows)]
    {
        paints.send(true).unwrap();
        assert!(paints.join::<bool>().await.unwrap(), "unpainted preview");
    }
    click(window, ".popup-layer").await;
    until(window, "!q('.menu') && !q('.page-preview')").await;
    assert_eq!(state.read().tabs.active_view(), Some(view));
    assert_eq!(state.read().tabs.visible_pages().count(), panes);

    // Settings keeps the same captures while the space for each pane changes.
    // Check the rendered proportions, including both halves of a split.
    click(window, "button[aria-label='Menu']").await;
    click(window, ".menu-item:nth-of-type(7)").await;
    click(window, ".set-nav-item:nth-of-type(2)").await;
    for (layout, class) in [("top", "top"), ("right", "side-right")] {
        click(window, &format!(".layout-card:has(.layout-thumb.{layout})")).await;
        until(
            window,
            &format!(
                "q('.shell.{class}') && all('.page-preview').length==={panes} &&
                 all('.page-preview').every(img=>{{
                    const r=img.getBoundingClientRect(), pane=img.parentElement.getBoundingClientRect();
                    return r.width>0 && r.height>0 && r.width<=pane.width+1 && r.height<=pane.height+1 &&
                        Math.abs(r.width*img.naturalHeight-r.height*img.naturalWidth)
                            <=Math.max(img.naturalWidth,img.naturalHeight);
                 }})"
            ),
        )
        .await;
    }
    click(window, ".set-close").await;
    until(window, "!q('.settings-window') && !q('.page-preview')").await;
    assert_eq!(state.read().tabs.active_view(), Some(view));
    assert_eq!(state.read().tabs.visible_pages().count(), panes);
    assert_eq!(evaluate(state, geometry).await, before);
}

// The live child windows of both panes, verified against the divider geometry.
#[cfg(windows)]
fn split_panes(state: Signal<State>) -> [isize; 2] {
    use ::windows::Win32::{
        Foundation::{HWND, POINT, RECT},
        Graphics::Gdi::{ClientToScreen, ScreenToClient},
        UI::WindowsAndMessaging::{ChildWindowFromPointEx, GetClientRect, CWP_SKIPINVISIBLE},
    };
    use dioxus_desktop::tao::platform::windows::WindowExtWindows;

    let ui = state.read();
    let page = ui.page_viewport().bounds;
    let parent = HWND(ui.window.hwnd() as _);
    let gap = (6. * ui.window.scale_factor()).round() as i32;
    let available = page.w - gap;
    let left = (available * i32::from(ui.tabs.ratio.clamp(15, 85)) + 50) / 100;
    let y = page.y + page.h / 2;
    // SAFETY: query live children of our own window on its thread.
    let child = |x| unsafe { ChildWindowFromPointEx(parent, POINT { x, y }, CWP_SKIPINVISIBLE) };
    let panes = [
        (page.x + page.w / 20, page.x, left),
        (
            page.x + page.w - page.w / 20,
            page.x + left + gap,
            available - left,
        ),
    ]
    .map(|(probe, x, w)| {
        let hwnd = child(probe);
        let mut client = RECT::default();
        let mut origin = POINT::default();
        // SAFETY: as above; both structures outlive the calls.
        unsafe {
            GetClientRect(hwnd, &mut client).unwrap();
            assert!(ClientToScreen(hwnd, &mut origin).as_bool());
            assert!(ScreenToClient(parent, &mut origin).as_bool());
        }
        assert_eq!(
            [origin.x, origin.y, client.right, client.bottom],
            [x, page.y, w, page.h],
            "native pane bounds at {}%",
            ui.tabs.ratio
        );
        hwnd.0 as isize
    });
    assert_ne!(panes[0], panes[1]);
    let divider = child(page.x + left + gap / 2).0 as isize;
    assert!(!panes.contains(&divider), "a page covers the divider");
    panes
}

async fn split_resize(mut state: Signal<State>, window: &DesktopContext) {
    let handle = ".split-handle";
    let (left, right) = {
        let ui = state.read();
        (ui.tabs.active().id, ui.tabs.split.unwrap())
    };
    let pages = move || {
        let ui = state.read();
        let mut pages = ui
            .tabs
            .visible_pages()
            .map(|(id, page)| (id, std::ptr::from_ref(page).cast::<()>() as usize))
            .collect::<Vec<_>>();
        // The user just swapped panes; tab-strip order did not change.
        pages.sort_by_key(|(id, _)| *id != ui.tabs.active().id);
        pages
    };
    let values = move |expression: &'static str| async move {
        let replies: Vec<_> = state
            .read()
            .tabs
            .visible_pages()
            .map(|(_, page)| {
                let (sender, receiver) = tokio::sync::oneshot::channel();
                page.evaluate(expression, sender);
                receiver
            })
            .collect();
        let mut values = Vec::new();
        for reply in replies {
            let bun_automation::Output::Json(value) = reply.await.unwrap().unwrap() else {
                panic!("expected a JSON response")
            };
            values.push(value);
        }
        values
    };
    let mark = values(
        "(window.__split=Math.random(),document.body.append(Object.assign(document.createElement('input'),\
         {id:'split-state',value:'typed'})),[window.__split,performance.timeOrigin])",
    )
    .await;
    let before = pages();
    assert_eq!(
        before.iter().map(|p| p.0).collect::<Vec<_>>(),
        [left, right]
    );
    #[cfg(windows)]
    let windows = split_panes(state);
    assert_eq!(state.read().tabs.ratio, 50);

    let scale = window.scale_factor();
    let area = state.read().page_viewport().bounds;
    let at = |percent: f64| {
        let x = ((f64::from(area.x) + percent / 100. * f64::from(area.w)) / scale) as i32;
        let ratio = (f64::from(x) * scale - f64::from(area.x)) * 100. / f64::from(area.w);
        (x, ratio.clamp(0., 100.).round() as u8)
    };
    let before = &before;
    let check = move |ratio: u8| async move {
        until(
            window,
            &format!("q('{handle}.dragging')?.getAttribute('aria-valuenow')==='{ratio}'"),
        )
        .await;
        assert_eq!(state.read().tabs.ratio.clamp(15, 85), ratio);
        assert_eq!(&pages(), before, "a pane was hidden or replaced");
        until(window, "!q('.page-preview')").await;
        #[cfg(windows)]
        {
            assert_eq!(split_panes(state), windows, "a WebView was recreated");
            let gap = (6. * scale).round() as i32;
            let edge = area.x + ((area.w - gap) * i32::from(ratio) + 50) / 100;
            // The Dioxus divider sits between the native panes.
            until(window, &format!("Math.abs(q('{handle}').getBoundingClientRect().left*devicePixelRatio-{edge})<=1.5 && Math.abs(q('{handle}').getBoundingClientRect().width-6)<0.01")).await;
        }
    };

    resize_pointer(window, handle, "down", 9, at(50.).0, 0).await;
    until(window, "q('.split-handle.dragging')").await;
    assert_eq!(&pages(), before, "pressing the divider hid a pane");
    // A burst of moves without waiting for a render between them.
    let (from, to) = (at(0.).0, at(100.).0);
    let (last, ratio) = at(30.);
    until(window, &format!("(()=>{{const h=q('{handle}'),move=x=>h.dispatchEvent(new PointerEvent('pointermove',{{bubbles:true,cancelable:true,pointerId:9,clientX:x}}));\
        for(let i=0;i<240;i++)move({from}+i*53%({to}-{from}+1));move({last});return true}})()")).await;
    check(ratio).await;
    for percent in [20., 77., 10., 50., 90., 62.] {
        let (x, ratio) = at(percent);
        resize_pointer(window, handle, "move", 9, x, 0).await;
        check(ratio.clamp(15, 85)).await;
    }
    // The closing preview near an edge keeps both pages on screen too.
    resize_pointer(window, handle, "move", 9, at(3.).0, 0).await;
    until(window, "q('.split-handle.dragging.closing')").await;
    check(15).await;
    let (x, ratio) = at(40.);
    resize_pointer(window, handle, "move", 9, x, 0).await;
    check(ratio).await;
    resize_pointer(window, handle, "up", 9, x, 0).await;
    until(window, "q('.split-handle:not(.dragging)')").await;
    assert_eq!(state.read().tabs.ratio, ratio);
    assert_eq!(&pages(), before);
    #[cfg(windows)]
    assert_eq!(split_panes(state), windows);

    until(
        window,
        "(q('.split-handle').dispatchEvent(new MouseEvent('dblclick',{bubbles:true,cancelable:true})),true)",
    )
    .await;
    until(
        window,
        "q('.split-handle').getAttribute('aria-valuenow')==='50'",
    )
    .await;
    assert_eq!(state.read().tabs.ratio, 50);
    #[cfg(windows)]
    assert_eq!(split_panes(state), windows);

    // A canceled drag must not commit an edge drop or block the next drag.
    for event in ["lostpointercapture", "pointercancel"] {
        resize_pointer(window, handle, "down", 7, at(50.).0, 0).await;
        until(window, "q('.split-handle.dragging')").await;
        resize_pointer(window, handle, "move", 7, at(2.).0, 0).await;
        until(window, "q('.split-handle.dragging.closing')").await;
        until(window, &format!("(q('{handle}').dispatchEvent(new PointerEvent('{event}',{{bubbles:true,pointerId:7}})),true)")).await;
        until(window, "q('.split-handle:not(.dragging)')").await;
        assert_eq!(&pages(), before);
        assert_eq!(state.read().tabs.ratio, 50);
    }

    // Releasing at the edge closes the split without discarding either page.
    resize_pointer(window, handle, "down", 9, at(50.).0, 0).await;
    until(window, "q('.split-handle.dragging')").await;
    resize_pointer(window, handle, "move", 9, at(98.).0, 0).await;
    until(window, "q('.split-handle.dragging.closing')").await;
    assert_eq!(&pages(), before);
    resize_pointer(window, handle, "up", 9, at(98.).0, 0).await;
    until(window, "!q('.split-handle')").await;
    assert_eq!(state.read().tabs.split, None);
    assert_eq!(state.read().tabs.ratio, 50);
    assert_eq!(pages(), &before[..1]);
    state.write().split(left, right);
    until(window, "q('.split-handle')").await;
    assert_eq!(&pages(), before);
    #[cfg(windows)]
    assert_eq!(split_panes(state), windows);
    let kept = values(
        "(()=>{const field=document.getElementById('split-state'),value=field?.value;field?.remove();\
         return [window.__split,performance.timeOrigin,value]})()",
    )
    .await;
    for (kept, mark) in kept.iter().zip(&mark) {
        assert_eq!(kept[0], mark[0], "a page lost its script state");
        assert_eq!(kept[1], mark[1], "a page was reloaded");
        assert_eq!(kept[2], "typed", "a page lost its form state");
    }
    assert_eq!(kept.len(), 2);
}

async fn split_controls(mut state: Signal<State>, window: &DesktopContext, url: &str) {
    let first = state.read().tabs.active().id;
    state
        .read()
        .act(Action::NewTab(Some(format!("{url}?second"))));
    until(window,"all('.tab').length===2 && !q('.tab-glyph.spinning') && q('.tab.active .tab-title')?.textContent==='Fixture'").await;
    let second = state.read().tabs.active().id;
    let second_view = state.read().tabs.active_view().unwrap();
    assert_ne!(first, second);
    cancel_page_download(state, window).await;
    until(window,"(q('.tab:first-child').dispatchEvent(new KeyboardEvent('keydown',{key:' ',code:'Space',bubbles:true,cancelable:true})),true)").await;
    until(window, "q('.tab:first-child.active')").await;
    #[cfg(windows)]
    {
        state
            .write()
            .event(Event::PageFullscreen(second_view, true))
            .unwrap();
        assert!(
            !state.read().is_fullscreen(),
            "a hidden tab took over the window"
        );
    }
    until(window,"(q('.tab:last-child').dispatchEvent(new MouseEvent('contextmenu',{bubbles:true,cancelable:true})),true)").await;
    click(window, ".tab-menu-item:first-child").await;
    until(
        window,
        "q('.split-handle') && q('.tab:last-child.split-second')",
    )
    .await;
    menu_over_page(state, window).await;
    super::context::check_link_menu(state, second_view, &format!("{url}?background"));
    #[cfg(windows)]
    {
        state
            .write()
            .event(Event::PageFullscreen(second_view, true))
            .unwrap();
        assert_eq!(
            state
                .read()
                .tabs
                .visible_pages()
                .map(|(id, _)| id)
                .collect::<Vec<_>>(),
            [second]
        );
        state
            .write()
            .event(Event::PageFullscreen(second_view, false))
            .unwrap();
        assert_eq!(state.read().tabs.visible_pages().count(), 2);
        assert_eq!(state.read().tabs.split, Some(second));
    }
    click(window, ".tab.split-second").await;
    until(window, "q('.tab:last-child.active')").await;
    assert_eq!(
        state.read().tabs.split,
        Some(first),
        "selecting the right pane swaps both tabs"
    );
    split_resize(state, window).await;
    let bounds = state.read().page_viewport().bounds;
    let handle = ".split-handle";
    let x = ((f64::from(bounds.x) + 0.08 * f64::from(bounds.w)) / window.scale_factor()) as i32;
    resize_pointer(window, handle, "down", 9, 400, 0).await;
    until(window, "q('.split-handle.dragging')").await;
    resize_pointer(window, handle, "move", 9, x, 0).await;
    resize_pointer(window, handle, "up", 9, x, 0).await;
    until(window, "q('.split-handle:not(.dragging)')").await;
    assert_eq!(state.read().tabs.split, Some(first));
    assert_eq!(state.read().tabs.ratio, 15);
    #[cfg(windows)]
    check_page_corners(state);
    until(window,"(q('.tab.active').dispatchEvent(new MouseEvent('contextmenu',{bubbles:true,cancelable:true})),true)").await;
    click(window, ".tab-menu-item:first-child").await;
    until(window, "!q('.split-handle') && !q('.tab-menu')").await;
    assert_eq!(
        state.read().tabs.active().id,
        first,
        "removing the left pane promotes the right"
    );
    let ids = move || state.read().tabs.all().map(|t| t.id).collect::<Vec<_>>();
    let left = ".tab:first-child";
    let right = ".tab:last-child";
    drag(window, left, right, 0.6, "drop-after").await;
    assert_eq!(ids(), [second, first]);
    drag(window, right, left, 0.4, "drop-before").await;
    assert_eq!(ids(), [first, second]);
    until(
        window,
        "q('[aria-label=\"Menu\"] .tool-badge')?.textContent==='1'",
    )
    .await;
    let original = state.read().settings.ui.clone();
    state.write().save_preferences(|p| {
        p.ui.sidebar_side = SidebarSide::Top;
        p.ui.new_tab_button_bottom = true;
        p.ui.sidebar_shield_widget = true;
    });
    until(
        window,
        "q('.shell.top .shield-card .shield-sub')?.textContent==='Blocked requests: 1' && q('.new-tab:not(.new-tab-bottom)') && !q('[aria-label=\"Menu\"] .tool-badge')",
    )
    .await;
    #[cfg(windows)]
    check_page_corners(state);
    until(window, "(q('.new-tab').dispatchEvent(new MouseEvent('contextmenu',{bubbles:true,cancelable:true})),true)").await;
    until(window, "all('.tab-menu-item').length===1").await;
    click(window, ".popup-layer").await;
    until(window, "!q('.tab-menu')").await;
    state
        .write()
        .save_preferences(|p| p.ui.sidebar_shield_widget = false);
    until(
        window,
        "!q('.shield-card') && q('[aria-label=\"Menu\"] .tool-badge')?.textContent==='1'",
    )
    .await;
    drag(window, left, right, 0.9, "drop-right").await;
    until(
        window,
        "q('.tab:first-child.split-second') && q('.tab:last-child.split-primary')",
    )
    .await;
    state.write().save_preferences(|p| p.ui = original);
    until(window, "q('.shell.side-right')").await;
    state.write().shortcut(Shortcut::Address);
    until(window, "document.activeElement===q('.omni-input') && q('.omni-input').selectionEnd===q('.omni-input').value.length").await;
    until(window, "(q('.omni-input').dispatchEvent(new KeyboardEvent('keydown',{key:'Escape',code:'Escape',bubbles:true,cancelable:true})),true)").await;
    until(window, "document.activeElement!==q('.omni-input')").await;
    assert_eq!(
        state.read().tabs.split,
        Some(first),
        "Esc cancels address editing before exiting split view"
    );
    drag(window, right, ".tabs", 0.9, "strip-drop").await;
    until(
        window,
        "!q('.split-handle') && q('.tab:first-child.active')",
    )
    .await;
    click(window, ".tab:last-child .tab-close").await;
    until(window, "all('.tab').length===1").await;
    until(
        window,
        "(q('.tabs').dispatchEvent(new MouseEvent('dblclick',{bubbles:true,button:0})),true)",
    )
    .await;
    // The empty strip is a window drag region. Double-clicking it must
    // never add a tab, including on Xvfb without a window manager.
    click(window, "button[aria-label='Menu']").await;
    until(window, "q('.menu')").await;
    assert_eq!(ids(), [first]);
    until(window, "q('.menu-item')===document.activeElement").await;
    key(window, "ArrowUp", ".menu-item:last-child").await;
    key(window, "Home", ".menu-item:first-of-type").await;
    key(window, "ArrowDown", ".menu-item:nth-of-type(2)").await;
    key(window, "End", ".menu-item:last-child").await;
    click(window, ".popup-layer").await;
    until(window, "!q('.menu')").await;
}

async fn cancel_page_download(state: Signal<State>, win: &DesktopContext) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/slow", server.local_addr().unwrap());
    let task = tokio::spawn(async move {
        let mut clients = tokio::task::JoinSet::new();
        loop {
            let (mut client, _) = server.accept().await.unwrap();
            clients.spawn(async move {
                let mut buf = [0; 4096];
                if client.read(&mut buf).await.unwrap_or_default() == 0 {
                    return;
                }
                // Leave the body unfinished until the browser cancels it.
                let _ = client.write_all(b"HTTP/1.1 200 OK\r\nContent-Disposition: attachment; filename=slow.bin\r\nContent-Type: application/octet-stream\r\nContent-Length: 1048576\r\n\r\n").await;
                let _ = client.write_all(&vec![1; 65536]).await;
                while client.read(&mut buf).await.unwrap_or_default() != 0 {}
            });
        }
    });
    let desktop = state.read().desktop.clone();
    let original = state.read().tabs.active().url.clone();
    evaluate(state, &format!("(location.href='{url}',true)")).await;
    until(win, "q('.download-row .lib-title')?.textContent==='slow.bin' && q('.download-state')?.textContent==='Downloading'").await;
    let action = ".download-row .download-actions button:first-child";
    if cfg!(windows) {
        until(win, &format!("q('{action}')?.textContent==='Pause'")).await;
        click(win, action).await;
        until(win, &format!("q('{action}')?.textContent==='Resume'")).await;
        click(win, action).await;
        until(win, &format!("q('{action}')?.textContent==='Pause'")).await;
    } else {
        until(win, &format!("q('{action}')?.textContent==='Cancel'")).await;
    }
    click(win, ".download-row .download-actions .danger").await;
    until(win, "q('.download-state')?.textContent==='Cancelled'").await;
    tokio::time::timeout(Duration::from_secs(10), async {
        while desktop.db.downloads().unwrap().items[0]
            .finished_at
            .is_none()
        {
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
    })
    .await
    .expect("cancellation saved");
    task.abort();
    assert_eq!(desktop.db.downloads().unwrap().items[0].state, "cancelled");
    assert!(!desktop.db.root.join("slow.bin").exists());
    let remaining: Vec<_> = desktop
        .db
        .root
        .read_dir()
        .unwrap()
        .flatten()
        .filter(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with(".bun-download-")
        })
        .map(|dir| {
            (
                dir.file_name(),
                dir.path().read_dir().map(|entries| {
                    entries
                        .flatten()
                        .map(|file| file.file_name())
                        .collect::<Vec<_>>()
                }),
            )
        })
        .collect();
    assert!(
        remaining.is_empty(),
        "staging after cancellation: {remaining:?}"
    );
    assert_eq!(state.read().tabs.active().url, original);
    click(win, ".library-window .panel-close").await;
    until(win, "!q('.library-window')").await;
}

async fn page_download(mut state: Signal<State>, win: &DesktopContext, generated: bool) {
    let desktop = state.read().desktop.clone();
    let (name, action, expected) = if generated {
        std::fs::write(desktop.db.root.join("local.txt"), "keep").unwrap();
        (
            "local (1).txt",
            r#"(()=>{
            const a=document.createElement('a');
            a.href=URL.createObjectURL(new Blob(['generated'],{type:'text/plain'}));
            a.download='local.txt';document.body.append(a);a.click();
            return true
        })()"#,
            "generated",
        )
    } else {
        (
            "order.bin",
            r#"(()=>{
            document.cookie='session=fixture; Path=/; SameSite=Strict';
            const form=document.createElement('form');
            form.method='POST';form.action='/receipt';
            form.innerHTML='<input name="number" value="928">';
            document.body.append(form);
            form.submit();
            return true
        })()"#,
            "POST:928",
        )
    };
    let original = state.read().tabs.active().url.clone();
    *STEP.lock().unwrap() = format!("download {name}");
    assert_eq!(evaluate(state, action).await, true);
    until(win, &format!("q('.download-row .lib-title')?.textContent==='{name}' && q('.download-row')?.querySelector('.download-state.ok,.download-state.bad')")).await;
    let record = &desktop.db.downloads().unwrap().items[0];
    assert!(
        !desktop.db.root.read_dir().unwrap().flatten().any(|e| e
            .file_name()
            .to_string_lossy()
            .starts_with(".bun-download-")),
        "staging directory after {name}"
    );
    assert_eq!(record.state, "completed", "{record:?}");
    assert_eq!(record.filename, name);
    assert_eq!(record.received_bytes, expected.len() as i64);
    assert_eq!(
        std::fs::read_to_string(desktop.db.root.join(name)).unwrap(),
        expected
    );
    if generated {
        assert_eq!(
            std::fs::read_to_string(desktop.db.root.join("local.txt")).unwrap(),
            "keep"
        );
        std::fs::remove_file(desktop.db.root.join(name)).unwrap();
        state.write().save_preferences(|p| p.language = "ru".into());
        until(win, "q('.bun')?.lang==='ru'").await;
        click(win, ".download-row .download-actions .primary").await;
        until(win, "q('.alert')?.title==='Файл недоступен'").await;
        click(win, ".alert").await;
        state.write().save_preferences(|p| p.language = "en".into());
        until(win, "q('.bun')?.lang==='en' && !q('.alert')").await;
    }
    click(win, ".library-window .panel-close").await;
    until(win, "!q('.library-window') && !q('.tab-glyph.spinning')").await;
    assert_eq!(state.read().tabs.active().url, original);
    assert!(
        state.read().error.is_empty(),
        "{name}: {}",
        state.read().error
    );
    if !generated {
        evaluate(
            state,
            "(document.cookie='session=; Path=/; Max-Age=0',true)",
        )
        .await;
    }
}

async fn phishing_redirect(mut state: Signal<State>, window: &DesktopContext) {
    use axum::{response::Redirect, routing::get, Router};
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    };
    let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", server.local_addr().unwrap());
    let file = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(
        file.path(),
        format!("url,verified,online\n{origin}/trap,yes,yes\n"),
    )
    .unwrap();
    let db = state.peek().desktop.pages.policy.phishing().clone();
    assert_eq!(db.import(None, file.path()).unwrap(), 1);
    let reached = Arc::new(AtomicBool::new(false));
    let trap = reached.clone();
    let routes = Router::new()
        .route("/go", get(|| async { Redirect::temporary("/trap") }))
        .route(
            "/trap",
            get(move || async move {
                trap.store(true, Ordering::Release);
                "unexpected request"
            }),
        );
    let task = tokio::spawn(async move { axum::serve(server, routes).await.unwrap() });
    let before = state.peek().tabs.active().url.clone();
    state.write().perform(Action::Open(format!("{origin}/go")));
    until(window, "q('.alert')?.title.includes('phishing list')").await;
    assert!(!state.read().tabs.active().loading);
    assert_eq!(state.read().tabs.active().url, before);
    assert_eq!(evaluate(state, "location.href").await, before);
    until(
        window,
        &format!("q('.omni-input').value==={}", serde_json::json!(before)),
    )
    .await;
    assert!(!reached.load(Ordering::Acquire));
    task.abort();
}

async fn isolated_tabs(mut state: Signal<State>, url: &str) {
    *STEP.lock().unwrap() = "disposable website storage and form protection".into();
    let desktop = state.read().desktop.clone();
    let saved = desktop.session();
    let original = state.read().tabs.active().id;
    let history = desktop.db.history(100).unwrap().len();
    let private = format!("{url}?disposable-marker");
    let window = state.read().window.clone();
    let mut ids = Vec::new();
    for label in ["first", "second"] {
        state.write().disposable_tab();
        until(&window, "document.activeElement===q('.omni-input')").await;
        state.write().perform(Action::Open(private.clone()));
        tokio::time::timeout(Duration::from_secs(15), async {
            while state.read().tabs.active().loading {
                tokio::time::sleep(Duration::from_millis(30)).await;
            }
        })
        .await
        .unwrap();
        ids.push(state.read().tabs.active().id);
        assert_eq!(
            evaluate(
                state,
                "[document.cookie,localStorage.getItem('account'),typeof RTCPeerConnection]"
            )
            .await,
            serde_json::json!(["", null, "undefined"])
        );
        assert_eq!(
            evaluate(state, "typeof document.body.dataset.extension").await,
            "undefined"
        );
        assert_eq!(
            evaluate(
                state,
                r#"(()=>{
            const db=indexedDB.open('disposable-test',1);
            let fresh=false;
            db.onupgradeneeded=()=>{fresh=true; db.result.createObjectStore('records')};
            db.onsuccess=async()=>{
                db.result.close();
                try {
                    if ('caches' in self) {
                        fresh = fresh && !(await caches.has('disposable-test'));
                        await caches.open('disposable-test');
                    }
                    self.testStores=fresh;
                } catch { self.testStores=false }
            };
            db.onerror=()=>{self.testStores=false};
            return true;
        })()"#
            )
            .await,
            true
        );
        tokio::time::timeout(Duration::from_secs(15), async {
            loop {
                let ready = evaluate(state, "self.testStores ?? null").await;
                if !ready.is_null() {
                    assert_eq!(ready, true);
                    break;
                }
                tokio::time::sleep(Duration::from_millis(40)).await;
            }
        })
        .await
        .unwrap();
        assert_eq!(evaluate(state, &format!("(document.cookie='account={label}; Path=/',localStorage.setItem('account','{label}'),typeof window.__bunCanSleep)")).await, "undefined");
    }
    phishing_redirect(state, &window).await;
    state.write().perform(Action::Activate(ids[0]));
    assert_eq!(
        evaluate(state, "[document.cookie,localStorage.account]").await,
        serde_json::json!(["account=first", "first"])
    );
    assert_eq!(desktop.session(), saved);
    assert_eq!(desktop.db.history(100).unwrap().len(), history);
    assert!(!serde_json::to_string(&desktop.db.session().unwrap())
        .unwrap()
        .contains("disposable-marker"));
    let closed = ids[0];
    for id in ids {
        state.write().perform(Action::Close(id));
    }
    // An address submitted just before the originating tab was closed must
    // never navigate its ordinary replacement.
    state
        .write()
        .event(Event::OpenInTab(closed, private.clone()))
        .unwrap();
    assert_eq!(state.read().tabs.active().id, original);
    assert_eq!(desktop.session(), saved);
    assert_ne!(state.read().tabs.active().url, private);
    assert!(!state.read().closed.contains(&private));
    assert_eq!(
        evaluate(
            state,
            "[document.cookie.includes('account='),localStorage.getItem('account')]"
        )
        .await,
        serde_json::json!([false, null])
    );
    // Test the production discard gate on an ordinary, inactive page.
    let view = state.read().tabs.active_view().unwrap();
    assert_eq!(
        evaluate(
            state,
            "(document.body.appendChild(document.createElement('input')).value='autofill',true)"
        )
        .await,
        true
    );
    state.write().perform(Action::NewTab(None));
    let blank = state.read().tabs.active().id;
    state.write().tabs.toggle_awake(original);
    assert!(state.read().tabs.check_inactive(Duration::ZERO).is_empty());
    state.write().tabs.toggle_awake(original);
    let (id, stamp, rx) = state
        .read()
        .tabs
        .check_inactive(Duration::ZERO)
        .pop()
        .unwrap();
    assert_eq!(view, id);
    assert!(!crate::tabs::form_allows_discard(rx, Duration::from_secs(3)).await);
    assert!(state.read().tabs.page_for(view).is_some());
    state.write().perform(Action::Close(blank));
    assert_eq!(
        evaluate(
            state,
            "(document.querySelector('input').remove(),typeof window.__bunCanSleep==='undefined')"
        )
        .await,
        true
    );
    // A reply from the previous inactive interval cannot discard a refocused tab.
    state.write().perform(Action::NewTab(None));
    let blank = state.read().tabs.active().id;
    state.write().tabs.suspend_checked(id, stamp);
    assert!(state.read().tabs.page_for(view).is_some());
    let (id, stamp, rx) = state
        .read()
        .tabs
        .check_inactive(Duration::ZERO)
        .pop()
        .unwrap();
    assert!(crate::tabs::form_allows_discard(rx, Duration::from_secs(3)).await);
    state.write().tabs.suspend_checked(id, stamp);
    assert!(state.read().tabs.page_for(view).is_none());
    assert!(state
        .read()
        .tabs
        .all()
        .any(|t| t.id == original && t.suspended));
    state.write().perform(Action::Close(blank));
    until(&window,"all('.tab').length===1 && q('.tab-title')?.textContent==='Fixture' && !q('.tab-glyph.spinning')").await;
    assert_ne!(state.read().tabs.active_view(), Some(view));
    assert_eq!(
        evaluate(
            state,
            "(document.body.dispatchEvent(new Event('input',{bubbles:true})),true)"
        )
        .await,
        true
    );
    state.write().perform(Action::NewTab(None));
    let blank = state.read().tabs.active().id;
    let (_, _, rx) = state
        .peek()
        .tabs
        .check_inactive(Duration::ZERO)
        .pop()
        .unwrap();
    assert!(!crate::tabs::form_allows_discard(rx, Duration::from_secs(3)).await);
    state.write().perform(Action::Close(blank));
}

async fn serve_fixture() -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let router = axum::Router::new().route(
        "/",
        axum::routing::get(|| async {
            axum::response::Html("<title>Fixture</title><link rel='icon' type='image/png' href='/site.png'><script src='/ads/cbr.js'></script><p>Bun bun [Й].*🌿</p>")
        }),
    ).route("/receipt",axum::routing::post(|headers:axum::http::HeaderMap, body:String|async move{
        let signed_in=headers.get("cookie").and_then(|v|v.to_str().ok()).is_some_and(|s|s.contains("session=fixture"));
        let payload=if signed_in && body=="number=928" {"POST:928"}else{"invalid"};
        ([("content-disposition","attachment; filename=order.bin")],payload)
    })).route("/site.png",axum::routing::get(||async {
        ([("content-type","image/png")],include_bytes!("../../../../assets/bun-icon-256.png").as_slice())
    }));
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    url
}

pub(super) async fn exercise(mut state: Signal<State>) {
    let url = std::env::var(FIXTURE).unwrap();
    if std::env::var_os(RESUMED).is_some() {
        if state
            .read()
            .desktop
            .db
            .get::<u32>("after_restart")
            .unwrap()
            .is_none()
        {
            return export_restored_session(state).await;
        }
        return restored_controls(state, url).await;
    }
    let win = state.read().window.clone();
    click(&win, ".vault-choice [data-mode=Disabled]").await;
    click(&win, ".welcome-actions .primary").await;
    click(&win, ".new-tab").await;
    until(&win, "all('.tab').length===2").await;
    click(&win, ".tab.active .tab-close").await;
    until(&win, "all('.tab').length===1").await;
    scroll_tabs(state, &win).await;
    click(&win, "button[aria-label='Menu']").await;
    click(&win, ".menu-item:nth-of-type(7)").await;
    click(&win, ".engine-card:nth-of-type(2)").await;
    until(&win, "q('.engine-card:nth-of-type(2).active')").await;
    until(&win,"(q('.set-search-input').value='DoH',q('.set-search-input').dispatchEvent(new Event('input',{bubbles:true})))").await;
    until(&win, "q('.set-title')?.textContent==='Search' && q('[aria-label=\"Secure DNS (DoH)\"]') && !q('.shield-config') && !q('.set-nav-item.active') && all('.set-nav-item').length===8").await;
    until(&win,"(q('.set-search-input').value='sidebar',q('.set-search-input').dispatchEvent(new Event('input',{bubbles:true})))").await;
    until(&win, "q('[aria-label=\"Sidebar width\"]') && q('[aria-label=\"Pin Shield to the sidebar\"]') && !q('[aria-label=\"Toolbar height\"]') && !q('.theme-picker')").await;
    until(&win,"(q('.set-search-input').value='privacy',q('.set-search-input').dispatchEvent(new Event('input',{bubbles:true})))").await;
    until(&win, "q('.network-card') && q('.shield-config') && !q('[aria-label=\"Block third-party cookies\"]') && !q('.privacy-card')").await;
    until(&win,"(q('.set-search-input').value='shield',q('.set-search-input').dispatchEvent(new Event('input',{bubbles:true})))").await;
    until(&win, "q('.shield-widget') && q('[aria-label=\"Block ads & trackers\"]') && !q('.shield-config') && all('.set-group').filter(el=>el.textContent==='Shield').length===2").await;
    until(&win,"(q('.set-search-input').value='zz-no-setting',q('.set-search-input').dispatchEvent(new Event('input',{bubbles:true})))").await;
    until(
        &win,
        "q('.set-empty')?.textContent.includes('zz-no-setting')",
    )
    .await;
    until(&win,"(q('.set-search-input').dispatchEvent(new KeyboardEvent('keydown',{key:'Escape',code:'Escape',bubbles:true,cancelable:true})),true)").await;
    until(
        &win,
        "q('.set-search-input')?.value==='' && all('.set-nav-item').length===8",
    )
    .await;
    until(&win,"(q('.set-search-input').value='omnibox',q('.set-search-input').dispatchEvent(new Event('input',{bubbles:true})))").await;
    until(
        &win,
        "q('.set-row-label')?.textContent==='Focus address field'",
    )
    .await;
    click(&win, ".set-nav-item:nth-of-type(2)").await;
    until(
        &win,
        "q('.set-search-input').value==='' && q('.set-title')?.textContent==='Appearance'",
    )
    .await;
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
            until(
                &win,
                "q('.set-range')?.step==='2' && all('.set-group').length===7",
            )
            .await;
            click(&win, ".finish-card:nth-of-type(3)").await;
            click(&win, ".layout-card:nth-of-type(3)").await;
            until(&win, "q('.shell.side-right') && q('.theme-seg')").await;
        }
        if *section == Section::Privacy {
            until(
                &win,
                "q('.privacy-card .privacy-cols') && q('.shield-config') && q('.network-status')",
            )
            .await;
            network_controls(state, &win).await;
            until(&win, "all('.keep-on-exit input:checked').length===6").await;
            click(&win, ".keep-on-exit input[aria-label='History']").await;
            until(&win, "all('.keep-on-exit input:checked').length===5").await;
            assert!(!state.read().desktop.db.keep_on_exit().unwrap().history);
            click(&win, ".keep-on-exit input[aria-label='History']").await;
            until(&win, "all('.keep-on-exit input:checked').length===6").await;
            password_controls(state, &win).await;
        }
        if *section == Section::Help {
            until(&win, "all('.help-chip').length===15 && all('.help-section').length===15 && all('.help-chip').every((b,i)=>b.textContent===all('.help-section h3')[i]?.textContent) && !q('.set-scroll').textContent.includes('docs.')").await;
            until(&win, "q('#help-report')?.textContent.includes('Copy diagnostics') && !q('#help-report').textContent.includes('profile path')").await;
            until(&win, "q('#help-library')?.textContent.includes('Linux supports cancellation only') && q('#help-shield')?.textContent.includes('added and enabled')").await;
            click(&win, ".help-chip:nth-of-type(13)").await;
            until(
                &win,
                "q('#help-shortcuts .help-card kbd') && q('.set-scroll').scrollTop>0 && q('#help-getting-started') && q('#help-report')",
            )
            .await;
        }
    }
    let report = settings::diagnostics(state).await.unwrap();
    assert!(report.contains(if cfg!(windows) {
        "Engine: WebView2"
    } else {
        "Engine: WebKitGTK"
    }));
    assert!(report.contains("Language: en (en)"));
    assert!(report.contains("Ephemeral: no"));
    assert!(report.contains("Shield: on · 7/7 lists · 0 custom lists"));
    assert!(report.contains("Extensions: 0"));
    assert!(report.contains("User agent: Mozilla/"));
    assert!(!report.contains(state.read().desktop.db.root.to_str().unwrap()));
    #[cfg(target_os = "linux")]
    if isolated_clipboard().is_some() {
        click(&win, ".copy-diagnostics").await;
        until(
            &win,
            "q('.copy-diagnostics')?.textContent==='Diagnostics copied'",
        )
        .await;
        until(
            &win,
            "q('.copy-diagnostics')?.textContent==='Copy diagnostics'",
        )
        .await;
    }
    click(&win, ".set-close").await;
    #[cfg(target_os = "linux")]
    if let Some(clipboard) = isolated_clipboard() {
        until(&win, "!q('.about-actions')").await;
        assert_eq!(clipboard.wait_for_text().unwrap().as_str(), report);
    }
    extension_popup(state, &win).await;
    install_messenger(state);
    click(&win, ".support-corner-btn").await;
    until(&win, "all('.support-qr').length===3 && all('.support-qr').every(img=>img.complete && img.naturalWidth>0)").await;
    until(&win, "q('.support-card:last-child .support-network')?.textContent==='BNB Smart Chain (BEP-20)' && q('.support-card:last-child .support-qr')?.alt.includes('USDT')").await;
    const ADDRESSES: [&str; 3] = [
        "bc1qa3m59rqdjmp9h9tqs0x9xvllm496qlmmkdqf6q",
        "0x1c3845135961be92b7586c32751B729B5d558fa3",
        "0x14a7f48dbc93322d9CcB93B7d79d7Be079a3D2f5",
    ];
    for (index, address) in ADDRESSES.iter().enumerate() {
        let card = format!(".support-card:nth-child({})", index + 1);
        until(
            &win,
            &format!("q('{card} .support-address')?.textContent==='{address}'"),
        )
        .await;
        #[cfg(target_os = "linux")]
        if let Some(clipboard) = isolated_clipboard() {
            click(&win, &format!("{card} .support-copy")).await;
            until(&win, &format!("q('{card} .support-copy.copied')?.textContent==='Copied' && all('.support-copy.copied').length===1")).await;
            assert_eq!(clipboard.wait_for_text().unwrap().as_str(), *address);
        }
    }
    #[cfg(target_os = "linux")]
    if isolated_clipboard().is_some() {
        until(&win, "!q('.support-copy.copied')").await;
    }
    click(&win, ".tab.active .tab-close").await;
    until(&win, "all('.tab').length===1").await;
    #[cfg(target_os = "linux")]
    if let Some(clipboard) = isolated_clipboard() {
        assert_eq!(clipboard.wait_for_text().unwrap().as_str(), ADDRESSES[2]);
    }
    until(&win,&format!("(q('.omni-input').value='{url}',q('.omni-input').dispatchEvent(new Event('input',{{bubbles:true}})))")).await;
    until(&win,&format!("q('.omni-input').value==='{url}' && (q('.omni-input').dispatchEvent(new KeyboardEvent('keydown',{{key:'Enter',code:'Enter',bubbles:true}})),true)")).await;
    until(
        &win,
        "q('.tab-title')?.textContent==='Fixture' && !q('.tab-glyph.spinning')",
    )
    .await;
    sidebar_controls(state, &win).await;
    #[cfg(windows)]
    maximize_page(state, &win).await;
    #[cfg(windows)]
    page_fullscreen(state, &win).await;
    isolated_tabs(state, &url).await;
    menu_over_page(state, &win).await;
    let visible = "document.querySelector('p').getClientRects().length > 0";
    state
        .write()
        .save_preferences(|p| p.custom_filters = "127.0.0.1##p".into());
    assert_eq!(evaluate(state, visible).await, false);
    state.write().toggle_shield();
    assert_eq!(evaluate(state, visible).await, true);
    state.write().toggle_shield();
    assert_eq!(evaluate(state, visible).await, false);
    state.write().save_preferences(|p| p.custom_filters.clear());
    assert_eq!(evaluate(state, visible).await, true);
    let report = settings::diagnostics(state).await.unwrap();
    assert!(report.contains("Extensions: 2 (Counter, Messenger)"));
    assert!(!report.contains(&url));
    assert_eq!(
        evaluate(state, "document.body.dataset.extension").await,
        "local"
    );
    click(&win, ".ext-tool-btn[aria-label='Messenger']").await;
    until(
        &win,
        "!q('.extension-panel') && all('.tab').length===2 && q('.backdrop')",
    )
    .await;
    click(&win, ".tab.active .tab-close").await;
    until(&win, "all('.tab').length===1 && !q('.backdrop')").await;
    assert_eq!(
        evaluate(state, "document.body.dataset.message").await,
        r#"local " message"#
    );
    until(&win,"(q('.tab.active').dispatchEvent(new MouseEvent('contextmenu',{bubbles:true,cancelable:true})),true)").await;
    until(&win,"q('.tab-menu-item')?.textContent==='Open in new window' && q('.tab-menu-item:last-child')?.textContent==='Add page to favorites'").await;
    click(&win, ".tab-menu-item:last-child").await;
    until(
        &win,
        "!q('.tab-menu') && q(\"button[title='Remove bookmark']\")",
    )
    .await;
    click(&win, "button[title='Remove bookmark']").await;
    click(&win, ".bookmarks-corner-btn").await;
    until(
        &win,
        "q('.bm-empty span') && all('.bm-empty span,.bm-panel').every(e=>e.clientWidth>0 && e.scrollWidth<=e.clientWidth)",
    )
    .await;
    click(&win, ".popup-layer").await;
    click(&win, "button[aria-label='Bookmark this page']").await;
    until(&win,"(q('.bookmarks-corner-btn').dispatchEvent(new PointerEvent('pointerenter',{pointerType:'mouse'})),true)").await;
    until(&win, "q('.bm-panel')").await;
    until(&win,"(q('.bookmarks-corner-btn').dispatchEvent(new PointerEvent('pointerleave',{pointerType:'mouse'})),q('.popup-wrap').dispatchEvent(new PointerEvent('pointerenter',{pointerType:'mouse'})),true)").await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    until(&win,"(q('.bm-panel') && (q('.popup-wrap').dispatchEvent(new PointerEvent('pointerleave',{pointerType:'mouse'})),true))").await;
    until(&win, "!q('.bm-panel')").await;
    until(&win,"(q('.bookmarks-corner-btn').dispatchEvent(new PointerEvent('pointerenter',{pointerType:'mouse'})),true)").await;
    until(
        &win,
        "q('.bookmarks-corner-btn.hover-open') && q('.bm-panel')",
    )
    .await;
    click(&win, ".bookmarks-corner-btn").await;
    until(
        &win,
        "q('.shell[inert]') && !q('.bookmarks-corner-btn.hover-open') && q('.bm-panel')",
    )
    .await;
    until(
        &win,
        "q('.bm-tile .bm-icon img') && q('.bm-name').textContent==='Fixture'",
    )
    .await;
    reorder_bookmarks(state, &win).await;
    until(&win,"(q('.bm-tile').dispatchEvent(new MouseEvent('contextmenu',{bubbles:true,cancelable:true})),true)").await;
    until(&win, "q('.bm-context-item')===document.activeElement").await;
    key(&win, "ArrowDown", ".bm-context-item.danger").await;
    key(&win, "Escape", ".bm-tile").await;
    until(&win, "!q('.bm-context') && q('.bm-panel')").await;
    let original = state.read().tabs.active().id;
    click(&win, ".bm-tile").await;
    until(&win, "!q('.bm-panel') && all('.tab').length===2 && q('.tab.active .tab-title')?.textContent==='Fixture' && !q('.tab-glyph.spinning')").await;
    assert_ne!(state.read().tabs.active().id, original);
    // Keep the WebView's protection against multiple automatic downloads.
    // Each test document initiates exactly one download.
    page_download(state, &win, true).await;
    click(&win, ".tab.active .tab-close").await;
    until(&win, "all('.tab').length===1").await;
    assert_eq!(state.read().tabs.active().id, original);
    #[cfg(windows)]
    minimize_and_restore(state, &win).await;
    find_controls(state, &win).await;
    for (item, selector) in [
        (3, ".lib-row.compact"),
        (4, ".library-grow"),
        (5, ".ext-head-actions"),
    ] {
        click(&win, "button[aria-label='Menu']").await;
        click(&win, &format!(".menu-item:nth-of-type({item})")).await;
        until(&win, &format!("q('{selector}')")).await;
        if item == 3 {
            until(&win, "q('.lib-group')?.textContent==='Today' && q('.lib-main')?.title===q('.lib-url')?.textContent && q('button[aria-label=\"Remove from history\"]')").await;
            // Exercise a full history without touching the persistent test profile.
            state.write().history = (0..4000)
                .map(|i| HistoryEntry {
                    url: format!("https://history.test/{i}"),
                    title: format!("Visit {i}"),
                    visited_at: bun_transfer::unix_now(),
                })
                .collect();
            until(
                &win,
                "all('.lib-row.compact').length===100 && q('.history-more')",
            )
            .await;
            click(&win, ".history-more").await;
            until(&win, "all('.lib-row.compact').length===200").await;
            until(&win,"(q('.library-search').value='visit 3999',q('.library-search').dispatchEvent(new Event('input',{bubbles:true})),true)").await;
            until(&win,"all('.lib-row.compact').length===1 && q('.lib-main').title==='https://history.test/3999' && !q('.history-more')").await;
        }
        if item == 4 {
            until(&win, "q('.download-meta .lib-url')?.textContent.includes('local (1).txt') && q('.download-meta').textContent.includes('9 B')").await;
        }
        click(&win, ".library-window .panel-close").await;
    }
    until(&win, "!q('.library-window')").await;
    page_download(state, &win, false).await;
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
    let sites = desktop.pages.capture_sites(true).await.unwrap();
    assert_eq!(sites.local_storage[origin][0].1, "restored");
    assert!(sites.cookies.iter().any(|c| c.name == "bun"));
    let pass = "fixture password";
    let bytes = desktop
        .db
        .export_with_sites(&desktop.session(), true, Some(pass), &sites)
        .unwrap();
    assert_eq!(evaluate(state,"(localStorage.removeItem('test'),document.cookie='bun=; Max-Age=0; Path=/',[localStorage.getItem('test'),document.cookie])").await,serde_json::json!([null,""]));
    *STEP.lock().unwrap() = "preview snapshot".into();
    let path = desktop.db.root.join("snapshot.bun");
    std::fs::write(&path, bytes).unwrap();
    let ask = state.read().settings.downloads_ask;
    state.write().save_preferences(|p| p.downloads_ask = !ask);
    state.write().show(Panel::Settings(Section::Transfer));
    until(
        &win,
        "all('.transfer-block button').some(b=>b.textContent==='Import snapshot…' && !b.disabled)",
    )
    .await;
    click(&win, ".export-key").await;
    until(&win, "q('.transfer-banner-text')?.textContent.startsWith('Settings key saved: 2 tabs') && q('.transfer-banner-path')?.title.endsWith('settings.bun')").await;
    click(&win, ".set-close").await;
    until(&win, "!q('.set-close')").await;
    state.write().show(Panel::Settings(Section::Transfer));
    until(
        &win,
        "q('.transfer-banner-path')?.title.endsWith('settings.bun')",
    )
    .await;
    click(&win, ".import-key").await;
    until(&win, "q('.transfer-file')?.title.endsWith('settings.bun') && q('.transfer-preview .set-status')?.textContent.startsWith('Bun ') && ['UTC','Tabs: 2','Paused sites:', 'Bookmarks', 'Sidebar right'].every(s=>q('.transfer-meta')?.textContent.includes(s)) && q('.transfer-tabs')?.textContent.includes('Fixture')").await;
    until(&win, "all('.transfer-options input[type=checkbox]').length===3 && q('.transfer-radio input')?.checked").await;
    click(&win, ".transfer-preview .cancel").await;
    until(&win, "!q('.transfer-preview') && q('.transfer-banner-close[aria-label=\"Dismiss notification\"]')").await;
    click(&win, ".transfer-banner-close").await;
    until(&win, "!q('.transfer-banner')").await;
    click(&win, ".import-snapshot").await;
    until(&win, "q('.transfer-preview .transfer-file')?.textContent==='snapshot.bun' && q('.transfer-preview .set-status')?.textContent==='encrypted' && !q('.transfer-tab')").await;
    click(&win, ".transfer-preview .cancel").await;
    until(&win, "!q('.transfer-preview')").await;
    assert!(!desktop.db.root.join("backups").exists());
    click(&win, ".import-snapshot").await;
    until(&win, "q('.transfer-preview .unlock')").await;
    // The preview and commit must refer to the same bytes even if the
    // selected file is moved after the picker closes.
    std::fs::remove_file(path).unwrap();
    until(&win,"(q('.unlock').value='wrong',q('.unlock').dispatchEvent(new Event('input',{bubbles:true})))").await;
    click(&win, ".transfer-preview .primary").await;
    until(&win,"q('.transfer-error')?.textContent.includes('Wrong password or corrupted snapshot') && q('.unlock')?.value==='' && !q('.transfer-tab')").await;
    assert_ne!(desktop.db.settings().unwrap().downloads_ask, ask);
    assert!(!desktop.db.root.join("backups").exists());
    until(&win, &format!("(q('.unlock').value='{pass}',q('.unlock').dispatchEvent(new Event('input',{{bubbles:true}})))")).await;
    until(&win,"(q('.unlock').dispatchEvent(new KeyboardEvent('keydown',{key:'Enter',code:'Enter',bubbles:true,cancelable:true})),true)").await;
    until(&win,"q('.transfer-preview .transfer-meta')?.textContent.includes('Tabs: 2') && q('.transfer-tabs')?.textContent.includes('Fixture') && !q('.unlock')").await;
    until(
        &win,
        "q('.transfer-preview .primary')?.textContent==='Import & restart'",
    )
    .await;
    click(&win, ".transfer-preview .primary").await;
    until(
        &win,
        "q('.transfer-preview .danger:disabled') && q('.backup-password')",
    )
    .await;
    assert!(!state.read().tabs.active().suspended);
    assert_ne!(desktop.db.settings().unwrap().downloads_ask, ask);
    assert!(!desktop.db.root.join("backups").exists());
    {
        let _import = desktop.transferring.try_lock().unwrap();
        state
            .write()
            .request_download(url.clone(), "during-import.txt".into(), None, None);
        assert!(state.read().error.contains("Finish the profile transfer"));
        assert!(!desktop.downloads.busy());
        state.write().error.clear();
    }
    desktop
        .db
        .put("before_restart", &std::process::id())
        .unwrap();
    desktop.db.put("expected_ask", &ask).unwrap();
    until(
        &win,
        "q('.transfer-preview .danger')?.textContent==='Confirm: replace profile & restart'",
    )
    .await;
    until(&win,"(q('.backup-password').value='recovery password',q('.backup-password').dispatchEvent(new Event('input',{bubbles:true})))").await;
    click(&win, ".transfer-preview .danger").await;
    *STEP.lock().unwrap() = "restart after import".into();
    until(&win, "q('.transfer-error') || q('.transfer-banner.ok')").await;
    panic!("import did not restart Bun");
}

async fn export_restored_session(mut state: Signal<State>) {
    let desktop = state.read().desktop.clone();
    desktop
        .db
        .put("after_restart", &std::process::id())
        .unwrap();
    let ask = desktop.db.get::<bool>("expected_ask").unwrap().unwrap();
    let win = state.read().window.clone();
    until(&win, "q('.transfer-banner.ok')?.textContent.includes('before-import-') && !q('.transfer-preview')").await;
    assert_eq!(desktop.db.settings().unwrap().downloads_ask, ask);
    click(&win, ".set-close").await;
    until(&win, "!q('.set-close')").await;
    state.write().show(Panel::Settings(Section::Transfer));
    until(
        &win,
        "q('.transfer-banner-text')?.textContent.includes('before-import-')",
    )
    .await;
    click(&win, ".transfer-banner-close").await;
    until(&win, "!q('.transfer-banner')").await;
    until(&win, "q('.transfer-block .transfer-password-row') && all('.transfer-block .set-row-hint').some(e=>e.textContent.includes('closes and reopens'))").await;
    tokio::time::timeout(Duration::from_secs(30), async {
        while desktop.session().windows.len() != 2 {
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
    })
    .await
    .expect("two restored windows for export");
    assert!(state.read().tabs.active().suspended);
    // A competing edit must abort the restart without replacing the user's
    // previous archive. Wait for the export to actually acquire its guard.
    let archive = desktop.db.root.join("snapshot.bun");
    std::fs::write(&archive, b"previous archive").unwrap();
    until(&win,"(q('.transfer-input').value='first attempt',q('.transfer-input').dispatchEvent(new Event('input',{bubbles:true})))").await;
    click(&win, ".export-snapshot").await;
    tokio::time::timeout(Duration::from_secs(10), async {
        while desktop.transferring.try_lock().is_ok() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("snapshot export started");
    desktop.db.put("concurrent_edit", &true).unwrap();
    until(
        &win,
        "q('.transfer-error')?.textContent.includes('profile changed')",
    )
    .await;
    assert!(
        std::fs::read(&archive).unwrap() == b"previous archive",
        "failed export overwrote the previous snapshot"
    );
    assert!(desktop
        .db
        .get::<Vec<u8>>("resume_transfer")
        .unwrap()
        .is_none());
    until(&win,"(q('.transfer-input').value='second password',q('.transfer-input').dispatchEvent(new Event('input',{bubbles:true})))").await;
    until(&win, "!q('.export-snapshot').disabled").await;
    click(&win, ".export-snapshot").await;
    until(&win, "!q('.transfer-error')").await;
    until(&win, "q('.transfer-error') || q('.transfer-banner.ok')").await;
    panic!("export did not restart Bun");
}

async fn restored_controls(mut state: Signal<State>, url: String) {
    let desktop = state.read().desktop.clone();
    desktop.db.put("after_export", &std::process::id()).unwrap();
    let win = state.read().window.clone();
    let origin = url.trim_end_matches('/');
    until(&win, "q('.transfer-banner-text')?.textContent.startsWith('Full snapshot saved:') && q('.transfer-banner-path')?.title.endsWith('snapshot.bun')").await;
    click(&win, ".transfer-banner-close").await;
    until(&win, "!q('.transfer-banner')").await;
    click(&win, ".set-close").await;
    until(&win, "!q('.set-close')").await;
    *STEP.lock().unwrap() = "activate restored tab".into();
    assert!(state.read().tabs.active().suspended);
    // Saving a second snapshot before waking a tab must preserve the import.
    let waiting = desktop.pages.capture_sites(true).await.unwrap();
    assert_eq!(
        waiting.local_storage[origin],
        [("test".to_owned(), "restored".to_owned())]
    );
    assert!(waiting
        .cookies
        .iter()
        .any(|c| c.name == "bun" && c.value == "private"));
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
    *STEP.lock().unwrap() = "read restored storage and retry a rejected write".into();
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
    assert_eq!(
        desktop
            .pages
            .capture_sites(true)
            .await
            .unwrap()
            .local_storage[origin][0]
            .1,
        "retry"
    );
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
    split_controls(state, &win, &url).await;
    state.write().show(Panel::Settings(Section::Privacy));
    click(&win, ".keep-on-exit input[aria-label='Cookies']").await;
    until(
        &win,
        "q('.keep-on-exit input[aria-label=\"Cookies\"]:not(:checked)')",
    )
    .await;
    assert!(!desktop.db.keep_on_exit().unwrap().cookies);
    click(&win, ".keep-on-exit input[aria-label='Passwords']").await;
    until(&win, "q('.keep-on-exit input[aria-label=\"Passwords\"]:not(:checked)') && q('.keep-on-exit').textContent.includes('Synced logins may return')").await;
    assert!(!desktop.db.keep_on_exit().unwrap().passwords);
    click(&win, ".set-close").await;
    until(&win, "!q('.set-close')").await;
    // Leave a real disposable view open until the native loop exits. There
    // may be no next event in which to finish a background deletion.
    state.write().disposable_tab();
    state
        .write()
        .perform(Action::Open(format!("{url}?exit-marker")));
    assert!(state.read().tabs.active_view().is_some());
    assert!(state
        .peek()
        .tabs
        .is_disposable(state.peek().tabs.active().id));
    let ui = state.read();
    assert!(ui.error.is_empty(), "{}", ui.error);
    // The last desktop has two real windows. An update must preserve both.
    ui.save_window().unwrap();
    let before = ui.desktop.session();
    assert_eq!(before.windows.len(), 2);
    super::updates::install(&ui, false, || panic!("cancelled install launched")).unwrap();
    assert!(super::updates::install(&ui, true, || anyhow::bail!("cannot start")).is_err());
    {
        let _transfer = ui.desktop.transferring.try_lock().unwrap();
        assert!(super::updates::install(&ui, true, || panic!("transfer in progress")).is_err());
    }
    let mut started = false;
    super::updates::install(&ui, true, || {
        assert_eq!(ui.desktop.db.session()?.unwrap(), before);
        started = true;
        Ok(())
    })
    .unwrap();
    assert!(started);
    assert!(super::updates::install(&ui, true, || panic!("duplicate install")).is_err());
    ui.desktop.db.put("controls_verified", &true).unwrap();
    drop(ui);
    tokio::time::sleep(Duration::from_secs(8)).await;
    panic!("successful installer launch left the old browser running");
}
