//! Optional, explicitly configured Tor Expert Bundle. WebViews only see the
//! relay we own, so a failed helper cannot switch the profile to direct mode.
use anyhow::{ensure, Context, Result};
use std::{net::Ipv4Addr, path::Path, process::Stdio};
use tokio::{
    io::{AsyncBufReadExt, BufReader},
    net::{TcpListener, TcpStream},
    process::Command,
    sync::watch,
    task::{JoinHandle, JoinSet},
};

pub(super) type Status = std::result::Result<u8, String>;
type Relay = (u16, watch::Receiver<Status>, JoinHandle<()>);

fn reserve() -> Result<u16> {
    Ok(std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?
        .local_addr()?
        .port())
}

pub(super) fn helper(dir: &Path, profile: &Path) -> Result<(Command, u16)> {
    ensure!(dir.is_absolute(), "BUN_TOR_DIR must be absolute");
    let exe = dir.join(if cfg!(windows) { "tor.exe" } else { "tor" });
    ensure!(
        exe.is_file() && dir.join("geoip").is_file() && dir.join("geoip6").is_file(),
        "BUN_TOR_DIR requires Tor, geoip and geoip6"
    );
    let work = profile.join("tor");
    std::fs::create_dir_all(&work)?;
    let port = reserve()?;
    let mut command = Command::new(exe);
    // Read an empty configuration from stdin. Never run a command or load
    // a torrc from imported settings, a profile directory or the working tree.
    command
        .current_dir(work)
        .args([
            "-f",
            "-",
            "--DataDirectory",
            "data",
            "--ClientOnly",
            "1",
            "--SafeLogging",
            "1",
            "--AvoidDiskWrites",
            "1",
            "--Log",
            "notice stdout",
            "--MaxMemInQueues",
            "32 MB",
            "--SocksPort",
        ])
        .arg(format!("127.0.0.1:{port}"))
        .arg("--GeoIPFile")
        .arg(dir.join("geoip"))
        .arg("--GeoIPv6File")
        .arg(dir.join("geoip6"))
        .arg("--__OwningControllerProcess")
        .arg(std::process::id().to_string());
    #[cfg(windows)]
    command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    #[cfg(target_os = "linux")]
    command.env("LD_LIBRARY_PATH", dir);
    Ok((command, port))
}

fn progress(line: &str) -> Option<u8> {
    let (_, value) = line.split_once("Bootstrapped ")?;
    value.split_once('%')?.0.parse().ok().filter(|n| *n <= 100)
}

pub(super) fn relay(helper: Result<(Command, u16)>) -> Result<Relay> {
    let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    listener.set_nonblocking(true)?;
    let port = listener.local_addr()?.port();
    let socket = TcpListener::from_std(listener)?;
    let (status, receiver) = watch::channel(Ok(0));
    let task = tokio::spawn(async move {
        let result = supervise(&socket, helper, &status).await;
        if let Err(error) = result {
            let _ = status.send_replace(Err(format!("{error:#}")));
        }
        // Keep ownership of the configured port even if startup failed.
        while let Ok((client, _)) = socket.accept().await {
            drop(client);
        }
    });
    Ok((port, receiver, task))
}

async fn supervise(
    socket: &TcpListener,
    helper: Result<(Command, u16)>,
    status: &watch::Sender<Status>,
) -> Result<()> {
    let (mut cmd, port) = helper?;
    ensure!(port != socket.local_addr()?.port(), "Tor listener conflict");
    let mut process = cmd
        .kill_on_drop(true)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .context("Tor startup failed")?;
    let mut log = BufReader::new(process.stdout.take().context("Tor output unavailable")?).lines();
    let mut ready = false;
    let mut tunnels = JoinSet::new();
    loop {
        tokio::select! {
            biased;
            result = process.wait() => anyhow::bail!("Tor exited: {}", result?),
            line = log.next_line() => {
                let line = line?.context("Tor output closed")?;
                if let Some(percent) = progress(&line) {
                    ready = percent == 100;
                    let _ = status.send_replace(Ok(percent));
                }
            }
            Some(_) = tunnels.join_next() => {}
            incoming = socket.accept(), if ready && tunnels.len() < 128 => {
                let (mut client, _) = incoming?;
                tunnels.spawn(async move {
                    if let Ok(mut server) = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await {
                        let _ = tokio::io::copy_bidirectional(&mut client, &mut server).await;
                    }
                });
            }
        }
    }
}

#[cfg(all(test, target_arch = "x86_64", any(windows, target_os = "linux")))]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[tokio::test]
    async fn relay_waits_for_bootstrap_and_stops_with_its_helper() {
        const PORT: &str = "BUN_TEST_TOR_LISTENER";
        if let Ok(port) = std::env::var(PORT) {
            // A local child exercises the actual process and relay lifecycle
            // without installing Tor or contacting a public relay.
            let socket = TcpListener::bind(("127.0.0.1", port.parse::<u16>().unwrap()))
                .await
                .unwrap();
            println!("[notice] Bootstrapped 100% (done): Done");
            let (mut client, _) = socket.accept().await.unwrap();
            let mut hello = [0; 3];
            client.read_exact(&mut hello).await.unwrap();
            assert_eq!(hello, [5, 1, 0]);
            client.write_all(&[5, 0]).await.unwrap();
            let _ = client.read_u8().await;
            return;
        }
        assert_eq!(progress("Bootstrapped 22% (loading): ..."), Some(22));
        assert_eq!(progress("Bootstrapped 101%"), None);
        assert_eq!(progress("Bootstrapped 1"), None);
        let port = reserve().unwrap();
        let mut cmd = Command::new(std::env::current_exe().unwrap());
        cmd.env(PORT, port.to_string()).args([
            "--exact",
            "network::tor::tests::relay_waits_for_bootstrap_and_stops_with_its_helper",
            "--nocapture",
        ]);
        let (listen, mut state, task) = relay(Ok((cmd, port))).unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(12), async {
            let mut client = TcpStream::connect((Ipv4Addr::LOCALHOST, listen))
                .await
                .unwrap();
            client.write_all(&[5, 1, 0]).await.unwrap();
            let mut answer = [0; 2];
            client.read_exact(&mut answer).await.unwrap();
            assert_eq!(answer, [5, 0]);
            assert_eq!(*state.borrow(), Ok(100));
            drop(client);
            drop(state.wait_for(|s| s.is_err()).await.unwrap());
            let mut next = TcpStream::connect((Ipv4Addr::LOCALHOST, listen))
                .await
                .unwrap();
            assert!(next.read_u8().await.is_err());
        })
        .await
        .unwrap();
        task.abort();
        let absent = tempfile::tempdir().unwrap();
        assert!(helper(absent.path(), absent.path()).is_err());
    }
}
