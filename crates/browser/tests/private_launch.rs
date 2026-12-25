//! Launch the actual private binary without an automation bridge. This test
//! owns the SOCKS listener. No connection is forwarded off the test machine.
#![cfg(any(windows, target_os = "linux"))]

use std::{path::Path, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
    process::Command,
    time::timeout,
};
#[cfg(windows)]
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM},
    UI::WindowsAndMessaging::*,
};

#[cfg(windows)]
unsafe extern "system" fn close_window(hwnd: HWND, data: LPARAM) -> i32 {
    let target = &mut *(data as *mut (u32, bool));
    let mut owner = 0;
    GetWindowThreadProcessId(hwnd, &mut owner);
    if owner == target.0 && IsWindowVisible(hwnd) != 0 {
        let mut title = [0u16; 80];
        let n = GetWindowTextW(hwnd, title.as_mut_ptr(), title.len() as i32);
        // Tao also creates an untitled message target on the GUI thread.
        if n != 3 || title[..3] != [66, 117, 110] {
            return 1;
        }
        target.1 |= PostMessageW(hwnd, WM_CLOSE, 0, 0) != 0;
    }
    1
}

#[derive(Debug, PartialEq)]
enum Probe {
    Other,
    Verified,
    Denied,
}

async fn respond(mut socket: TcpStream, direct_port: u16) -> std::io::Result<Probe> {
    assert_eq!(socket.read_u8().await?, 5);
    let mut methods = vec![0; socket.read_u8().await? as usize];
    socket.read_exact(&mut methods).await?;
    socket.write_all(&[5, 0]).await?;
    let mut header = [0; 4];
    socket.read_exact(&mut header).await?;
    assert_eq!(header[..3], [5, 1, 0]);
    let host = match header[3] {
        1 => {
            assert_eq!(socket.read_u32().await?, 0x7f000001);
            b"127.0.0.1".to_vec()
        }
        3 => {
            let mut host = vec![0; socket.read_u8().await? as usize];
            socket.read_exact(&mut host).await?;
            host
        }
        _ => panic!("unexpected SOCKS address type"),
    };
    let port = socket.read_u16().await?;
    if host == b"127.0.0.1" && port == direct_port {
        // A proxy policy denial must never result in a direct retry.
        socket.write_all(&[5, 2, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
        return Ok(Probe::Denied);
    }
    if host != b"private-test.invalid" {
        // A daily list update may run on slower test machines.
        return Ok(Probe::Other);
    }
    assert_eq!(header[3], 3, "expected remote DNS");
    assert_eq!(port, 80);
    socket.write_all(&[5, 0, 0, 1, 127, 0, 0, 1, 0, 0]).await?;
    let mut socket = BufReader::new(socket);
    let mut line = String::new();
    socket.read_line(&mut line).await?;
    let request = line.clone();
    let done = line.starts_with("GET /verified ");
    let (mut dnt, mut gpc) = (false, false);
    loop {
        line.clear();
        if socket.read_line(&mut line).await? == 0 || line == "\r\n" {
            break;
        }
        let header = line.trim_end().to_ascii_lowercase();
        dnt |= header == "dnt: 1";
        gpc |= header == "sec-gpc: 1";
        assert!(
            !header.starts_with("referer:"),
            "referrer on {}: {}",
            request.trim(),
            line.trim()
        );
    }
    if done || request.starts_with("GET / ") || request.starts_with("GET /document ") {
        assert!(dnt && gpc, "missing privacy headers on {request}");
    }
    let mut mime = "text/html";
    let body = if request.starts_with("GET / ") {
        // On WebView2 a SharedWorker uses a different request source than the
        // document. Its requests also have to pass through the privacy filter.
        let verify = if cfg!(windows) {
            "fetch('/document').then(()=>{window.worker=new SharedWorker('/probe.js');worker.port.onmessage=finish;});"
        } else {
            "fetch('/verified').then(finish);"
        };
        format!(
            r#"<script>
        if (typeof RTCPeerConnection === 'undefined' && !document.cookie && !localStorage.length) {{
            document.cookie='fixture=private';
            localStorage.test='temporary';
            const finish=()=>location.href='http://127.0.0.1:{direct_port}/denied';
            {verify}
        }}
        </script>"#
        )
    } else if request.starts_with("GET /probe.js ") {
        mime = "text/javascript";
        "onconnect=e=>fetch('/verified').then(()=>e.ports[0].postMessage(true));".into()
    } else {
        String::new()
    };
    socket.get_mut().write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).as_bytes()).await?;
    Ok(if done { Probe::Verified } else { Probe::Other })
}

