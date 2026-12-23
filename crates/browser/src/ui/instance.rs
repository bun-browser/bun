//! Deliver OS links to the desktop that owns this profile. A second launch
//! must not restore a second, independently persisted copy of the session.
use anyhow::{ensure, Context, Result};
use ring::rand::{SecureRandom, SystemRandom};
use std::{
    fs::{File, TryLockError},
    io::{Read, Write},
    net::Ipv4Addr,
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::mpsc,
    task::JoinHandle,
    time::{sleep, timeout},
};

const LIMIT: usize = 16_384;
const WAIT: Duration = Duration::from_secs(5);

pub(super) struct Instance {
    _lock: File,
    endpoint: PathBuf,
    server: JoinHandle<()>,
}

impl Drop for Instance {
    fn drop(&mut self) {
        self.server.abort();
        let _ = std::fs::remove_file(&self.endpoint);
    }
}

impl Instance {
    pub fn start(
        root: &Path,
        url: Option<&str>,
        requests: mpsc::Sender<Option<String>>,
    ) -> Result<Option<Self>> {
        let endpoint = root.join("instance.addr");
        let lock = File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .open(root.join("instance.lock"))?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => {
                tokio::runtime::Handle::current().block_on(forward(&endpoint, url))?;
                return Ok(None);
            }
            Err(TryLockError::Error(e)) => return Err(e.into()),
        }

        let socket = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        socket.set_nonblocking(true)?;
        let listener = TcpListener::from_std(socket)?;
        // The two halves authenticate the caller and the listener respectively.
        // A stale port after a crash must never receive the URL.
        let mut secret = [0; 32];
        SystemRandom::new()
            .fill(&mut secret)
            .map_err(|_| anyhow::anyhow!("could not initialize link delivery"))?;
        let mut file = tempfile::NamedTempFile::new_in(root)?;
        file.write_all(&listener.local_addr()?.port().to_be_bytes())?;
        file.write_all(&secret)?;
        file.persist(&endpoint)?;
        let server = tokio::spawn(async move {
            let slots = std::sync::Arc::new(tokio::sync::Semaphore::new(16));
            while let Ok((mut stream, _)) = listener.accept().await {
                let Ok(slot) = slots.clone().try_acquire_owned() else {
                    continue;
                };
                let requests = requests.clone();
                tokio::spawn(async move {
                    let _slot = slot;
                    let _ = timeout(WAIT, receive(&mut stream, &secret, requests)).await;
                });
            }
        });
        Ok(Some(Self {
            _lock: lock,
            endpoint,
            server,
        }))
    }
}

async fn receive(
    stream: &mut TcpStream,
    secret: &[u8; 32],
    requests: mpsc::Sender<Option<String>>,
) -> Result<()> {
    let mut token = [0; 16];
    stream.read_exact(&mut token).await?;
    ensure!(token == secret[..16], "invalid link sender");
    stream.write_all(&secret[16..]).await?;
    stream.write_u32(std::process::id()).await?;
    let len = usize::from(stream.read_u16().await?);
    ensure!(len <= LIMIT, "link too long");
    let url = if len == 0 {
        None
    } else {
        let mut bytes = vec![0; len];
        stream.read_exact(&mut bytes).await?;
        Some(bun_automation::web_url(std::str::from_utf8(&bytes)?)?)
    };
    requests.send(url).await?;
    stream.write_u8(1).await?;
    Ok(())
}

async fn connect(endpoint: &Path) -> Result<TcpStream> {
    let mut data = [0; 34];
    File::open(endpoint)?.read_exact(&mut data)?;
    let port = u16::from_be_bytes([data[0], data[1]]);
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await?;
    stream.write_all(&data[2..18]).await?;
    let mut proof = [0; 16];
    stream.read_exact(&mut proof).await?;
    ensure!(proof == data[18..], "invalid link receiver");
    let _pid = stream.read_u32().await?;
    #[cfg(windows)]
    unsafe {
        // Transfer only the foreground permission granted by the originating app.
        let _ = ::windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(_pid);
    }
    Ok(stream)
}

async fn forward(endpoint: &Path, url: Option<&str>) -> Result<()> {
    let bytes = url.unwrap_or_default().as_bytes();
    ensure!(bytes.len() <= LIMIT, "link too long");
    timeout(WAIT, async {
        // Simultaneous launches can arrive before the first publishes its port.
        // Never retry after sending the URL: that could duplicate a tab.
        let mut stream = loop {
            if let Ok(stream) = connect(endpoint).await {
                break stream;
            }
            sleep(Duration::from_millis(40)).await;
        };
        stream.write_u16(bytes.len() as u16).await?;
        stream.write_all(bytes).await?;
        ensure!(stream.read_u8().await? == 1, "link was not accepted");
        Ok(())
    })
    .await
    .context("the running Bun window did not answer")?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn another_launch_forwards_and_can_take_over_after_exit() {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let _entered = runtime.enter();
        let dir = tempfile::tempdir().unwrap();
        let (tx, mut rx) = mpsc::channel(1);
        let owner = Instance::start(dir.path(), None, tx.clone())
            .unwrap()
            .unwrap();
        let url = "http://example.org/a%20b?q=1#c";
        assert!(Instance::start(dir.path(), Some(url), tx.clone())
            .unwrap()
            .is_none());
        assert_eq!(rx.try_recv().unwrap().as_deref(), Some(url));
        assert!(rx.try_recv().is_err());
        drop(owner);
        assert!(Instance::start(dir.path(), None, tx).unwrap().is_some());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn only_authenticated_web_links_reach_the_matching_profile() {
        let dir = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let (tx, mut rx) = mpsc::channel(4);
        let instance = Instance::start(dir.path(), None, tx).unwrap().unwrap();
        let (tx, mut unrelated) = mpsc::channel(4);
        let _second = Instance::start(other.path(), None, tx).unwrap().unwrap();
        let endpoint = &instance.endpoint;
        let url = "https://example.org/a?x=1&b=2#tab";
        forward(endpoint, Some(url)).await.unwrap();
        assert_eq!(rx.recv().await.unwrap().as_deref(), Some(url));
        forward(endpoint, None).await.unwrap();
        assert_eq!(rx.recv().await, Some(None));
        for bad in [
            "file:///tmp/x",
            "javascript:1",
            "--mcp",
            "https://a:b@host/",
        ] {
            assert!(forward(endpoint, Some(bad)).await.is_err());
        }
        let mut data = std::fs::read(endpoint).unwrap();
        data[4] ^= 1;
        let wrong = dir.path().join("wrong");
        std::fs::write(&wrong, data).unwrap();
        assert!(connect(&wrong).await.is_err());
        assert!(rx.try_recv().is_err() && unrelated.try_recv().is_err());
        drop(instance);
        assert!(!dir.path().join("instance.addr").exists());
    }
}
