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
use serde::{de::DeserializeOwned, Serialize};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

pub struct Profile {
    db: Connection,
    pub root: PathBuf,
}

impl Profile {
    pub fn open(root: &Path) -> Result<Self> {
        std::fs::create_dir_all(root)?;
        let mut db = Connection::open(root.join("bun.sqlite3")).context("open profile database")?;
        db.busy_timeout(Duration::from_secs(2))?;
        db.execute_batch(
            "PRAGMA journal_mode=WAL;
                          PRAGMA synchronous=NORMAL;
                          PRAGMA trusted_schema=OFF;
                          PRAGMA secure_delete=ON;",
        )?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let version: u32 = tx.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        ensure!(version <= 1, "profile requires a newer version of Bun");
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
        tx.commit()?;
        Ok(Self {
            db,
            root: root.into(),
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

    pub fn settings(&self) -> Result<Settings> {
        Ok(self
            .get::<Settings>("settings")?
            .unwrap_or_default()
            .sanitized())
    }

    pub fn save_settings(&self, settings: &Settings) -> Result<()> {
        self.put("settings", settings)
    }

    pub fn session(&self) -> Result<Option<Session>> {
        self.get("session")
    }

    pub fn save_session(&self, session: &Session) -> Result<()> {
        self.put("session", session)
    }

    pub fn bookmarks(&self) -> Result<Bookmarks> {
        Ok(self.get("bookmarks")?.unwrap_or_default())
    }

    pub fn save_bookmarks(&self, bookmarks: &Bookmarks) -> Result<()> {
        self.put("bookmarks", bookmarks)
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
        self.db.execute(
            "UPDATE visits SET title=?2 WHERE id =
            (SELECT max(id) FROM visits WHERE url=?1)",
            params![url, title],
        )?;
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
