//! Small persistent user-facing stores kept in the profile root:
//! `bookmarks.json`, `history.jsonl` and `downloads.json`.
//!
//! All writes are atomic (temporary sibling + rename) except the history
//! log, which is append-only and compacted when it grows too large.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::Path;

use serde::{Deserialize, Serialize};

/// Soft size limit of `history.jsonl` before it is compacted.
pub const HISTORY_MAX_BYTES: u64 = 4 * 1024 * 1024;
/// Number of newest visits kept when compacting the history log.
pub const HISTORY_KEEP_ENTRIES: usize = 4000;

fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "store".to_string());
    let tmp = path.with_file_name(format!("{name}.tmp"));
    fs::write(&tmp, bytes)?;
    fs::rename(&tmp, path).inspect_err(|_| {
        let _ = fs::remove_file(&tmp);
    })
}

// ── Bookmarks ───────────────────────────────────────────────────────────

fn is_false(value: &bool) -> bool {
    !*value
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Bookmark {
    pub id: u64,
    pub title: String,
    pub url: String,
    pub created_at: i64,
    /// Legacy site icon from older `bookmarks.json` files. New icons live in
    /// the separate `bookmark-icons.json` cache and are never serialized here,
    /// so edits to titles/bookmarks don't rewrite base64 icon data.
    #[serde(default, skip_serializing)]
    pub icon: Option<String>,
    /// True once the user renamed the bookmark by hand; automatic title
    /// updates from visited pages leave it alone afterwards.
    #[serde(default, skip_serializing_if = "is_false")]
    pub custom_title: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "StoredBookmarks")]
pub struct Bookmarks {
    pub version: u32,
    pub items: Vec<Bookmark>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct StoredBookmarks {
    version: u32,
    items: Vec<Bookmark>,
}

impl From<StoredBookmarks> for Bookmarks {
    fn from(mut stored: StoredBookmarks) -> Self {
        // Older profiles and archives were displayed newest first, with ties
        // in file order. Capture that layout once, including tied timestamps.
        if stored.version < Self::VERSION {
            stored
                .items
                .sort_by_key(|m| std::cmp::Reverse(m.created_at));
            stored.items.reverse();
        }
        Self {
            version: stored.version.max(Self::VERSION),
            items: stored.items,
        }
    }
}

impl Default for Bookmarks {
    fn default() -> Self {
        Self {
            version: Self::VERSION,
            items: Vec::new(),
        }
    }
}

impl Bookmarks {
    const VERSION: u32 = 2;

    /// The last stored item is the first tile, so adding a bookmark still
    /// puts it at the front without disturbing the user's order.
    pub fn display_order(&self) -> impl ExactSizeIterator<Item = &Bookmark> + DoubleEndedIterator {
        self.items.iter().rev()
    }

    /// Move a tile into the target's slot, shifting intervening tiles by one.
    pub fn move_to(&mut self, id: u64, target: u64) -> bool {
        let position = |id| self.items.iter().position(|m| m.id == id);
        let (Some(from), Some(to)) = (position(id), position(target)) else {
            return false;
        };
        if from == to {
            return false;
        }
        let mark = self.items.remove(from);
        self.items.insert(to, mark);
        true
    }

    /// Loads bookmarks; a missing or malformed file yields an empty list.
    pub fn load(path: &Path) -> Bookmarks {
        let Ok(text) = fs::read_to_string(path) else {
            return Bookmarks::default();
        };
        let mut bookmarks: Bookmarks = serde_json::from_str(&text).unwrap_or_default();
        // Drop duplicates / blank URLs defensively.
        bookmarks.items.retain(|b| !b.url.is_empty());
        bookmarks
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        let json = serde_json::to_vec_pretty(self).map_err(io::Error::other)?;
        write_atomic(path, &json)
    }

    pub fn contains(&self, url: &str) -> bool {
        self.items.iter().any(|b| b.url == url)
    }

