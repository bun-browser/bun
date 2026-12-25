use super::{Arc, AtomicUsize, Mutex, Ordering, Policy, Result};
use std::{collections::HashMap, sync::Weak, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{UnixListener, UnixStream},
    task::JoinHandle,
};

type Counters = Arc<Mutex<HashMap<u64, Weak<AtomicUsize>>>>;

pub(super) struct Filter {
    pub directory: tempfile::TempDir,
    task: JoinHandle<()>,
    counters: Counters,
}

impl Drop for Filter {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Filter {
    pub fn new(policy: Policy, private_root: Option<&std::path::Path>) -> Result<Self> {
        use std::os::unix::fs::PermissionsExt;
        // WebKit loads every .so in this directory. Give it only the embedded
        // module, in a new private directory, never a user extension folder.
        let private = private_root.is_some();
        let mut builder = tempfile::Builder::new();
        builder
            .prefix("bun-webkit-")
            .permissions(std::fs::Permissions::from_mode(0o700));
        let directory = match private_root {
            Some(root) => builder.tempdir_in(root)?,
            None => builder.tempdir()?,
        };
        std::fs::write(
            directory.path().join("bun_filter.so"),
            include_bytes!(concat!(env!("OUT_DIR"), "/bun_filter.so")),
        )?;
        let listener = UnixListener::bind(directory.path().join("requests.sock"))?;
        let counters = Counters::default();
        let counts = counters.clone();
        let task = tokio::spawn(async move {
            let capacity = Arc::new(tokio::sync::Semaphore::new(64));
            while let Ok((socket, _)) = listener.accept().await {
                let Ok(permit) = capacity.clone().try_acquire_owned() else {
                    continue;
                };
                let policy = policy.clone();
                let counts = counts.clone();
                tokio::spawn(async move {
                    let _permit = permit;
                    let _ = tokio::time::timeout(
                        Duration::from_secs(5),
                        decide(socket, &policy, &counts, private),
                    )
                    .await;
                });
            }
        });
        Ok(Self {
            directory,
            task,
            counters,
        })
    }

    pub fn register(&self, page: u64, counter: &Arc<AtomicUsize>) {
        let mut counters = self.counters.lock().unwrap_or_else(|e| e.into_inner());
        counters.retain(|_, v| v.strong_count() > 0);
        counters.insert(page, Arc::downgrade(counter));
    }
}

async fn field(stream: &mut UnixStream) -> Result<String> {
    let mut bytes = vec![0; stream.read_u16().await? as usize];
    stream.read_exact(&mut bytes).await?;
    Ok(String::from_utf8(bytes)?)
}

async fn decide(
    mut socket: UnixStream,
    policy: &Policy,
    counts: &Counters,
    private: bool,
) -> Result<()> {
    let id = socket.read_u64().await?;
    let url = field(&mut socket).await?;
    let source = field(&mut socket).await?;
    let dest = field(&mut socket).await?;
    let method = field(&mut socket).await?;
    let kind = match dest.as_str() {
        "document" => "document",
        "iframe" | "frame" => "subdocument",
        "script" | "worker" | "sharedworker" | "serviceworker" => "script",
        "object" | "embed" => "object",
        "image" => "image",
        "font" => "font",
        "style" => "stylesheet",
        "audio" | "video" => "media",
        "empty" => "xmlhttprequest",
        _ => match url
            .split(['?', '#'])
            .next()
            .unwrap_or("")
            .rsplit('.')
            .next()
        {
            Some("mjs" | "js") => "script",
            Some("jpg" | "jpeg" | "png" | "gif" | "svg" | "webp" | "avif") => "image",
            Some("css") => "stylesheet",
            Some("woff" | "woff2" | "ttf") => "font",
            _ => "other",
        },
    };
    let (deny, dnt) = {
        let rules = policy.read();
        (
            (matches!(kind, "document" | "subdocument") && policy.phishing().blocked(&url))
                || rules.blocks_request(&url, &source, kind, &method),
            rules.dnt(),
        )
    };
    if deny {
        if let Some(counter) = counts
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&id)
            .and_then(Weak::upgrade)
        {
            counter.fetch_add(1, Ordering::Relaxed);
        }
    }
    socket
        .write_all(&[deny.into(), u8::from(dnt) | (u8::from(private) << 1)])
        .await?;
    Ok(())
}
