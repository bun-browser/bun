//! Windows experiment: a native menu and one local document, with no UI WebView.
//! Keep TrySuspend separate from the shipping browser's low-memory policy.
#[cfg(not(windows))]
fn main() {
    eprintln!("This experiment requires Windows WebView2.");
}

#[cfg(windows)]
fn main() -> anyhow::Result<()> {
    use anyhow::ensure;
    use dioxus_desktop::{
        muda::{Menu, MenuEvent, MenuItem},
        tao::{
            dpi::{LogicalSize, PhysicalPosition, PhysicalSize},
            event::{Event, WindowEvent},
            event_loop::{ControlFlow, EventLoopBuilder},
            platform::{run_return::EventLoopExtRunReturn, windows::WindowExtWindows},
            window::WindowBuilder,
        },
    };
    use std::time::{Duration, Instant};
    use webview2_com::{
        Microsoft::Web::WebView2::Win32::ICoreWebView2_3, TrySuspendCompletedHandler,
    };
    use windows::core::{Interface, BOOL};
    use wry::{
        NewWindowResponse, PageLoadEvent, WebContext, WebViewBuilder, WebViewBuilderExtWindows,
        WebViewExtWindows,
    };

    enum Action {
        Reload,
        Fill,
        Suspend,
        Suspended(bool),
        Resume,
        Checked(bool),
    }
    let args: Vec<_> = std::env::args().skip(1).collect();
    let check = args.iter().any(|a| a == "--suspend-check");
    let fixture = args.windows(2).find(|p| p[0] == "--").map(|p| p[1].clone());
    if let Some(url) = &fixture {
        let url = url::Url::parse(url)?;
        ensure!(
            url.scheme() == "http"
                && url.host_str() == Some("127.0.0.1")
                && url.path() == "/start"
                && !check,
            "Only the local idle benchmark is supported"
        );
    }
    let mut events = EventLoopBuilder::<Action>::with_user_event().build();
    let window = WindowBuilder::new()
        .with_title("Bun · Native shell experiment")
        .with_inner_size(LogicalSize::new(1080., 720.))
        .build(&events)?;
    let reload = MenuItem::new("Reload", true, None);
    let suspend = MenuItem::new("Suspend", true, None);
    let resume = MenuItem::new("Resume", false, None);
    let menu = Menu::with_items(&[&reload, &suspend, &resume])?;
    // SAFETY: attach and detach on the thread that owns the window.
    unsafe {
        menu.init_for_hwnd(window.hwnd())?;
    }
    let menu_events = events.create_proxy();
    let ids = [
        reload.id().clone(),
        suspend.id().clone(),
        resume.id().clone(),
    ];
    MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
        let action = if event.id == ids[0] {
            Action::Reload
        } else if event.id == ids[1] {
            Action::Suspend
        } else if event.id == ids[2] {
            Action::Resume
        } else {
            return;
        };
        let _ = menu_events.send_event(action);
    }));
    let temp;
    let root = if let Some(location) = args.windows(2).find(|p| p[0] == "--profile-dir") {
        std::path::Path::new(&location[1])
    } else {
        temp = tempfile::tempdir()?;
        temp.path()
    };
    let mut context = WebContext::new(Some(root.join("native-probe")));
    let bounds = |size: PhysicalSize<u32>| wry::Rect {
        position: PhysicalPosition::new(0, 0).into(),
        size: size.into(),
    };
    let loaded = events.create_proxy();
    let allowed = fixture.clone();
    let builder = WebViewBuilder::new_with_web_context(&mut context)
        .with_additional_browser_args(bun_browser::engine::WEBVIEW_ARGS)
        .with_bounds(bounds(window.inner_size()))
        .with_navigation_handler(move |url| {
            // WebView2 reports NavigateToString as a data URL.
            url == "about:blank"
                || allowed.as_ref() == Some(&url)
                || (allowed.is_none() && url.starts_with("data:text/html;charset=utf-8;base64,"))
        })
        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
        .with_download_started_handler(|_, _| false)
        .with_devtools(false)
        .with_on_page_load_handler(move |event, _| {
            if check && matches!(event, PageLoadEvent::Finished) {
                let _ = loaded.send_event(Action::Fill);
            }
        });
    let builder = if let Some(url) = fixture {
        builder.with_url(url)
    } else {
        builder.with_html(
            r#"<!doctype html><meta charset="utf-8"><title>Local test</title>
            <label>Temporary text <input id="draft"></label>"#,
        )
    };
    let web = builder.build_as_child(&window)?;
    let controller = web.webview().cast::<ICoreWebView2_3>()?;
    let deadline = Instant::now() + Duration::from_secs(20);
    let proxy = events.create_proxy();
    let mut passed = false;
    let mut failure = None;
    events.run_return(|event, _, flow| {
        *flow = if check {
            ControlFlow::WaitUntil(deadline)
        } else {
            ControlFlow::Wait
        };
        if check && Instant::now() >= deadline {
            *flow = ControlFlow::Exit;
            return;
        }
        let result = (|| -> anyhow::Result<()> {
            match event {
                Event::WindowEvent {
                    event: WindowEvent::CloseRequested,
                    ..
                } => *flow = ControlFlow::Exit,
                Event::WindowEvent {
                    event: WindowEvent::Resized(size),
                    ..
                } => web.set_bounds(bounds(size))?,
                Event::UserEvent(Action::Reload) => web.reload()?,
                Event::UserEvent(Action::Fill) => {
                    let done = proxy.clone();
                    web.evaluate_script_with_callback(
                        "(document.getElementById('draft').value='retained',true)",
                        move |v| {
                            let _ = done.send_event(if v == "true" {
                                Action::Suspend
                            } else {
                                Action::Checked(false)
                            });
                        },
                    )?;
                }
                Event::UserEvent(Action::Suspend) => {
                    suspend.set_enabled(false);
                    reload.set_enabled(false);
                    web.set_visible(false)?;
                    let done = proxy.clone();
                    let handler =
                        TrySuspendCompletedHandler::create(Box::new(move |status, ok| {
                            let _ = done.send_event(Action::Suspended(status.is_ok() && ok));
                            Ok(())
                        }));
                    // SAFETY: WebView2 owns the callback and remains on its GUI apartment.
                    unsafe {
                        controller.TrySuspend(&handler)?;
                    }
                }
                Event::UserEvent(Action::Suspended(ok)) => {
                    let mut suspended = BOOL::default();
                    // SAFETY: synchronous out parameter on the GUI apartment.
                    unsafe {
                        controller.IsSuspended(&mut suspended)?;
                    }
                    ensure!(ok && suspended.as_bool(), "WebView2 declined suspension");
                    resume.set_enabled(true);
                    if check {
                        let _ = proxy.send_event(Action::Resume);
                    }
                }
                Event::UserEvent(Action::Resume) => {
                    // SAFETY: called on the same thread that built the WebView.
                    unsafe {
                        controller.Resume()?;
                    }
                    web.set_visible(true)?;
                    resume.set_enabled(false);
                    reload.set_enabled(true);
                    suspend.set_enabled(true);
                    if check {
                        let done = proxy.clone();
                        web.evaluate_script_with_callback(
                            "document.getElementById('draft').value==='retained'",
                            move |v| {
                                let _ = done.send_event(Action::Checked(v == "true"));
                            },
                        )?;
                    }
                }
                Event::UserEvent(Action::Checked(ok)) => {
                    passed = ok;
                    *flow = ControlFlow::Exit;
                }
                _ => {}
            }
            Ok(())
        })();
        if let Err(e) = result {
            failure = Some(e);
            *flow = ControlFlow::Exit;
        }
    });
    // SAFETY: the native menu still belongs to this window.
    unsafe {
        menu.remove_for_hwnd(window.hwnd())?;
    }
    if let Some(error) = failure {
        return Err(error);
    }
    if check {
        ensure!(passed, "suspension check timed out or the form changed");
        println!("TrySuspend and Resume preserved the local form");
    }
    Ok(())
}