    pub fn find_by_url(&self, url: &str) -> Option<&Bookmark> {
        self.items.iter().find(|b| b.url == url)
    }

    fn next_id(&self) -> u64 {
        self.items.iter().map(|b| b.id).max().unwrap_or(0) + 1
    }

    /// Adds a bookmark unless the URL is already bookmarked.
    pub fn add(&mut self, url: impl Into<String>, title: impl Into<String>, now: i64) -> &Bookmark {
        let url = url.into();
        if let Some(pos) = self.items.iter().position(|b| b.url == url) {
            return &self.items[pos];
        }
        let id = self.next_id();
        self.items.push(Bookmark {
            id,
            title: title.into(),
            url,
            created_at: now,
            icon: None,
            custom_title: false,
        });
        self.items.last().expect("just pushed")
    }

    /// Adds the URL if missing, removes it otherwise. Returns `true` when the
    /// URL is bookmarked afterwards.
    pub fn toggle(&mut self, url: &str, title: &str, now: i64) -> bool {
        if let Some(pos) = self.items.iter().position(|b| b.url == url) {
            self.items.remove(pos);
            false
        } else {
            self.add(url, title, now);
            true
        }
    }

    pub fn remove(&mut self, id: u64) -> bool {
        let before = self.items.len();
        self.items.retain(|b| b.id != id);
        self.items.len() != before
    }

    pub fn rename(&mut self, id: u64, title: &str) -> bool {
        match self.items.iter_mut().find(|b| b.id == id) {
            Some(bookmark) => {
                bookmark.title = title.to_string();
                bookmark.custom_title = true;
                true
            }
            None => false,
        }
    }

    /// Updates the title of the bookmark for `url` from a visited page title,
    /// unless the user renamed that bookmark manually.
    pub fn update_auto_title(&mut self, url: &str, title: &str) -> bool {
        let title = title.trim();
        if title.is_empty() {
            return false;
        }
        match self.items.iter_mut().find(|b| b.url == url) {
            Some(bookmark) if !bookmark.custom_title && bookmark.title != title => {
                bookmark.title = title.to_string();
                true
            }
            _ => false,
        }
    }
}

// ── Bookmark icons cache ─────────────────────────────────────────────────

/// File name of the local site-icon cache (next to `bookmarks.json`).
pub const BOOKMARK_ICONS_FILE: &str = "bookmark-icons.json";

/// Separate cache of locally fetched site icons keyed by bookmark URL.
///
/// Keeping icons out of `bookmarks.json` means renaming, reordering or adding
/// a bookmark only rewrites a tiny titles file instead of megabytes of base64
/// image data.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct BookmarkIcons {
    pub version: u32,
    pub icons: std::collections::BTreeMap<String, String>,
}

impl Default for BookmarkIcons {
    fn default() -> Self {
        Self {
            version: 1,
            icons: std::collections::BTreeMap::new(),
        }
    }
}

impl BookmarkIcons {
    /// Loads the icon cache; a missing or malformed file yields an empty map.
    pub fn load(path: &Path) -> BookmarkIcons {
        let Ok(text) = fs::read_to_string(path) else {
            return BookmarkIcons::default();
        };
        let mut icons: BookmarkIcons = serde_json::from_str(&text).unwrap_or_default();
        icons
            .icons
            .retain(|url, icon| !url.is_empty() && !icon.is_empty());
        icons
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        let json = serde_json::to_vec_pretty(self).map_err(io::Error::other)?;
        write_atomic(path, &json)
    }

    pub fn get(&self, url: &str) -> Option<&str> {
        self.icons.get(url).map(String::as_str)
    }

    /// Stores (or clears) the icon for `url`; returns `true` if it changed.
    pub fn set(&mut self, url: &str, icon: Option<&str>) -> bool {
        let icon = icon.map(str::trim).filter(|value| !value.is_empty());
        match icon {
            Some(icon) => {
                if self.icons.get(url).map(String::as_str) == Some(icon) {
                    return false;
                }
                self.icons.insert(url.to_string(), icon.to_string());
                true
            }
            None => self.icons.remove(url).is_some(),
        }
    }

