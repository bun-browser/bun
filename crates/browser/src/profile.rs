//! A profile uses one SQLite database. The old JSON and JSONL files are
//! imported in the first schema transaction and never modified.
use anyhow::{ensure, Context, Result};
use bun_automation::web_url;
use bun_core::{
    library::{load_history, Bookmarks, Downloads, HistoryEntry, HISTORY_KEEP_ENTRIES},
    session::Session,
    settings::Settings,
};
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

pub struct Profile {
    db: Connection,
    pub root: PathBuf,
    isolated: bool,
}

/// Local to this profile. Importing someone else's settings must never
/// authorize deleting local data, in particular the separate password vault.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct KeepOnExit {
    pub history: bool,
    pub cookies: bool,
    pub bookmarks: bool,
    pub passwords: bool,
    pub tabs: bool,
    pub downloads: bool,
}

impl Default for KeepOnExit {
    fn default() -> Self {
        Self {
            history: true,
            cookies: true,
            bookmarks: true,
            passwords: true,
            tabs: true,
            downloads: true,
        }
    }
}

/// Never put page storage or cookie values into the shell's SQLite documents.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct SiteData {
    pub cookies: Vec<bun_transfer::StoredCookie>,
    pub local_storage: std::collections::BTreeMap<String, Vec<(String, String)>>,
}

#[cfg(all(test, target_arch = "x86_64", any(windows, target_os = "linux")))]
#[test]
fn web_store_id_is_local_to_a_persistent_profile() {
    let first = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let identifier =
        |dir: &tempfile::TempDir| Profile::open(dir.path()).unwrap().web_store_id().unwrap();
    let original = identifier(&first);
    assert_eq!(identifier(&first), original);
    assert_ne!(identifier(&other), original);
    assert_eq!(original[6] >> 4, 4);
    assert_eq!(original[8] >> 6, 2);
}

