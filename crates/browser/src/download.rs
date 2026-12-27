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

/// Page downloads retain the original response, including POST bodies and
/// authenticated or generated content. The native object stays on the GUI
/// thread. Only byte counts, completion and the private output path cross it.
pub trait PageDownload: std::fmt::Debug {
    fn start(&mut self, path: &Path, updates: watch::Sender<Progress>) -> Result<()>;
    fn control(&self, command: Control) -> Result<()>;
    fn can_pause(&self) -> bool;
}

#[derive(Clone, Copy)]
pub enum Progress {
    Writing(i64, i64),
    Complete,
    Failed,
}

/// Blob URLs are inert history entries. Only the creating WebView can
/// provide their bytes; never turn one into a new network request.
pub(crate) fn validate_url(url: &str) -> Result<()> {
    bun_automation::web_url(url.strip_prefix("blob:").unwrap_or(url))?;
    Ok(())
}

struct NativeFile {
    directory: tempfile::TempDir,
    progress: watch::Receiver<Progress>,
}

enum Source {
    WebView(NativeFile),
    Request(NativeClient),
}

#[tokio::test]
async fn private_download_does_not_open_a_persistent_profile() {
    #[derive(Debug)]
    struct Fixture;
    impl PageDownload for Fixture {
        fn start(&mut self, path: &Path, progress: watch::Sender<Progress>) -> Result<()> {
            std::fs::write(path, b"selected file")?;
            progress.send_replace(Progress::Complete);
            Ok(())
        }
        fn control(&self, _: Control) -> Result<()> {
            Ok(())
        }
        fn can_pause(&self) -> bool {
            false
        }
    }
    let root = tempfile::tempdir().unwrap();
    let db = Profile::isolated(root.path()).unwrap();
    let manager = Manager::new(Downloads::default());
    let mut changes = manager.subscribe();
    let page = std::rc::Rc::new(());
    let file = root.path().join("chosen.txt");
    manager
        .start(
            &db,
            "https://private.example/download".into(),
            file.clone(),
            Some(9050),
            Some(Box::new(Fixture)),
            Some(page.clone()),
        )
        .unwrap();
    tokio::time::timeout(
        Duration::from_secs(3),
        changes.wait_for(|list| list.items[0].finished_at.is_some()),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(std::rc::Rc::strong_count(&page), 2);
    tokio::time::timeout(Duration::from_secs(3), manager.reap_finished())
        .await
        .unwrap();
    assert_eq!(std::rc::Rc::strong_count(&page), 1);
    assert_eq!(std::fs::read(file).unwrap(), b"selected file");
    assert!(!db.path().exists());
    assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 1);
}

#[cfg(all(test, windows, target_arch = "x86_64"))]
#[tokio::test]
async fn cancelled_download_cleans_up_after_the_writer_releases_its_handle() {
    use std::os::windows::fs::OpenOptionsExt;
    let root = tempfile::tempdir().unwrap();
    let directory = tempfile::tempdir_in(root.path()).unwrap();
    let writing = std::fs::File::options()
        .write(true)
        .create_new(true)
        .share_mode(0)
        .open(directory.path().join("payload.crdownload"))
        .unwrap();
    let native = NativeFile {
        directory,
        progress: watch::channel(Progress::Failed).1,
    };
    let (_tx, commands) = watch::channel(Control::Cancelled);
    let path = root.path().join("cancelled.bin");
    // The WebView can report interruption ahead of the actual file close.
    // Let the simulated native writer close independently of the test
    // runtime. A stalled executor must not itself keep the handle open.
    let writer = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        drop(writing);
    });
    let result = native.save(&path, commands, |_, _| {}).await;
    writer.join().unwrap();
    assert_eq!(result.unwrap_err().to_string(), "cancelled");
    assert_eq!(root.path().read_dir().unwrap().count(), 0);
}

#[tokio::test]
async fn late_download_completion_cannot_restore_history_after_exit() {
    #[derive(Debug)]
    struct Writing;
    impl PageDownload for Writing {
        fn start(&mut self, path: &Path, updates: watch::Sender<Progress>) -> Result<()> {
            std::fs::write(path, b"saved file")?;
            updates.send_replace(Progress::Complete);
            Ok(())
        }
        fn control(&self, _: Control) -> Result<()> {
            Ok(())
        }
        fn can_pause(&self) -> bool {
            false
        }
    }

    let root = tempfile::tempdir().unwrap();
    let db = Profile::open(root.path()).unwrap();
    let downloads = Manager::new(Downloads::default());
    let path = root.path().join("chosen.txt");
    downloads
        .start(
            &db,
            "https://example.test/download".into(),
            path.clone(),
            None,
            Some(Box::new(Writing)),
            None,
        )
        .unwrap();
    assert_eq!(db.downloads().unwrap().items.len(), 1);
    // On the current-thread runtime the writer cannot finish before this await.
    downloads.forget_on_exit();
    db.clear_unchecked(crate::profile::KeepOnExit {
        downloads: false,
        ..Default::default()
    })
    .unwrap();
    tokio::time::timeout(Duration::from_secs(3), downloads.reap_finished())
        .await
        .unwrap();
    assert!(db.get::<Downloads>("downloads").unwrap().is_none());
    assert_eq!(std::fs::read(path).unwrap(), b"saved file");
}