    /// Drops cached icons whose URLs are no longer bookmarked.
    pub fn retain_urls<'a, I: IntoIterator<Item = &'a str>>(&mut self, urls: I) -> bool {
        let keep: std::collections::HashSet<&str> = urls.into_iter().collect();
        let before = self.icons.len();
        self.icons.retain(|url, _| keep.contains(url.as_str()));
        self.icons.len() != before
    }
}

// ── History ─────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryEntry {
    pub url: String,
    pub title: String,
    /// Unix seconds.
    pub visited_at: i64,
}

/// Appends one visit to the JSON-lines history log.
pub fn append_history(path: &Path, entry: &HistoryEntry) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let line = serde_json::to_string(entry).map_err(io::Error::other)?;
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    writeln!(file, "{line}")
}

/// Loads up to `limit` newest visits (newest first). Malformed lines are
/// skipped so a truncated tail never breaks the whole history.
pub fn load_history(path: &Path, limit: usize) -> Vec<HistoryEntry> {
    let Ok(text) = fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut entries: Vec<HistoryEntry> = text
        .lines()
        .filter_map(|line| serde_json::from_str::<HistoryEntry>(line).ok())
        .collect();
    entries.reverse();
    entries.truncate(limit);
    entries
}

/// Rewrites the log (oldest first) through the atomic temp+rename path.
fn rewrite_history_oldest_first(
    path: &Path,
    entries_oldest_first: &[HistoryEntry],
) -> io::Result<()> {
    let mut bytes = Vec::new();
    for entry in entries_oldest_first {
        let line = serde_json::to_string(entry).map_err(io::Error::other)?;
        bytes.extend_from_slice(line.as_bytes());
        bytes.push(b'\n');
    }
    write_atomic(path, &bytes)
}

/// Reverses a newest-first list into the on-disk (oldest-first) order.
fn oldest_first(mut newest_first: Vec<HistoryEntry>) -> Vec<HistoryEntry> {
    newest_first.reverse();
    newest_first
}

/// Removes every visit matching `(url, visited_at)`.
pub fn remove_history_entry(path: &Path, url: &str, visited_at: i64) -> io::Result<()> {
    let entries = load_history(path, usize::MAX);
    let kept: Vec<HistoryEntry> = entries
        .into_iter()
        .filter(|e| !(e.url == url && e.visited_at == visited_at))
        .collect();
    rewrite_history_oldest_first(path, &oldest_first(kept))
}

/// Deletes the whole history log.
pub fn clear_history(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err),
    }
}

/// Compacts the log when it grows past `max_bytes`, keeping the newest
/// `keep` visits.
pub fn prune_history(path: &Path, max_bytes: u64, keep: usize) -> io::Result<()> {
    let Ok(meta) = fs::metadata(path) else {
        return Ok(());
    };
    if meta.len() <= max_bytes {
        return Ok(());
    }
    let newest = load_history(path, keep);
    rewrite_history_oldest_first(path, &oldest_first(newest))
}

// ── Downloads ───────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadRecord {
    pub id: u64,
    pub url: String,
    pub filename: String,
    pub path: String,
    #[serde(default)]
    pub total_bytes: i64,
    #[serde(default)]
    pub received_bytes: i64,
    /// `"progress"` | `"paused"` | `"completed"` | `"cancelled"` | `"interrupted"`
    pub state: String,
    pub started_at: i64,
    #[serde(default)]
    pub finished_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Downloads {
    pub version: u32,
    pub items: Vec<DownloadRecord>,
}

impl Default for Downloads {
    fn default() -> Self {
        Self {
            version: 1,
            items: Vec::new(),
        }
    }
}

