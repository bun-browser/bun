//! Downloads are written beside their destination and only published on
//! success. Never trust a server's suggested directory or replace a file.
use crate::{profile::Profile, service::NativeClient};
use anyhow::{bail, ensure, Context, Result};
use bun_core::library::{DownloadRecord, Downloads};
use std::{
    cell::RefCell,
    collections::HashMap,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use tokio::{io::AsyncWriteExt, sync::watch};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    Running,
    Paused,
    Cancelled,
}

pub async fn save(
    client: &NativeClient,
    url: &str,
    path: &Path,
    mut rx: watch::Receiver<Control>,
    mut progress: impl FnMut(i64, i64),
) -> Result<i64> {
    ensure!(!path.try_exists()?, "file already exists");
    let mut response = client.request(url).await?;
    let total = response
        .content_length()
        .and_then(|n| i64::try_from(n).ok())
        .unwrap_or(-1);
    let temp = tempfile::NamedTempFile::new_in(path.parent().context("missing destination")?)?;
    let (file, part) = temp.into_parts();
    let mut out = tokio::fs::File::from_std(file);
    let mut received = 0i64;
    let mut last = Instant::now();
    progress(0, total);
    loop {
        let control = *rx.borrow_and_update();
        match control {
            Control::Cancelled => bail!("cancelled"),
            Control::Paused => {
                rx.changed().await?;
                continue;
            }
            Control::Running => {}
        }
        let chunk = tokio::select! {
            biased;
            change=rx.changed()=>{change?;continue;},
            chunk=response.chunk()=>chunk?,
        };
        let Some(chunk) = chunk else { break };
        out.write_all(&chunk).await?;
        received += chunk.len() as i64;
        if last.elapsed() >= Duration::from_millis(250) {
            progress(received, total);
            last = Instant::now();
        }
    }
    ensure!(total < 0 || total == received, "incomplete response");
    out.flush().await?;
    drop(out);
    ensure!(*rx.borrow() != Control::Cancelled, "cancelled");
    part.persist_noclobber(path)?;
    Ok(received)
}

pub(crate) struct Manager {
    items: watch::Sender<Downloads>,
    controls: RefCell<HashMap<u64, watch::Sender<Control>>>,
}

impl Manager {
    pub fn new(items: Downloads) -> Self {
        Self {
            items: watch::channel(items).0,
            controls: RefCell::default(),
        }
    }
    pub fn subscribe(&self) -> watch::Receiver<Downloads> {
        self.items.subscribe()
    }
    pub fn busy(&self) -> bool {
        self.controls.borrow().values().any(|c| !c.is_closed())
    }

    pub fn reload(&self, db: &Profile) -> Result<()> {
        ensure!(!self.busy(), "finish current downloads before importing");
        self.items.send_replace(db.downloads()?);
        Ok(())
    }

    pub fn remove(&self, db: &Profile, id: Option<u64>) -> Result<()> {
        self.items.send_modify(|items| {
            items.items.retain(|d| {
                matches!(d.state.as_str(), "progress" | "paused") || id.is_some_and(|id| d.id != id)
            })
        });
        db.save_downloads(&self.items.borrow())
    }
    pub fn control(&self, id: u64, command: Control) {
        if let Some(tx) = self.controls.borrow().get(&id) {
            if tx.send(command).is_ok() {
                self.items.send_modify(|items| {
                    if let Some(d) = items
                        .get_mut(id)
                        .filter(|d| matches!(d.state.as_str(), "progress" | "paused"))
                    {
                        d.state = match command {
                            Control::Running => "progress",
                            Control::Paused => "paused",
                            Control::Cancelled => "cancelled",
                        }
                        .into();
                    }
                });
            }
        }
    }

    pub fn start(
        &self,
        db: &Profile,
        url: String,
        path: PathBuf,
        proxy: Option<u16>,
    ) -> Result<()> {
        bun_automation::web_url(&url)?;
        ensure!(
            !path.try_exists()?,
            "choose a new filename; file already exists"
        );
        let client = NativeClient::routed(proxy)?;
        let mut controls = self.controls.borrow_mut();
        controls.retain(|_, tx| !tx.is_closed());
        ensure!(controls.len() < 8, "too many active downloads");
        let items = self.items.clone();
        let id = items
            .borrow()
            .items
            .iter()
            .map(|d| d.id)
            .chain(controls.keys().copied())
            .max()
            .unwrap_or_default()
            .checked_add(1)
            .context("invalid download ID")?;
        let record = DownloadRecord {
            id,
            url: url.clone(),
            filename: path
                .file_name()
                .context("missing file name")?
                .to_string_lossy()
                .into(),
            path: path.to_string_lossy().into(),
            state: "progress".into(),
            total_bytes: -1,
            received_bytes: 0,
            started_at: bun_transfer::unix_now(),
            finished_at: None,
        };
        let store = Profile::open(&db.root)?;
        items.send_modify(|items| items.items.insert(0, record));
        db.save_downloads(&items.borrow())?;
        let (sender, rx) = watch::channel(Control::Running);
        controls.insert(id, sender);
        tokio::spawn(async move {
            let result = save(&client, &url, &path, rx, |bytes, total| {
                items.send_modify(|items| {
                    if let Some(d) = items.get_mut(id) {
                        d.received_bytes = bytes;
                        d.total_bytes = total;
                    }
                })
            })
            .await;
            items.send_modify(|items| {
                if let Some(d) = items.get_mut(id) {
                    d.finished_at = Some(bun_transfer::unix_now());
                    match result {
                        Ok(bytes) => {
                            d.state = "completed".into();
                            d.received_bytes = bytes;
                            d.total_bytes = bytes;
                        }
                        Err(_) if d.state != "cancelled" => d.state = "interrupted".into(),
                        Err(_) => {}
                    }
                }
            });
            if let Err(e) = store.save_downloads(&items.borrow()) {
                eprintln!("Bun download history: {e}");
            }
        });
        Ok(())
    }
}