fn remaining(root: &Path) -> bool {
    root.read_dir()
        .unwrap()
        .flatten()
        .any(|e| e.file_name().to_string_lossy().starts_with("bun-private-"))
}

#[tokio::test]
async fn private_process_enforces_remote_dns_and_cleans_up() {
    let dir = tempfile::tempdir().unwrap();
    let profile = dir.path().join("regular");
    std::fs::create_dir(&profile).unwrap();
    let proxy = TcpListener::bind("127.0.0.1:9050")
        .await
        .expect("test needs free loopback port 9050");
    let direct = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let direct_port = direct.local_addr().unwrap().port();
    let exe = std::env::var_os("BUN_TEST_BINARY")
        .unwrap_or_else(|| env!("CARGO_BIN_EXE_bun-browser").into());
    let mut child = Command::new(exe)
        .env("TEMP", dir.path())
        .env("TMP", dir.path())
        .env_remove("BUN_TOR_DIR")
        .env("TMPDIR", dir.path())
        .env("XDG_DATA_HOME", &profile)
        .env("XDG_CACHE_HOME", &profile)
        .env("WEBVIEW2_USER_DATA_FOLDER", &profile)
        .env("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS", "--no-proxy-server")
        .args(["--ephemeral", "http://private-test.invalid/"])
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut work = tokio::task::JoinSet::new();
    timeout(Duration::from_secs(120), async {
        let (mut verified, mut denied) = (false, false);
        while !verified || !denied {
            tokio::select! {
                _=direct.accept()=>panic!("private navigation bypassed SOCKS"),
                connection=proxy.accept()=>{work.spawn(respond(connection.unwrap().0, direct_port));}
                Some(result)=work.join_next(),if !work.is_empty()=>{
                    match result.unwrap().unwrap_or(Probe::Other) {
                        Probe::Verified => verified = true,
                        Probe::Denied => denied = true,
                        Probe::Other => {}
                    }
                }
                status=child.wait()=>panic!("browser exited early: {status:?}"),
            }
        }
    })
    .await
    .expect("private page did not confirm isolation");
    drop(proxy);
    assert!(
        timeout(Duration::from_secs(2), direct.accept())
            .await
            .is_err(),
        "direct fallback after SOCKS denial"
    );
    assert!(remaining(dir.path()));
    assert_eq!(profile.read_dir().unwrap().count(), 0);
    let root = dir
        .path()
        .read_dir()
        .unwrap()
        .flatten()
        .find(|e| e.file_name().to_string_lossy().starts_with("bun-private-"))
        .unwrap()
        .path()
        .join("data");
    for name in ["bun.sqlite3", "vault.sqlite3", "history.json"] {
        assert!(!root.join(name).exists());
    }
    #[cfg(target_os = "linux")]
    {
        // Simulate abnormal exit. Run the same recovery scanner in a separate
        // process so other tests' environment and GTK roots stay unchanged.
        child.kill().await.unwrap();
        assert!(remaining(dir.path()));
        let status = Command::new(std::env::current_exe().unwrap())
            .env("TMPDIR", dir.path())
            .env("BUN_TEST_REAP", dir.path())
            .args(["--exact", "recover_abandoned_private_directory"])
            .status()
            .await
            .unwrap();
        assert!(status.success());
    }
    #[cfg(windows)]
    {
        // The content WebView may finish before the shell's first paint.
        let mut target = (child.id().unwrap(), false);
        timeout(Duration::from_secs(10), async {
            while !target.1 {
                // SAFETY: EnumWindows runs the callback synchronously. The child
                // is still running, and the borrowed tuple outlives each call.
                unsafe {
                    EnumWindows(
                        Some(close_window),
                        std::ptr::from_mut(&mut target) as LPARAM,
                    );
                }
                if !target.1 {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
            }
        })
        .await
        .expect("no visible private window");
        let status = timeout(Duration::from_secs(35), child.wait())
            .await
            .unwrap()
            .unwrap();
        assert!(status.success());
    }
    assert!(!remaining(dir.path()));
    assert_eq!(profile.read_dir().unwrap().count(), 0);
}

#[cfg(target_os = "linux")]
#[test]
fn recover_abandoned_private_directory() {
    if let Some(dir) = std::env::var_os("BUN_TEST_REAP") {
        assert_eq!(std::env::temp_dir(), Path::new(&dir));
        bun_browser::isolation::cleanup_abandoned();
    }
}