impl Downloads {
    /// Loads the download list. Transient states from a previous run are
    /// turned into `"interrupted"` because the process is gone.
    pub fn load(path: &Path) -> Downloads {
        let Ok(text) = fs::read_to_string(path) else {
            return Downloads::default();
        };
        let mut downloads: Downloads = serde_json::from_str(&text).unwrap_or_default();
        for item in &mut downloads.items {
            if item.state == "progress" || item.state == "paused" {
                item.state = "interrupted".to_string();
            }
        }
        downloads
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        let json = serde_json::to_vec_pretty(self).map_err(io::Error::other)?;
        write_atomic(path, &json)
    }

    pub fn next_id(&self) -> u64 {
        self.items.iter().map(|d| d.id).max().unwrap_or(0) + 1
    }

    pub fn get_mut(&mut self, id: u64) -> Option<&mut DownloadRecord> {
        self.items.iter_mut().find(|d| d.id == id)
    }

    pub fn remove(&mut self, id: u64) -> bool {
        let before = self.items.len();
        self.items.retain(|d| d.id != id);
        self.items.len() != before
    }
}

// ── Tests ───────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "bun-library-test-{}-{}-{}",
            std::process::id(),
            name,
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn bookmarks_toggle_rename_remove_round_trip() {
        let dir = temp_dir("bookmarks");
        let path = dir.join("bookmarks.json");
        let mut b = Bookmarks::load(&path);
        assert!(b.items.is_empty());
        assert!(b.toggle("https://a.example/", "A", 10));
        assert!(b.contains("https://a.example/"));
        assert_eq!(b.items[0].id, 1);
        assert!(!b.toggle("https://a.example/", "A", 11));
        assert!(!b.contains("https://a.example/"));
        let added = b.add("https://b.example/", "B", 20).clone();
        assert_eq!(added.id, 1);
        // Adding the same URL again is a no-op (keeps the original id/title).
        assert_eq!(b.add("https://b.example/", "B2", 21).id, 1);
        assert_eq!(b.items.len(), 1);
        assert!(b.rename(1, "Bee"));
        assert!(!b.rename(99, "nope"));
        b.save(&path).unwrap();
        let loaded = Bookmarks::load(&path);
        assert_eq!(loaded, b);
        assert_eq!(loaded.items[0].title, "Bee");
        assert_eq!(loaded.items.len(), 1);
        // Corrupt file -> empty list.
        fs::write(&path, b"{oops").unwrap();
        assert!(Bookmarks::load(&path).items.is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn bookmarks_keep_the_previous_grid_order_until_moved() {
        // The old grid sorted by date, preserving file order for tied dates.
        let mut b: Bookmarks = serde_json::from_str(
            r#"{"version":1,"items":[
                {"id":1,"title":"A","url":"https://a.example/","createdAt":20},
                {"id":2,"title":"B","url":"https://b.example/","createdAt":10},
                {"id":3,"title":"C","url":"https://c.example/","createdAt":20}
            ]}"#,
        )
        .unwrap();
        let ids = |b: &Bookmarks| b.display_order().map(|m| m.id).collect::<Vec<_>>();
        assert_eq!(ids(&b), [1, 3, 2]);
        assert!(b.rename(1, "Custom"));
        let original = b.find_by_url("https://a.example/").unwrap().clone();
        assert!(b.move_to(1, 2));
        assert_eq!(ids(&b), [3, 2, 1]);
        let mut restored: Bookmarks =
            serde_json::from_slice(&serde_json::to_vec(&b).unwrap()).unwrap();
        assert_eq!(ids(&restored), [3, 2, 1]);
        assert_eq!(restored.display_order().next_back(), Some(&original));
        assert!(restored.move_to(1, 3));
        assert_eq!(ids(&restored), [1, 3, 2]);
        restored.add("https://d.example/", "D", 21);
        assert_eq!(ids(&restored), [4, 1, 3, 2]);
    }

    #[test]
    fn bookmarks_ignore_same_or_missing_drop_targets() {
        let mut b = Bookmarks::default();
        b.add("https://a.example/", "A", 10);
        b.add("https://b.example/", "B", 20);
        let original = b.clone();
        assert!(!b.move_to(1, 1));
        assert!(!b.move_to(1, 99));
        assert!(!b.move_to(99, 2));
        assert_eq!(b, original);
    }

    #[test]
    fn bookmarks_icon_and_auto_title_round_trip() {
        let dir = temp_dir("bookmarks-meta");
        let path = dir.join("bookmarks.json");
        // Legacy files (no icon / customTitle) load with defaults.
        fs::write(
            &path,
            r#"{"version":1,"items":[{"id":1,"title":"Old","url":"https://old.example/","createdAt":5}]}"#,
        )
        .unwrap();
        let mut b = Bookmarks::load(&path);
        assert_eq!(b.items[0].icon, None);
        assert!(!b.items[0].custom_title);
        assert!(b.update_auto_title("https://old.example/", "Old — new title"));
        assert_eq!(b.items[0].title, "Old — new title");
        assert!(
            !b.update_auto_title("https://old.example/", "  "),
            "blank ignored"
        );
        assert!(!b.update_auto_title("https://missing.example/", "Nope"));
        b.add("https://b.example/", "Bee", 20);
        assert!(!b.items[1].custom_title);
        assert!(b.rename(2, "Custom Bee"));
        assert!(b.items[1].custom_title);
        assert!(
            !b.update_auto_title("https://b.example/", "Page title"),
            "manual rename wins"
        );
        assert_eq!(b.items[1].title, "Custom Bee");
        b.save(&path).unwrap();
        let raw = fs::read_to_string(&path).unwrap();
        assert!(raw.contains("\"customTitle\": true"), "{raw}");
        assert!(
            !raw.contains("\"icon\""),
            "icons must stay out of bookmarks.json: {raw}"
        );
        let loaded = Bookmarks::load(&path);
        assert_eq!(loaded, b);

        // Legacy inline icons still deserialize so the app can migrate them
        // into the separate cache, but saving never writes them back.
        fs::write(
            &path,
            r#"{"version":1,"items":[{"id":1,"title":"Old","url":"https://old.example/","createdAt":5,"icon":"data:image/png;base64,AAAA"}]}"#,
        )
        .unwrap();
        let legacy = Bookmarks::load(&path);
        assert_eq!(
            legacy.items[0].icon.as_deref(),
            Some("data:image/png;base64,AAAA")
        );
        legacy.save(&path).unwrap();
        assert!(!fs::read_to_string(&path).unwrap().contains("\"icon\""));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn bookmark_icons_cache_round_trip_and_prune() {
        let dir = temp_dir("bookmark-icons");
        let path = dir.join(BOOKMARK_ICONS_FILE);
        assert!(BookmarkIcons::load(&path).icons.is_empty());
        let mut icons = BookmarkIcons::load(&path);
        assert!(icons.set("https://a.example/", Some("data:image/png;base64,AAAA")));
        assert!(!icons.set("https://a.example/", Some("data:image/png;base64,AAAA")));
        assert!(icons.set("https://b.example/", Some("data:image/png;base64,BBBB")));
        assert_eq!(
            icons.get("https://a.example/"),
            Some("data:image/png;base64,AAAA")
        );
        icons.save(&path).unwrap();
        let mut loaded = BookmarkIcons::load(&path);
        assert_eq!(loaded, icons);
        let raw = fs::read_to_string(&path).unwrap();
        assert!(raw.contains("https://a.example/"), "{raw}");
        assert!(loaded.retain_urls(["https://a.example/"]));
        assert!(!loaded.retain_urls(["https://a.example/"]));
        assert!(loaded.get("https://b.example/").is_none());
        let mut cleared = loaded;
        assert!(cleared.set("https://a.example/", None));
        assert!(!cleared.set("https://a.example/", None));
        assert!(cleared.icons.is_empty());
        // Malformed cache file -> empty map.
        fs::write(&path, b"{oops").unwrap();
        assert!(BookmarkIcons::load(&path).icons.is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn history_append_load_remove_clear() {
        let dir = temp_dir("history");
        let path = dir.join("history.jsonl");
        assert!(load_history(&path, 10).is_empty());
        for i in 1..=5 {
            append_history(
                &path,
                &HistoryEntry {
                    url: format!("https://e.example/{i}"),
                    title: format!("T{i}"),
                    visited_at: i,
                },
            )
            .unwrap();
        }
        let all = load_history(&path, 100);
        assert_eq!(all.len(), 5);
        assert_eq!(all[0].visited_at, 5, "newest first");
        assert_eq!(load_history(&path, 2).len(), 2);
        remove_history_entry(&path, "https://e.example/3", 3).unwrap();
        let left = load_history(&path, 100);
        assert_eq!(left.len(), 4);
        assert!(left.iter().all(|e| e.visited_at != 3));
        assert_eq!(left[0].visited_at, 5, "order preserved after removal");
        // A malformed tail line must not break loading.
        let mut file = OpenOptions::new().append(true).open(&path).unwrap();
        writeln!(file, "{{broken").unwrap();
        assert_eq!(load_history(&path, 100).len(), 4);
        clear_history(&path).unwrap();
        assert!(load_history(&path, 100).is_empty());
        clear_history(&path).unwrap(); // idempotent
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn history_prunes_when_large() {
        let dir = temp_dir("prune");
        let path = dir.join("history.jsonl");
        for i in 1..=200 {
            append_history(
                &path,
                &HistoryEntry {
                    url: format!("https://e.example/{i}"),
                    title: "x".repeat(40),
                    visited_at: i,
                },
            )
            .unwrap();
        }
        prune_history(&path, 2000, 10).unwrap();
        let left = load_history(&path, 1000);
        assert_eq!(left.len(), 10);
        assert_eq!(left[0].visited_at, 200, "keeps the newest entries");
        assert_eq!(left[9].visited_at, 191);
        prune_history(&path, u64::MAX, 10).unwrap(); // no-op when small
        assert_eq!(load_history(&path, 1000).len(), 10);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn downloads_round_trip_and_interrupt_on_load() {
        let dir = temp_dir("downloads");
        let path = dir.join("downloads.json");
        let mut d = Downloads::load(&path);
        assert_eq!(d.next_id(), 1);
        d.items.push(DownloadRecord {
            id: 1,
            url: "https://e.example/file.bin".into(),
            filename: "file.bin".into(),
            path: "C:\\Users\\x\\Downloads\\file.bin".into(),
            total_bytes: 1000,
            received_bytes: 400,
            state: "progress".into(),
            started_at: 50,
            finished_at: None,
        });
        d.items.push(DownloadRecord {
            id: 2,
            url: "https://e.example/done.zip".into(),
            filename: "done.zip".into(),
            path: "C:\\Users\\x\\Downloads\\done.zip".into(),
            total_bytes: 10,
            received_bytes: 10,
            state: "completed".into(),
            started_at: 40,
            finished_at: Some(45),
        });
        assert_eq!(d.next_id(), 3);
        d.save(&path).unwrap();
        let mut loaded = Downloads::load(&path);
        assert_eq!(loaded.items.len(), 2);
        assert_eq!(loaded.items[0].state, "interrupted");
        assert_eq!(loaded.items[1].state, "completed");
        assert!(loaded.remove(1));
        assert!(!loaded.remove(99));
        assert!(loaded.get_mut(2).is_some());
        loaded.save(&path).unwrap();
        assert_eq!(Downloads::load(&path).items.len(), 1);
        let _ = fs::remove_dir_all(&dir);
    }
}