impl NativeFile {
    fn start(transfer: &mut dyn PageDownload, path: &Path) -> Result<Self> {
        let mut builder = tempfile::Builder::new();
        builder.prefix(".bun-download-");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            builder.permissions(std::fs::Permissions::from_mode(0o700));
        }
        let directory = builder.tempdir_in(path.parent().context("missing destination")?)?;
        let (updates, progress) = watch::channel(Progress::Writing(0, -1));
        transfer.start(&directory.path().join("payload"), updates)?;
        Ok(Self {
            directory,
            progress,
        })
    }

    async fn save(
        mut self,
        path: &Path,
        commands: watch::Receiver<Control>,
        report: impl FnMut(i64, i64),
    ) -> Result<i64> {
        let result = self.receive(path, commands, report).await;
        // WebView2's terminal callback may race the close of its .crdownload
        // file. TempDir's implicit cleanup ignores a sharing violation.
        #[cfg(windows)]
        {
            let deadline = Instant::now() + Duration::from_secs(3);
            while let Err(e) = std::fs::remove_dir_all(self.directory.path()) {
                if e.kind() == std::io::ErrorKind::NotFound {
                    break;
                }
                if Instant::now() >= deadline {
                    eprintln!("Bun download cleanup: {e}");
                    return result;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            // The directory is already gone. Do not remove the same path twice.
            let _ = self.directory.keep();
        }
        result
    }

    async fn receive(
        &mut self,
        path: &Path,
        mut commands: watch::Receiver<Control>,
        mut report: impl FnMut(i64, i64),
    ) -> Result<i64> {
        let mut last = None;
        loop {
            if *commands.borrow_and_update() == Control::Cancelled {
                // Give the native writer a chance to release its file handle
                // before TempDir cleans up, including on Windows.
                let _ = tokio::time::timeout(
                    Duration::from_secs(3),
                    self.progress
                        .wait_for(|p| !matches!(p, Progress::Writing(..))),
                )
                .await;
                bail!("cancelled");
            }
            match *self.progress.borrow_and_update() {
                Progress::Failed => bail!("page download failed"),
                Progress::Complete => break,
                Progress::Writing(bytes, total) => {
                    if last.is_none_or(|t: Instant| t.elapsed() >= Duration::from_millis(250)) {
                        report(bytes, total);
                        last = Some(Instant::now());
                    }
                }
            }
            tokio::select! {
                changed = commands.changed() => changed?,
                changed = self.progress.changed() => changed?,
            }
        }
        let part = tempfile::TempPath::try_from_path(self.directory.path().join("payload"))?;
        let info = std::fs::symlink_metadata(&part)?;
        ensure!(info.is_file(), "missing completed download");
        let bytes = i64::try_from(info.len())?;
        ensure!(*commands.borrow() != Control::Cancelled, "cancelled");
        part.persist_noclobber(path)?;
        Ok(bytes)
    }
}

pub async fn save(
    client: &NativeClient,
    url: &str,
    path: &Path,
    mut rx: watch::Receiver<Control>,
    mut progress: impl FnMut(i64, i64),
) -> Result<i64> {
    ensure!(!path.try_exists()?, "file already exists");
    let mut response = tokio::select! {
        biased;
        _ = rx.wait_for(|cmd| *cmd == Control::Cancelled) => bail!("cancelled"),
        result = client.request(url) => result?,
    };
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

struct Active {
    commands: watch::Sender<Control>,
    transfer: Option<Box<dyn PageDownload>>,
    _page_guard: Option<std::rc::Rc<()>>,
}

pub(crate) struct Manager {
    items: watch::Sender<Downloads>,
    controls: RefCell<HashMap<u64, Active>>,
    finished: std::sync::Arc<tokio::sync::Notify>,
}

impl Manager {
    pub fn new(items: Downloads) -> Self {
        Self {
            items: watch::channel(items).0,
            controls: RefCell::default(),
            finished: Default::default(),
        }
    }
    pub fn subscribe(&self) -> watch::Receiver<Downloads> {
        self.items.subscribe()
    }
    pub fn busy(&self) -> bool {
        self.controls
            .borrow()
            .values()
            .any(|c| !c.commands.is_closed())
    }
    pub fn can_pause(&self, id: u64) -> bool {
        self.controls
            .borrow()
            .get(&id)
            .is_some_and(|c| c.transfer.as_ref().is_none_or(|t| t.can_pause()))
    }
    // Native transfers must be dropped on the GUI thread. Wake one window
    // on completion; a single sweep handles any simultaneous completions.
    pub async fn reap_finished(&self) {
        self.finished.notified().await;
        self.reap();
    }

    fn reap(&self) {
        self.controls
            .borrow_mut()
            .retain(|_, c| !c.commands.is_closed());
    }

    pub fn reload(&self, db: &Profile) -> Result<()> {
        ensure!(!self.busy(), "finish current downloads before importing");
        self.items.send_replace(db.downloads()?);
        Ok(())
    }

    pub(crate) fn forget_on_exit(&self) {
        // Serialize with the final write below. Late completions no longer
        // have a history record, but can still finish writing the chosen file.
        self.items.send_replace(Downloads::default());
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
        if let Some(active) = self.controls.borrow().get(&id) {
            if active.commands.is_closed() {
                return;
            }
            let native = || {
                if let Some(transfer) = &active.transfer {
                    if let Err(e) = transfer.control(command) {
                        eprintln!("Bun download control: {e}");
                        return false;
                    }
                }
                true
            };
            if command != Control::Cancelled && !native() {
                return;
            }
            // Cancel can synchronously trigger a native failure event. Record
            // the user's intent before that callback can finish the job.
            self.items.send_modify(|items| {
                if let Some(d) = items
                    .get_mut(id)
                    .filter(|d| matches!(d.state.as_str(), "progress" | "paused"))
                {
                    if active.commands.send(command).is_ok() {
                        d.state = match command {
                            Control::Running => "progress",
                            Control::Paused => "paused",
                            Control::Cancelled => "cancelled",
                        }
                        .into();
                    }
                }
            });
            if command == Control::Cancelled {
                native();
            }
        }
    }

    pub fn start(
        &self,
        db: &Profile,
        url: String,
        path: PathBuf,
        proxy: Option<u16>,
        mut transfer: Option<Box<dyn PageDownload>>,
        page_guard: Option<std::rc::Rc<()>>,
    ) -> Result<()> {
        validate_url(&url)?;
        ensure!(
            !path.try_exists()?,
            "choose a new filename; file already exists"
        );
        self.reap();
        let mut controls = self.controls.borrow_mut();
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
        // Private jobs publish progress only to the in-memory watch channel.
        // Reopening their root with Profile::open would create bun.sqlite3.
        let store = (!db.is_isolated())
            .then(|| Profile::open(&db.root))
            .transpose()?;
        let source = if let Some(native) = &mut transfer {
            Source::WebView(NativeFile::start(native.as_mut(), &path)?)
        } else {
            bun_automation::web_url(&url)?;
            Source::Request(NativeClient::routed(proxy)?)
        };
        items.send_modify(|items| items.items.insert(0, record));
        let saved = if db.is_isolated() {
            Ok(())
        } else {
            db.save_downloads(&items.borrow())
        };
        if let Err(error) = saved {
            items.send_modify(|items| items.items.retain(|d| d.id != id));
            if let Some(native) = &transfer {
                let _ = native.control(Control::Cancelled);
            }
            return Err(error);
        }
        let (sender, rx) = watch::channel(Control::Running);
        controls.insert(
            id,
            Active {
                commands: sender,
                transfer,
                _page_guard: page_guard,
            },
        );
        let finished = self.finished.clone();
        tokio::spawn(async move {
            let report = |bytes, total| {
                items.send_modify(|items| {
                    if let Some(d) = items.get_mut(id) {
                        d.received_bytes = bytes;
                        d.total_bytes = total;
                    }
                })
            };
            // Keep the command receiver alive through cleanup and the history
            // write so an import cannot race a finishing download.
            let result = match source {
                Source::WebView(native) => native.save(&path, rx.clone(), report).await,
                Source::Request(client) => save(&client, &url, &path, rx.clone(), report).await,
            };
            items.send_modify(|items| {
                let Some(d) = items.get_mut(id) else { return };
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
                if let Some(store) = store {
                    if let Err(e) = store.save_downloads(items) {
                        eprintln!("Bun download history: {e}");
                    }
                }
                drop(rx);
            });
            finished.notify_one();
        });
        Ok(())
    }
}