impl SiteData {
    pub(crate) fn validate(&self) -> Result<()> {
        ensure!(self.cookies.len() <= 20000, "too many cookies");
        for cookie in &self.cookies {
            ensure!(
                !cookie.name.is_empty()
                    && !cookie.domain.is_empty()
                    && !cookie.domain.contains(['/', ':', '\\', '@', '\0'])
                    && cookie.path.starts_with('/')
                    && !cookie.path.contains('\0')
                    && !cookie.name.contains(['\0', '\r', '\n', ';', '='])
                    && !cookie.value.contains(['\0', '\r', '\n']),
                "invalid snapshot cookie"
            );
        }
        ensure!(self.local_storage.len() <= 500, "too many storage origins");
        for (origin, items) in &self.local_storage {
            web_url(origin)?;
            ensure!(
                url::Url::parse(origin)?.origin().ascii_serialization() == *origin,
                "expected an HTTP(S) origin for local storage"
            );
            ensure!(
                items.len() <= 10000 && serde_json::to_vec(items)?.len() <= 6_000_000,
                "too much local storage for one origin"
            );
        }
        Ok(())
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TabImport {
    Keep,
    Append,
    Replace,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ImportOptions {
    pub settings: bool,
    pub bookmarks: bool,
    pub tabs: TabImport,
}

impl ImportOptions {
    pub const ALL: Self = Self {
        settings: true,
        bookmarks: true,
        tabs: TabImport::Replace,
    };
}

#[test]
fn isolated_profile_ignores_legacy_files_and_leaves_no_database() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("settings.json"), r#"{"adblock_enabled":false}"#).unwrap();
    let ordinary = Profile::open(root).unwrap();
    let isolated = Profile::isolated(root).unwrap();
    let settings = isolated.settings().unwrap();
    assert!(settings.adblock_enabled && settings.network.tor_enabled);
    isolated
        .visit(&HistoryEntry {
            url: "https://private.example/search?q=secret".into(),
            title: "test".into(),
            visited_at: 1,
        })
        .unwrap();
    assert!(isolated.history(10).unwrap().is_empty());
    let session = Session {
        version: Session::VERSION,
        windows: vec![],
    };
    assert!(isolated.export_bundle(&session, false, None).is_err());
    let mut weakened = settings;
    weakened.network.tor_enabled = false;
    assert!(isolated.save_settings(&weakened).is_err());
    assert!(ordinary.history(10).unwrap().is_empty());
    drop(isolated);
    let clean = tempfile::tempdir().unwrap();
    drop(Profile::isolated(clean.path()).unwrap());
    assert_eq!(clean.path().read_dir().unwrap().count(), 0);
}

impl Profile {
    pub fn isolated(root: &Path) -> Result<Self> {
        let db = Connection::open_in_memory()?;
        db.execute_batch("PRAGMA temp_store=MEMORY;")?;
        Self::initialize(root, db, true)
    }

    pub(crate) fn is_isolated(&self) -> bool {
        self.isolated
    }

    pub fn open(root: &Path) -> Result<Self> {
        // Restrict newly created profile directories without changing the
        // permissions of an existing directory selected by the user.
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.recursive(true).create(root)?;
        let db = Connection::open(root.join("bun.sqlite3")).context("open profile database")?;
        Self::initialize(root, db, false)
    }

    fn initialize(root: &Path, mut db: Connection, isolated: bool) -> Result<Self> {
        db.busy_timeout(Duration::from_secs(2))?;
        db.execute_batch(
            "PRAGMA journal_mode=WAL;
                          PRAGMA synchronous=NORMAL;
                          PRAGMA trusted_schema=OFF;
                          PRAGMA secure_delete=ON;",
        )?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let version: u32 = tx.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        ensure!(version <= 2, "profile requires a newer version of Bun");
        if version == 0 {
            tx.execute_batch(
                "CREATE TABLE documents (key TEXT PRIMARY KEY, value TEXT NOT NULL);
                 CREATE TABLE visits (id INTEGER PRIMARY KEY, url TEXT NOT NULL,
                    title TEXT NOT NULL, visited_at INTEGER NOT NULL);
                 CREATE INDEX visits_time ON visits(visited_at DESC,id DESC);
                 CREATE TABLE counters (name TEXT PRIMARY KEY, value INTEGER NOT NULL);
                 INSERT INTO counters VALUES ('visits',0);
                 PRAGMA user_version=1;",
            )?;
        }
        if isolated {
            let mut settings = Settings::default();
            settings.network.tor_enabled = true;
            write(&tx, "settings", &settings)?;
            write(&tx, "bookmarks", &Bookmarks::default())?;
            write(&tx, "downloads", &Downloads::default())?;
        } else if version == 0 {
            let settings_path = root.join("settings.json");
            write(&tx, "settings", &Settings::load(&settings_path))?;
            write(&tx, "welcome", &settings_path.exists())?;
            write(
                &tx,
                "bookmarks",
                &Bookmarks::load(&root.join("bookmarks.json")),
            )?;
            write(
                &tx,
                "downloads",
                &Downloads::load(&root.join("downloads.json")),
            )?;
            if let Some(session) = Session::load(&root.join("session.json")) {
                write(&tx, "session", &session)?;
            }
            for entry in load_history(&root.join("history.jsonl"), HISTORY_KEEP_ENTRIES)
                .iter()
                .rev()
            {
                if web_url(&entry.url).is_ok() {
                    insert_visit(&tx, entry)?;
                }
            }
        }
        if version < 2 {
            use bun_core::library::{BookmarkIcons, BOOKMARK_ICONS_FILE};
            tx.execute_batch(
                "CREATE TABLE icons(url TEXT PRIMARY KEY, png TEXT NOT NULL);
                              PRAGMA user_version=2;",
            )?;
            if !isolated {
                let icons = BookmarkIcons::load(&root.join(BOOKMARK_ICONS_FILE));
                let raw: String = tx.query_row(
                    "SELECT value FROM documents WHERE key='bookmarks'",
                    [],
                    |r| r.get(0),
                )?;
                for item in serde_json::from_str::<Bookmarks>(&raw)?.items {
                    if let Some(icon) = icons
                        .get(&item.url)
                        .or(item.icon.as_deref())
                        .filter(|s| s.starts_with("data:image/png;base64,") && s.len() < 131072)
                    {
                        tx.execute(
                            "INSERT OR IGNORE INTO icons VALUES(?1,?2)",
                            params![item.url, icon],
                        )?;
                    }
                }
            }
        }
        tx.commit()?;
        Ok(Self {
            db,
            root: root.into(),
            isolated,
        })
    }

    pub(crate) fn path(&self) -> PathBuf {
        self.root.join("bun.sqlite3")
    }

    pub(crate) fn get<T: DeserializeOwned>(&self, key: &str) -> Result<Option<T>> {
        let stored: Option<String> = self
            .db
            .query_row("SELECT value FROM documents WHERE key=?1", [key], |row| {
                row.get(0)
            })
            .optional()?;
        stored
            .map(|json| serde_json::from_str(&json))
            .transpose()
            .with_context(|| format!("invalid {key} data in Bun profile"))
    }

    pub(crate) fn put(&self, key: &str, value: &impl Serialize) -> Result<()> {
        write(&self.db, key, value)
    }

    pub(crate) fn save_extensions(
        &self,
        list: &impl Serialize,
        storage_keys: &[String],
    ) -> Result<()> {
        let tx = self.db.unchecked_transaction()?;
        write(&tx, "extensions", list)?;
        // Uninstall and permission revocation remove the associated data in
        // the same transaction. Disabling an extension preserves its data.
        tx.execute(
            "DELETE FROM documents WHERE key GLOB 'extension.local:*'
             AND key NOT IN (SELECT value FROM json_each(?1))",
            [serde_json::to_string(storage_keys)?],
        )?;
        Ok(tx.commit()?)
    }

    /// WKWebView selects persistent website data by UUID, ignoring Wry's
    /// directory. Keep this identity local to the profile, out of .bun files.
    #[cfg(any(
        target_os = "macos",
        all(test, target_arch = "x86_64", any(windows, target_os = "linux"))
    ))]
    pub(crate) fn web_store_id(&self) -> Result<[u8; 16]> {
        use ring::rand::{SecureRandom, SystemRandom};
        const KEY: &str = "webkit_store";
        if let Some(id) = self.get(KEY)? {
            return Ok(id);
        }
        let mut id = [0; 16];
        SystemRandom::new()
            .fill(&mut id)
            .map_err(|_| anyhow::anyhow!("could not allocate WebKit store"))?;
        id[6] = (id[6] & 0x0f) | 0x40;
        id[8] = (id[8] & 0x3f) | 0x80;
        self.db.execute(
            "INSERT OR IGNORE INTO documents VALUES (?1,?2)",
            params![KEY, serde_json::to_string(&id)?],
        )?;
        self.get(KEY)?.context("missing WebKit store identifier")
    }

    pub fn settings(&self) -> Result<Settings> {
        Ok(self
            .get::<Settings>("settings")?
            .unwrap_or_default()
            .sanitized())
    }

    pub fn save_settings(&self, settings: &Settings) -> Result<()> {
        if self.isolated {
            ensure!(
                settings.adblock_enabled
                    && settings.block_third_party_cookies
                    && settings.send_dnt
                    && settings.disabled_sites.is_empty()
                    && settings.disabled_lists.is_empty()
                    && settings.custom_lists.is_empty()
                    && settings.custom_filters.is_empty()
                    && settings.network.tor_enabled,
                "Shield and Tor are required in maximum privacy mode"
            );
        }
        self.put("settings", settings)
    }

    pub(crate) fn extra_lists(&self, s: &Settings) -> Result<Vec<String>> {
        let mut lists = Vec::new();
        for list in s.custom_lists.iter().filter(|l| l.enabled).take(16) {
            if let Some(text) = self.get(&format!("list:{}", list.url))? {
                lists.push(text);
            }
        }
        Ok(lists)
    }

    pub fn session(&self) -> Result<Option<Session>> {
        self.get("session")
    }

    pub fn save_session(&self, session: &Session) -> Result<()> {
        self.put("session", session)
    }

    pub fn bookmarks(&self) -> Result<Bookmarks> {
        let mut bookmarks = self.get::<Bookmarks>("bookmarks")?.unwrap_or_default();
        let mut icon = self
            .db
            .prepare_cached("SELECT png FROM icons WHERE url=?1")?;
        for mark in &mut bookmarks.items {
            mark.icon = icon.query_row([&mark.url], |row| row.get(0)).optional()?;
        }
        Ok(bookmarks)
    }

    pub(crate) fn save_icon(&self, url: &str, icon: &str) -> Result<()> {
        self.db.execute(
            "INSERT OR REPLACE INTO icons VALUES(?1,?2)",
            params![url, icon],
        )?;
        Ok(())
    }

    pub fn save_bookmarks(&self, bookmarks: &Bookmarks) -> Result<()> {
        let tx = self.db.unchecked_transaction()?;
        write_bookmarks(&tx, bookmarks)?;
        Ok(tx.commit()?)
    }

    pub fn downloads(&self) -> Result<Downloads> {
        let mut downloads = self.get::<Downloads>("downloads")?.unwrap_or_default();
        for item in &mut downloads.items {
            if matches!(item.state.as_str(), "progress" | "paused") {
                item.state = "interrupted".into();
            }
        }
        Ok(downloads)
    }

    pub fn save_downloads(&self, downloads: &Downloads) -> Result<()> {
        self.put("downloads", downloads)
    }

    pub fn visit(&self, entry: &HistoryEntry) -> Result<()> {
        if self.isolated {
            return Ok(());
        }
        web_url(&entry.url)?;
        let tx = self.db.unchecked_transaction()?;
        insert_visit(&tx, entry)?;
        // Keep writes constant-cost in the common case. A rowid bound is
        // sufficient for the normal append-only log, including deleted rows.
        if tx.last_insert_rowid() % 64 == 0 {
            tx.execute(
                "DELETE FROM visits WHERE id <=
                (SELECT id FROM visits ORDER BY id DESC LIMIT 1 OFFSET ?1)",
                [HISTORY_KEEP_ENTRIES as i64],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn update_title(&self, url: &str, title: &str) -> Result<()> {
        self.db
            .prepare_cached(
                "UPDATE visits SET title=?2 WHERE id =
                 (SELECT max(id) FROM visits WHERE url=?1) AND title<>?2",
            )?
            .execute(params![url, title])?;
        Ok(())
    }

    pub fn history(&self, limit: usize) -> Result<Vec<HistoryEntry>> {
        let mut sql = self.db.prepare_cached(
            "SELECT url,title,visited_at FROM visits ORDER BY visited_at DESC,id DESC LIMIT ?1",
        )?;
        let rows = sql.query_map([limit.min(HISTORY_KEEP_ENTRIES) as i64], |row| {
            Ok(HistoryEntry {
                url: row.get(0)?,
                title: row.get(1)?,
                visited_at: row.get(2)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn delete_visit(&self, visit: &HistoryEntry) -> Result<()> {
        self.db.execute(
            "DELETE FROM visits WHERE id =
             (SELECT max(id) FROM visits WHERE url=?1 AND visited_at=?2 AND title=?3)",
            params![visit.url, visit.visited_at, visit.title],
        )?;
        Ok(())
    }

    pub fn clear_history(&self) -> Result<()> {
        self.db.execute("DELETE FROM visits", [])?;
        self.db.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")?;
        Ok(())
    }

    pub(crate) fn keep_on_exit(&self) -> Result<KeepOnExit> {
        Ok(self.get("keep_on_exit")?.unwrap_or_default())
    }

    pub(crate) fn clear_unchecked(&self, keep: KeepOnExit) -> Result<()> {
        if keep.history && keep.bookmarks && keep.tabs && keep.downloads {
            return Ok(());
        }
        let before = self.db.total_changes();
        let tx = self.db.unchecked_transaction()?;
        if !keep.history {
            tx.execute("DELETE FROM visits", [])?;
        }
        if !keep.bookmarks {
            tx.execute("DELETE FROM icons", [])?;
            tx.execute("DELETE FROM documents WHERE key='bookmarks'", [])?;
        }
        if !keep.tabs {
            tx.execute("DELETE FROM documents WHERE key='session'", [])?;
        }
        if !keep.downloads {
            tx.execute("DELETE FROM documents WHERE key='downloads'", [])?;
        }
        tx.commit()?;
        if self.db.total_changes() != before {
            compact(&self.db)?;
        }
        Ok(())
    }

    pub fn export_bundle(
        &self,
        session: &Session,
        full: bool,
        password: Option<&str>,
    ) -> Result<Vec<u8>> {
        self.export_with_sites(session, full, password, &SiteData::default())
    }

    pub(crate) fn export_with_sites(
        &self,
        session: &Session,
        full: bool,
        password: Option<&str>,
        sites: &SiteData,
    ) -> Result<Vec<u8>> {
        use bun_transfer::{
            export_key_with_bookmarks, export_snapshot, unix_now, StorageFile, LIBRARY_DIR,
        };
        ensure!(!self.isolated, "Private profiles cannot be exported");
        let keep = self.keep_on_exit()?;
        let empty = Session {
            version: Session::VERSION,
            windows: Vec::new(),
        };
        let session = if keep.tabs { session } else { &empty };
        ensure!(
            session.windows.len() <= 16 && session.windows.iter().all(|w| w.tabs.len() <= 500),
            "current session is too large to restore"
        );
        let settings = self.settings()?;
        let bookmarks = if keep.bookmarks {
            Some(serde_json::to_vec(&self.bookmarks()?)?)
        } else {
            None
        };
        let version = env!("CARGO_PKG_VERSION");
        if !full {
            return export_key_with_bookmarks(
                &settings,
                session,
                bookmarks.as_deref(),
                version,
                unix_now(),
            )
            .map_err(anyhow::Error::msg);
        }
        ensure!(
            password.is_some_and(|p| !p.is_empty()),
            "snapshot password required"
        );
        sites.validate()?;
        let mut storage = Vec::new();
        let mut add = |name: &str, bytes| {
            storage.push(StorageFile {
                path: format!("{LIBRARY_DIR}/{name}"),
                bytes,
            })
        };
        if let Some(bytes) = bookmarks {
            add("bookmarks.json", bytes);
        }
        if keep.history {
            let mut history = Vec::new();
            for entry in self.history(HISTORY_KEEP_ENTRIES)?.iter().rev() {
                serde_json::to_writer(&mut history, entry)?;
                history.push(b'\n');
            }
            add("history.jsonl", history);
        }
        if keep.downloads {
            add("downloads.json", serde_json::to_vec(&self.downloads()?)?);
        }
        if !sites.local_storage.is_empty() {
            let bytes = serde_json::to_vec(&sites.local_storage)?;
            ensure!(
                bytes.len() <= 32 * 1024 * 1024,
                "snapshot local storage exceeds 32 MiB"
            );
            storage.push(StorageFile {
                path: bun_transfer::LOCAL_STORAGE.into(),
                bytes,
            });
        }
        export_snapshot(
            &serde_json::to_vec(&settings)?,
            &serde_json::to_vec(session)?,
            if keep.cookies { &sites.cookies } else { &[] },
            &storage,
            password,
            version,
            unix_now(),
        )
        .map_err(anyhow::Error::msg)
    }

    pub fn import_bundle(
        &self,
        bytes: &[u8],
        password: Option<&str>,
    ) -> Result<(Session, SiteData)> {
        self.import_selected(bytes, password, ImportOptions::ALL)
    }

    /// Return just the imported tabs so the window can append them without
    /// destroying live WebViews. Persist the combined session atomically.
    pub fn import_selected(
        &self,
        bytes: &[u8],
        password: Option<&str>,
        options: ImportOptions,
    ) -> Result<(Session, SiteData)> {
        let (session, sites, _) =
            self.apply_import(PreparedImport::read(bytes, password)?, options, None)?;
        Ok((session, sites))
    }

    pub(crate) fn finish_export(
        &self,
        revision: Revision,
        staged: tempfile::NamedTempFile,
        path: &Path,
        restart: Option<&[u8]>,
    ) -> Result<()> {
        // Encryption, file I/O and child preparation can take several seconds.
        // Keep the previous archive in place until the profile is revalidated.
        let tx = self.snapshot_transaction(revision)?;
        if let Some(digest) = restart {
            write(&tx, "resume_transfer", &digest)?;
        }
        staged.persist(path).context("could not save the export")?;
        tx.commit()
            .context("export saved but the profile transaction failed")
    }

    /// Only the pipe contents authorized by the last committed snapshot
    /// may resume a profile. No cookie or storage values go into SQLite.
    pub(crate) fn consume_restart(&self, bytes: &[u8]) -> Result<()> {
        let value = serde_json::to_string(&checksum(bytes))?;
        ensure!(
            self.db.execute(
                "DELETE FROM documents WHERE key='resume_transfer' AND value=?1",
                [value],
            )? == 1,
            "no matching snapshot restart for this profile"
        );
        Ok(())
    }

    pub(crate) fn backup_before_import(
        &self,
        session: &Session,
        sites: &SiteData,
        password: &str,
    ) -> Result<PendingBackup> {
        let bytes = self.export_with_sites(session, true, Some(password), sites)?;
        self.write_backup(&bytes)
    }

    fn write_backup(&self, bytes: &[u8]) -> Result<PendingBackup> {
        use std::io::Write;
        ensure!(bytes.len() <= TRANSFER_LIMIT, "backup exceeds 128 MiB");
        let dir = self.root.join("backups");
        std::fs::create_dir_all(&dir)?;
        let stamp = bun_transfer::date_stamp(bun_transfer::unix_now());
        let mut backup = tempfile::Builder::new()
            .prefix(&format!("before-import-{stamp}-"))
            .suffix(".bun")
            .tempfile_in(dir)?;
        backup.write_all(bytes)?;
        backup.as_file().sync_all()?;
        Ok(PendingBackup {
            file: backup,
            checksum: checksum(bytes),
        })
    }

    pub(crate) fn revision(&self) -> Result<Revision> {
        // total_changes is local to this connection. data_version only
        // advances for commits by *other* connections to the same database.
        Ok(Revision {
            local: self.db.total_changes(),
            external: self
                .db
                .query_row("PRAGMA data_version", [], |row| row.get(0))?,
        })
    }

    fn snapshot_transaction(&self, revision: Revision) -> Result<rusqlite::Transaction<'_>> {
        // Acquire the writer lock before checking, so no second Bun process
        // can change the profile between validation and replacement.
        let tx = rusqlite::Transaction::new_unchecked(&self.db, TransactionBehavior::Immediate)?;
        ensure!(
            self.revision()? == revision,
            "profile changed during the snapshot; please retry"
        );
        Ok(tx)
    }

    /// Only our last three automatic copies participate in rotation. Do not
    /// touch personal snapshots, older CEF folders or replaced files.
    pub(crate) fn rotate_backups(&self, latest: SavedBackup) -> Result<()> {
        const KEY: &str = "automatic_backups";
        let mut backups: Vec<SavedBackup> = self.get(KEY)?.unwrap_or_default();
        backups.insert(0, latest);
        let retained = &backups[..backups.len().min(3)];
        self.put(KEY, &retained)?;
        for old in backups.into_iter().skip(3) {
            if !old.name.starts_with("before-import-")
                || !old.name.ends_with(".bun")
                || old.name.contains(['/', '\\', ':'])
            {
                continue;
            }
            let path = self.root.join("backups").join(old.name);
            if std::fs::symlink_metadata(&path)
                .is_ok_and(|m| m.is_file() && m.len() <= TRANSFER_LIMIT as u64)
                && std::fs::read(&path).is_ok_and(|bytes| checksum(&bytes) == old.checksum)
            {
                std::fs::remove_file(path)?;
            }
        }
        Ok(())
    }
}

pub(crate) const TRANSFER_LIMIT: usize = 128 * 1024 * 1024;

pub(crate) fn checksum(bytes: &[u8]) -> Vec<u8> {
    ring::digest::digest(&ring::digest::SHA256, bytes)
        .as_ref()
        .to_vec()
}

pub(crate) struct PendingBackup {
    file: tempfile::NamedTempFile,
    checksum: Vec<u8>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Revision {
    local: u64,
    external: i64,
}

pub(crate) struct SnapshotCommit<'a> {
    pub revision: Revision,
    pub backup: PendingBackup,
    pub restart: Option<&'a [u8]>,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct SavedBackup {
    name: String,
    checksum: Vec<u8>,
}

impl PendingBackup {
    pub fn path(&self) -> &Path {
        self.file.path()
    }

    pub fn keep(self) -> Result<SavedBackup> {
        let name = self
            .path()
            .file_name()
            .context("missing backup name")?
            .to_string_lossy()
            .into_owned();
        self.file.keep()?;
        Ok(SavedBackup {
            name,
            checksum: self.checksum,
        })
    }
}

/// One decoded archive, shared by preview and commit. Decoding cannot touch
/// the current profile, and applying it never rereads the selected path.
pub(crate) struct PreparedImport {
    pub manifest: bun_transfer::Manifest,
    pub session: Session,
    pub settings: Settings,
    pub bookmarks: Option<Bookmarks>,
    downloads: Option<Downloads>,
    history: Option<Vec<HistoryEntry>>,
    pub sites: SiteData,
}

impl PreparedImport {
    pub fn has_history(&self) -> bool {
        self.history.is_some()
    }

    pub fn has_downloads(&self) -> bool {
        self.downloads.is_some()
    }

    pub fn read(bytes: &[u8], password: Option<&str>) -> Result<Self> {
        use bun_transfer::{read_key, read_manifest, read_snapshot, TransferKind, LIBRARY_DIR};
        use std::collections::HashSet;
        ensure!(
            bytes.len() <= TRANSFER_LIMIT,
            "transfer file exceeds 128 MiB"
        );
        let mut manifest = read_manifest(bytes).map_err(anyhow::Error::msg)?;
        let mut downloads = None;
        let mut history = None;
        let mut sites = SiteData::default();
        let (settings, session, bookmarks) = match manifest.kind {
            TransferKind::Key => {
                let key = read_key(bytes).map_err(anyhow::Error::msg)?;
                (key.settings, key.session, key.bookmarks)
            }
            TransferKind::Snapshot => {
                let snap = read_snapshot(bytes, password).map_err(anyhow::Error::msg)?;
                manifest.counts.storage_files = snap.storage.len();
                manifest.counts.cookies = snap.cookies.len();
                let mut bookmarks = None;
                for file in snap.storage {
                    if file.path == bun_transfer::LOCAL_STORAGE {
                        ensure!(
                            file.bytes.len() <= 32 * 1024 * 1024,
                            "snapshot local storage exceeds 32 MiB"
                        );
                        sites.local_storage = serde_json::from_slice(&file.bytes)?;
                        continue;
                    }
                    if let Some(name) = file.path.strip_prefix(&format!("{LIBRARY_DIR}/")) {
                        match name {
                            "bookmarks.json" => bookmarks = Some(file.bytes),
                            "downloads.json" => {
                                downloads = Some(serde_json::from_slice::<Downloads>(&file.bytes)?)
                            }
                            "history.jsonl" => {
                                let mut visits = Vec::new();
                                for line in file
                                    .bytes
                                    .split(|b| *b == b'\n')
                                    .filter(|line| !line.is_empty())
                                    .take(HISTORY_KEEP_ENTRIES)
                                {
                                    let entry: HistoryEntry = serde_json::from_slice(line)?;
                                    web_url(&entry.url)?;
                                    visits.push(entry);
                                }
                                history = Some(visits);
                            }
                            _ => {}
                        }
                    }
                }
                sites.cookies = snap.cookies;
                sites.validate()?;
                (snap.settings, snap.session, bookmarks)
            }
        };
        ensure!(session.windows.len() <= 16, "too many windows");
        for window in &session.windows {
            ensure!(window.tabs.len() <= 500, "too many tabs");
            for tab in &window.tabs {
                if !crate::tabs::internal(&tab.url) {
                    web_url(&tab.url)?;
                }
            }
        }
        let mut bookmarks = bookmarks
            .as_deref()
            .map(serde_json::from_slice::<Bookmarks>)
            .transpose()?;
        if let Some(items) = &mut bookmarks {
            let mut ids = HashSet::new();
            for item in &mut items.items {
                web_url(&item.url)?;
                ensure!(
                    item.id < u64::MAX && ids.insert(item.id),
                    "invalid bookmark ID"
                );
                if item
                    .icon
                    .as_ref()
                    .is_some_and(|s| !s.starts_with("data:image/png;base64,") || s.len() > 131072)
                {
                    item.icon = None;
                }
            }
        }
        if let Some(items) = &mut downloads {
            let mut ids = HashSet::new();
            for item in &mut items.items {
                crate::download::validate_url(&item.url)?;
                ensure!(
                    item.id < u64::MAX && ids.insert(item.id),
                    "invalid download ID"
                );
                // Paths in an archive are untrusted and may refer to a
                // completely different machine. Restore history only.
                item.path.clear();
                if item.state != "completed" {
                    item.state = "interrupted".into();
                }
            }
        }
        manifest.counts.tabs = session.tabs_len();
        manifest.counts.paused_sites = settings.disabled_sites.len();
        Ok(Self {
            manifest,
            session,
            settings,
            bookmarks,
            downloads,
            history,
            sites,
        })
    }
}

impl Profile {
    pub(crate) fn apply_import(
        &self,
        bundle: PreparedImport,
        options: ImportOptions,
        snapshot: Option<SnapshotCommit<'_>>,
    ) -> Result<(Session, SiteData, Option<SavedBackup>)> {
        ensure!(
            !self.isolated,
            "Private profiles cannot import profile data"
        );
        let PreparedImport {
            manifest,
            session,
            settings,
            bookmarks,
            downloads,
            history,
            sites,
        } = bundle;
        ensure!(
            options.settings || options.bookmarks || options.tabs != TabImport::Keep,
            "nothing to import"
        );
        ensure!(
            manifest.kind != bun_transfer::TransferKind::Snapshot || options == ImportOptions::ALL,
            "snapshots must be restored in full"
        );
        let tx = match &snapshot {
            Some(change) => self.snapshot_transaction(change.revision)?,
            None => self.db.unchecked_transaction()?,
        };
        if manifest.kind == bun_transfer::TransferKind::Snapshot {
            tx.execute("DELETE FROM documents WHERE key='resume_transfer'", [])?;
            if let Some(digest) = snapshot.as_ref().and_then(|s| s.restart) {
                write(&tx, "resume_transfer", &digest)?;
            }
        }
        if options.settings {
            ensure!(
                settings.custom_filters.len() <= 1024 * 1024 && settings.custom_lists.len() <= 16,
                "too many custom filters"
            );
            write(&tx, "settings", &settings.sanitized())?;
        }
        match options.tabs {
            TabImport::Keep => {}
            // Files written without the tabs category carry an empty session
            // for version 1 readers. Preserve the destination's open windows.
            _ if session.windows.is_empty() => {}
            TabImport::Replace => write(&tx, "session", &session)?,
            TabImport::Append => {
                let mut merged = self.session()?.unwrap_or_else(|| Session {
                    version: Session::VERSION,
                    windows: vec![],
                });
                let mut incoming = session.windows.iter().cloned();
                if let Some(first) = incoming.next() {
                    if let Some(current) = merged.windows.first_mut() {
                        ensure!(
                            current.tabs.len() + first.tabs.len() <= 500,
                            "too many tabs"
                        );
                        if !first.tabs.is_empty() {
                            current.active = current.tabs.len() + first.clamped_active();
                            current.tabs.extend(first.tabs);
                        }
                    } else {
                        merged.windows.push(first);
                    }
                }
                merged.windows.extend(incoming);
                ensure!(merged.windows.len() <= 16, "too many windows");
                write(&tx, "session", &merged)?;
            }
        }
        if let Some(items) = bookmarks.filter(|_| options.bookmarks) {
            write_bookmarks(&tx, &items)?;
        }
        if let Some(items) = downloads {
            write(&tx, "downloads", &items)?;
        }
        if let Some(history) = history {
            tx.execute("DELETE FROM visits", [])?;
            for entry in history {
                insert_visit(&tx, &entry)?;
            }
        }
        let recovery = snapshot.map(|s| s.backup.keep()).transpose()?;
        tx.commit()?;
        Ok((session, sites, recovery))
    }
}

fn write_bookmarks(db: &Connection, bookmarks: &Bookmarks) -> Result<()> {
    write(db, "bookmarks", bookmarks)?;
    db.execute("DELETE FROM icons WHERE url NOT IN
      (SELECT item.value->>'url' FROM documents,json_each(documents.value,'$.items') AS item WHERE documents.key='bookmarks')",[])?;
    Ok(())
}

#[test]
fn exit_selection_survives_reopen_and_shrinks_both_archives() {
    let dir = tempfile::tempdir().unwrap();
    let db = Profile::open(dir.path()).unwrap();
    let mut keep = db.keep_on_exit().unwrap();
    assert!(keep.history && keep.bookmarks && keep.passwords && keep.cookies);
    let session = Session {
        version: Session::VERSION,
        windows: vec![bun_core::session::SessionWindow {
            tabs: vec![bun_core::session::SessionTab {
                url: "https://session.test/".into(),
                title: "Test".into(),
            }],
            ..Default::default()
        }],
    };
    db.save_session(&session).unwrap();
    db.save_downloads(&Downloads::default()).unwrap();
    let mut marks = Bookmarks::default();
    for i in 0..100 {
        marks.add(format!("https://example.test/{i}"), "Example", i);
    }
    db.save_bookmarks(&marks).unwrap();
    db.save_icon("https://example.test/0", "data:image/png;base64,AAAA")
        .unwrap();
    db.visit(&HistoryEntry {
        url: "https://seen.test/".into(),
        title: "Seen".into(),
        visited_at: 1,
    })
    .unwrap();
    let sites = SiteData {
        cookies: vec![bun_transfer::StoredCookie {
            name: "test".into(),
            value: "fixture".into(),
            domain: "seen.test".into(),
            path: "/".into(),
            secure: true,
            httponly: true,
            expires: None,
            same_site: None,
        }],
        ..Default::default()
    };
    let export = |full| {
        db.export_with_sites(&session, full, Some("fixture"), &sites)
            .unwrap()
    };
    let original_key = export(false);
    let original = export(true);
    keep.bookmarks = false;
    keep.cookies = false;
    keep.tabs = false;
    keep.downloads = false;
    db.put("keep_on_exit", &keep).unwrap();
    let key = export(false);
    let archive = export(true);
    assert!(key.len() < original_key.len() && archive.len() < original.len());
    let contents = bun_transfer::read_snapshot(&archive, Some("fixture")).unwrap();
    assert!(contents.cookies.is_empty() && contents.session.windows.is_empty());
    assert_eq!(contents.storage.len(), 1);
    assert_eq!(contents.storage[0].path, "Bun Library/history.jsonl");
    assert!(bun_transfer::read_key(&key).unwrap().bookmarks.is_none());
    let backup = db
        .backup_before_import(&session, &sites, "fixture")
        .unwrap();
    let recovery =
        PreparedImport::read(&std::fs::read(backup.path()).unwrap(), Some("fixture")).unwrap();
    assert!(recovery.sites.cookies.is_empty() && recovery.session.windows.is_empty());
    assert!(recovery.bookmarks.is_none() && !recovery.has_downloads());
    assert!(recovery.has_history());
    // Missing categories should leave existing data alone, even on restore.
    db.import_bundle(&archive, Some("fixture")).unwrap();
    assert_eq!(db.session().unwrap(), Some(session.clone()));
    assert_eq!(db.bookmarks().unwrap().items.len(), 100);
    db.db
        .execute_batch("PRAGMA wal_checkpoint(TRUNCATE)")
        .unwrap();
    let before = db.path().metadata().unwrap().len();
    db.clear_unchecked(keep).unwrap();
    assert!(db.path().metadata().unwrap().len() < before);
    assert!(db.get::<Downloads>("downloads").unwrap().is_none());
    drop(db);
    let db = Profile::open(dir.path()).unwrap();
    assert_eq!(db.keep_on_exit().unwrap(), keep);
    assert!(db.session().unwrap().is_none());
    assert!(db.bookmarks().unwrap().items.is_empty());
    assert_eq!(db.history(5).unwrap().len(), 1);
    assert_eq!(
        db.db
            .query_row("SELECT count(*) FROM icons", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        0
    );
    db.import_bundle(&original, Some("fixture")).unwrap();
    assert_eq!(db.keep_on_exit().unwrap(), keep);
    assert_eq!(db.bookmarks().unwrap().items.len(), 100);
    db.clear_unchecked(KeepOnExit {
        history: false,
        ..Default::default()
    })
    .unwrap();
    assert!(db.history(5).unwrap().is_empty());
    assert_eq!(db.bookmarks().unwrap().items.len(), 100);
}

#[test]
fn history_title_updates_only_write_changes_to_the_latest_visit() {
    let root = tempfile::tempdir().unwrap();
    let profile = Profile::open(root.path()).unwrap();
    let url = "https://news.test/";
    for (visited_at, title) in [(1, "First"), (2, "Second")] {
        profile
            .visit(&HistoryEntry {
                url: url.into(),
                title: title.into(),
                visited_at,
            })
            .unwrap();
    }
    let before = profile.db.total_changes();
    profile.update_title(url, "Second").unwrap();
    assert_eq!(profile.db.total_changes(), before);
    profile.update_title(url, "New title").unwrap();
    assert_eq!(profile.db.total_changes(), before + 1);
    let visits = profile.history(2).unwrap();
    assert_eq!(visits[0].title, "New title");
    assert_eq!(visits[1].title, "First");
}

pub(crate) fn compact(db: &Connection) -> Result<()> {
    // Secure deletion is enabled on both databases. Rebuild only if the
    // transaction actually released pages, then truncate the old WAL.
    if db.query_row("PRAGMA freelist_count", [], |r| r.get::<_, i64>(0))? > 0 {
        db.execute_batch("VACUUM")?;
    }
    let busy: i32 = db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get(0))?;
    ensure!(busy == 0, "profile checkpoint busy");
    Ok(())
}

fn write(db: &Connection, key: &str, value: &impl Serialize) -> Result<()> {
    db.prepare_cached(
        "INSERT INTO documents VALUES (?1,?2)
        ON CONFLICT(key) DO UPDATE SET value=excluded.value WHERE value<>excluded.value",
    )?
    .execute(params![key, serde_json::to_string(value)?])?;
    Ok(())
}

fn insert_visit(db: &Connection, entry: &HistoryEntry) -> Result<()> {
    db.prepare_cached("INSERT INTO visits (url,title,visited_at) VALUES (?1,?2,?3)")?
        .execute(params![entry.url, entry.title, entry.visited_at])?;
    Ok(())
}

#[cfg(all(test, target_arch = "x86_64", any(windows, target_os = "linux")))]
#[test]
fn export_refuses_a_session_that_cannot_be_restored() {
    let dir = tempfile::tempdir().unwrap();
    let db = Profile::open(dir.path()).unwrap();
    let session = Session {
        version: Session::VERSION,
        windows: vec![Default::default(); 17],
    };
    assert!(db.export_bundle(&session, false, None).is_err());
    assert!(db.export_bundle(&session, true, Some("fixture")).is_err());
}

#[cfg(all(test, target_arch = "x86_64", any(windows, target_os = "linux")))]
#[test]
fn changes_during_snapshot_backup_prevent_replacement() {
    let dir = tempfile::tempdir().unwrap();
    let db = Profile::open(dir.path()).unwrap();
    let other = Profile::open(dir.path()).unwrap();
    let old = db.revision().unwrap();
    drop(db.snapshot_transaction(old).unwrap());
    let mut prefs = other.settings().unwrap();
    prefs.downloads_ask = !prefs.downloads_ask;
    other.save_settings(&prefs).unwrap();
    assert!(
        db.snapshot_transaction(old).is_err(),
        "missed a write from a second connection"
    );
    assert_eq!(db.settings().unwrap().downloads_ask, prefs.downloads_ask);
    let latest = db.revision().unwrap();
    db.put("welcome", &true).unwrap();
    assert!(
        db.snapshot_transaction(latest).is_err(),
        "missed a write on the UI connection"
    );
}

#[cfg(all(test, target_arch = "x86_64", any(windows, target_os = "linux")))]
#[test]
fn snapshot_restart_only_accepts_the_committed_data_once() {
    let dir = tempfile::tempdir().unwrap();
    let db = Profile::open(dir.path()).unwrap();
    let packet = b"fixture: approved data";
    assert!(db.consume_restart(packet).is_err());
    let target = dir.path().join("archive.bun");
    let publish = || {
        db.finish_export(
            db.revision().unwrap(),
            bun_transfer::stage_file(&target, b"archive").unwrap(),
            &target,
            Some(&checksum(packet)),
        )
    };
    std::fs::create_dir(&target).unwrap();
    assert!(publish().is_err());
    assert!(db.consume_restart(packet).is_err());
    std::fs::remove_dir(&target).unwrap();
    publish().unwrap();
    assert!(db.consume_restart(b"other data").is_err());
    drop(db);
    let db = Profile::open(dir.path()).unwrap();
    db.consume_restart(packet).unwrap();
    assert!(db.consume_restart(packet).is_err());
}

#[cfg(all(test, target_arch = "x86_64", any(windows, target_os = "linux")))]
#[test]
fn rotate_only_unmodified_automatic_backups_after_successful_imports() {
    let temp = tempfile::tempdir().unwrap();
    let db = Profile::open(temp.path()).unwrap();
    let dir = db.root.join("backups");
    std::fs::create_dir(&dir).unwrap();
    let manual = dir.join("before-import-personal.bun");
    std::fs::write(&manual, b"personal").unwrap();
    let save = |index| {
        let backup = db.write_backup(&[index]).unwrap();
        let path = backup.path().to_owned();
        db.rotate_backups(backup.keep().unwrap()).unwrap();
        path
    };
    let replaced = save(1);
    std::fs::write(&replaced, b"changed").unwrap();
    let oldest = save(2);
    let retained = [save(3), save(4), save(5)];
    assert!(!oldest.exists());
    assert!(retained.iter().all(|p| p.is_file()));
    assert_eq!(std::fs::read(manual).unwrap(), b"personal");
    assert_eq!(std::fs::read(replaced).unwrap(), b"changed");
    let unconfirmed = db.write_backup(&[6]).unwrap();
    let path = unconfirmed.path().to_owned();
    drop(unconfirmed);
    assert!(!path.exists());
    assert!(retained.iter().all(|p| p.is_file()));
}
