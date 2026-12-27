//! Portable Bun transfer files (`.bun`).
//!
//! A `.bun` file is a zip archive with a readable `manifest.json` plus the
//! payload. Two kinds exist:
//!
//! * **Settings key** (`key`): `settings.json` + `session.json` (layout,
//!   shield, paused sites, privacy switches, open tabs and window placement).
//!   Unencrypted; tabs and bookmarks can contain private URLs.
//! * **Full snapshot** (`snapshot`): settings, session, `cookies.json` and
//!   `storage/...` (library, and site data in older archives).
//!   The desktop exporter encrypts the payload with Argon2id +
//!   XChaCha20-Poly1305; the encrypted payload lives in `payload.bin` while
//!   the manifest stays readable for previews and password prompts.
//!
//! Reading untrusted files is defensive: entry names are normalised and
//! checked (no absolute paths, `..`, drive letters), the total uncompressed
//! size is capped and KDF parameters from the manifest are validated.

use std::fs;
use std::io::{Cursor, Read, Write};
use std::path::Path;
#[cfg(test)]
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{Key, XChaCha20Poly1305, XNonce};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use bun_core::session::Session;
use bun_core::settings::Settings;

/// Marker written into every manifest.
pub const FORMAT: &str = "bun-transfer";
/// Version of the container / manifest schema understood by this build.
pub const FORMAT_VERSION: u32 = 1;
/// File extension suggested by the save/open dialogs.
pub const FILE_EXTENSION: &str = "bun";

const AEAD_AAD: &[u8] = b"bun-transfer-v1";

/// Argon2id parameters (OWASP-recommended interactive minimum).
pub const KDF_M_COST_KIB: u32 = 19_456;
pub const KDF_T_COST: u32 = 2;
pub const KDF_P_COST: u32 = 1;
const SALT_LEN: usize = 16;
const NONCE_LEN: usize = 24;
const KEY_LEN: usize = 32;

// Import guards against zip bombs / abused archives.
const MAX_ENTRIES: usize = 20_000;
const MAX_TOTAL_BYTES: u64 = 1024 * 1024 * 1024;

/// Manifest contents for a light key.
pub const CONTENTS_KEY: &[&str] = &["settings", "session"];
/// Legacy site storage directories recognized in version 1 archives.
/// Caches (`Cache`, `Code Cache`, GPU caches, ...) are deliberately excluded.
pub const SNAPSHOT_DIRS: &[&str] = &[
    "Local Storage",
    "IndexedDB",
    "Session Storage",
    "WebStorage",
];
/// SQLite history database (copied as a single file after a clean shutdown).
pub const HISTORY_FILE: &str = "History";
/// Reserved snapshot storage folder for Bun's own root-level library files
/// (bookmarks, history log, downloads list).
pub const LIBRARY_DIR: &str = "Bun Library";
/// Root-level profile files included in a full snapshot.
pub const LIBRARY_FILES: &[&str] = &["bookmarks.json", "history.jsonl", "downloads.json"];
/// Portable Web Storage is consumed in memory, never extracted into the profile.
pub const LOCAL_STORAGE: &str = "Bun Library/local-storage.json";
/// File name of the bundled bookmarks list inside a settings key.
pub const KEY_BOOKMARKS_FILE: &str = "bookmarks.json";

type Res<T> = Result<T, String>;

fn zip_err(err: impl std::fmt::Display) -> String {
    format!("archive error: {err}")
}

/// Current time as Unix seconds.
pub fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// `YYYYMMDD-HHMM` UTC stamp for default file names and backup folders.
pub fn date_stamp(unix: i64) -> String {
    let days = unix.div_euclid(86_400);
    let rem = unix.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    let hour = rem / 3600;
    let minute = (rem % 3600) / 60;
    format!("{year:04}{month:02}{day:02}-{hour:02}{minute:02}")
}

/// Howard Hinnant's `civil_from_days` (days since 1970-01-01 -> y/m/d).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

// ── Hex helpers (no external dependency) ────────────────────────────────

pub fn to_hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(DIGITS[(b >> 4) as usize] as char);
        out.push(DIGITS[(b & 0x0f) as usize] as char);
    }
    out
}

pub fn from_hex(text: &str) -> Option<Vec<u8>> {
    let bytes = text.as_bytes();
    if !bytes.len().is_multiple_of(2) {
        return None;
    }
    let nibble = |c: u8| -> Option<u8> {
        match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'a'..=b'f' => Some(c - b'a' + 10),
            b'A'..=b'F' => Some(c - b'A' + 10),
            _ => None,
        }
    };
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.chunks(2) {
        out.push((nibble(pair[0])? << 4) | nibble(pair[1])?);
    }
    Some(out)
}

// ── Manifest & payload types ────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TransferKind {
    Key,
    Snapshot,
}

impl TransferKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            TransferKind::Key => "key",
            TransferKind::Snapshot => "snapshot",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Counts {
    pub tabs: usize,
    pub paused_sites: usize,
    pub cookies: usize,
    pub storage_files: usize,
    pub history: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CipherInfo {
    pub kdf: String,
    pub m_cost: u32,
    pub t_cost: u32,
    pub p_cost: u32,
    /// Hex-encoded random salt.
    pub salt: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    pub format: String,
    pub format_version: u32,
    pub kind: TransferKind,
    /// Unix seconds.
    pub created_at: i64,
    pub app_version: String,
    pub encrypted: bool,
    pub contents: Vec<String>,
    #[serde(default)]
    pub counts: Counts,
    #[serde(default)]
    pub cipher: Option<CipherInfo>,
}

/// One cookie exported from or imported into a WebView cookie store.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredCookie {
    pub name: String,
    pub value: String,
    pub domain: String,
    pub path: String,
    #[serde(default)]
    pub secure: bool,
    #[serde(default)]
    pub httponly: bool,
    /// Expiry as Unix seconds; `None` means a session cookie.
    #[serde(default)]
    pub expires: Option<i64>,
    /// `"noRestriction"` | `"lax"` | `"strict"`; `None` = unspecified.
    #[serde(default)]
    pub same_site: Option<String>,
}

impl StoredCookie {
    /// Origin URL for cookie stores that require one.
    pub fn host_url(&self) -> String {
        let host = self.domain.trim_start_matches('.').to_ascii_lowercase();
        let host = if host.is_empty() {
            "localhost".to_string()
        } else {
            host
        };
        let secure =
            self.secure || self.name.starts_with("__Secure-") || self.name.starts_with("__Host-");
        let scheme = if secure { "https" } else { "http" };
        let path = if self.path.starts_with('/') {
            self.path.clone()
        } else {
            format!("/{}", self.path)
        };
        format!("{scheme}://{host}{path}")
    }
}

/// Result of decrypting / reading a full snapshot.
#[derive(Debug, Clone)]
pub struct SnapshotPayload {
    pub manifest: Manifest,
    pub settings: Settings,
    pub session: Session,
    pub cookies: Vec<StoredCookie>,
    pub storage: Vec<StorageFile>,
}

/// A file inside the snapshot's `storage/` section.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorageFile {
    /// Relative path using forward slashes, e.g. `Local Storage/leveldb/000003.log`.
    pub path: String,
    pub bytes: Vec<u8>,
}

/// Result of reading a settings key.
#[derive(Debug, Clone)]
pub struct KeyBundle {
    pub manifest: Manifest,
    pub settings: Settings,
    pub session: Session,
    /// Raw `bookmarks.json` bundled in the key, if any (validated JSON).
    pub bookmarks: Option<Vec<u8>>,
}

// ── Zip helpers ─────────────────────────────────────────────────────────

fn build_zip(entries: &[(String, Vec<u8>)], deflate: bool) -> Res<Vec<u8>> {
    let method = if deflate {
        CompressionMethod::Deflated
    } else {
        CompressionMethod::Stored
    };
    let options = SimpleFileOptions::default().compression_method(method);
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in entries {
        writer.start_file(name.as_str(), options).map_err(zip_err)?;
        writer.write_all(bytes).map_err(zip_err)?;
    }
    let cursor = writer.finish().map_err(zip_err)?;
    Ok(cursor.into_inner())
}

/// Normalises an entry name to `a/b/c`; rejects absolute paths, drive letters,
/// empty segments abuse and `..`.
pub fn normalize_entry(name: &str) -> Res<String> {
    let name = name.replace('\\', "/");
    if name.starts_with('/') {
        return Err("unsafe path in archive".into());
    }
    let mut parts = Vec::new();
    for part in name.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".."
            || part.contains(':')
            || part.contains('\0')
            || part.chars().any(|c| c.is_control())
        {
            return Err("unsafe path in archive".into());
        }
        parts.push(part);
    }
    if parts.is_empty() {
        return Err("empty path in archive".into());
    }
    Ok(parts.join("/"))
}

fn read_entries(archive_bytes: &[u8]) -> Res<Vec<(String, Vec<u8>)>> {
    let mut zip = ZipArchive::new(Cursor::new(archive_bytes)).map_err(zip_err)?;
    if zip.len() > MAX_ENTRIES {
        return Err("archive has too many entries".into());
    }
    let mut out = Vec::with_capacity(zip.len());
    let mut total: u64 = 0;
    for index in 0..zip.len() {
        let file = zip.by_index(index).map_err(zip_err)?;
        if file.is_dir() {
            continue;
        }
        let name = normalize_entry(file.name().map_err(zip_err)?.as_ref())?;
        let remaining = MAX_TOTAL_BYTES.saturating_sub(total);
        if file.size() > remaining {
            return Err("archive is too large".into());
        }
        let mut bytes = Vec::with_capacity(file.size().min(16 * 1024 * 1024) as usize);
        file.take(remaining + 1)
            .read_to_end(&mut bytes)
            .map_err(zip_err)?;
        total += bytes.len() as u64;
        if total > MAX_TOTAL_BYTES {
            return Err("archive is too large".into());
        }
        out.push((name, bytes));
    }
    Ok(out)
}

fn manifest_bytes(manifest: &Manifest) -> Res<Vec<u8>> {
    serde_json::to_vec(manifest).map_err(|e| format!("manifest: {e}"))
}

fn entry<'a>(entries: &'a [(String, Vec<u8>)], name: &str) -> Option<&'a [u8]> {
    entries
        .iter()
        .find(|(entry_name, _)| entry_name == name)
        .map(|(_, bytes)| bytes.as_slice())
}

fn parse_json<T: for<'de> Deserialize<'de>>(bytes: &[u8], what: &str) -> Res<T> {
    serde_json::from_slice(bytes).map_err(|e| format!("bad {what}: {e}"))
}

fn allowed_session_url(url: &str) -> bool {
    let url = url.trim();
    matches!(url, bun_core::url::NEWTAB_URL | bun_core::url::DONATE_URL)
        || url.starts_with("http://")
        || url.starts_with("https://")
}

fn validate_session(session: &Session) -> Res<()> {
    if session.version != Session::VERSION {
        return Err(format!(
            "unsupported session version {} (this Bun supports {})",
            session.version,
            Session::VERSION
        ));
    }
    let total_tabs: usize = session.windows.iter().map(|w| w.tabs.len()).sum();
    if total_tabs > 10_000 {
        return Err("too many tabs in session".into());
    }
    for window in &session.windows {
        for tab in &window.tabs {
            let url = tab.url.trim();
            if !url.is_empty() && !allowed_session_url(url) {
                return Err(format!("unsupported URL scheme in session tab: {url}"));
            }
        }
    }
    Ok(())
}

/// Parses and validates the manifest of a `.bun` archive.
pub fn read_manifest(archive_bytes: &[u8]) -> Res<Manifest> {
    let mut zip = ZipArchive::new(Cursor::new(archive_bytes)).map_err(zip_err)?;
    let file = zip
        .by_name("manifest.json")
        .map_err(|_| "not a Bun transfer file (no manifest.json)".to_string())?;
    let mut bytes = Vec::new();
    file.take(1024 * 1024)
        .read_to_end(&mut bytes)
        .map_err(zip_err)?;
    let manifest: Manifest = parse_json(&bytes, "manifest")?;
    if manifest.format != FORMAT {
        return Err("not a Bun transfer file".into());
    }
    if manifest.format_version != FORMAT_VERSION {
        return Err(format!(
            "unsupported transfer file version {} (this Bun supports {})",
            manifest.format_version, FORMAT_VERSION
        ));
    }
    Ok(manifest)
}

// ── Crypto ──────────────────────────────────────────────────────────────

fn derive_key(
    password: &str,
    salt: &[u8],
    m_cost: u32,
    t_cost: u32,
    p_cost: u32,
) -> Res<Zeroizing<[u8; KEY_LEN]>> {
    if !(8192..=262_144).contains(&m_cost)
        || !(1..=10).contains(&t_cost)
        || !(1..=4).contains(&p_cost)
        || salt.len() < 8
    {
        return Err("unsupported password hashing parameters".into());
    }
    let params = Params::new(m_cost, t_cost, p_cost, Some(KEY_LEN))
        .map_err(|err| format!("password hashing parameters: {err}"))?;
    let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut key = Zeroizing::new([0u8; KEY_LEN]);
    argon
        .hash_password_into(password.as_bytes(), salt, key.as_mut())
        .map_err(|err| format!("password hashing failed: {err}"))?;
    Ok(key)
}

fn random_bytes(len: usize) -> Res<Vec<u8>> {
    let mut buf = vec![0u8; len];
    getrandom::getrandom(&mut buf).map_err(|err| format!("random generator failed: {err}"))?;
    Ok(buf)
}

/// Shared with the password vault. Callers must supply distinct authenticated
/// contexts; the snapshot format remains nonce || ciphertext || tag.
pub fn password_key(password: &str, salt: &[u8; SALT_LEN]) -> Res<Zeroizing<[u8; KEY_LEN]>> {
    derive_key(password, salt, KDF_M_COST_KIB, KDF_T_COST, KDF_P_COST)
}

pub fn seal(key: &[u8; KEY_LEN], aad: &[u8], msg: &[u8]) -> Res<Vec<u8>> {
    let mut blob = random_bytes(NONCE_LEN)?;
    let cipher = XChaCha20Poly1305::new(Key::from_slice(key));
    let ciphertext = cipher
        .encrypt(XNonce::from_slice(&blob), Payload { msg, aad })
        .map_err(|_| "encryption failed".to_string())?;
    blob.extend_from_slice(&ciphertext);
    Ok(blob)
}

pub fn unseal(key: &[u8; KEY_LEN], aad: &[u8], blob: &[u8]) -> Res<Zeroizing<Vec<u8>>> {
    if blob.len() < NONCE_LEN + 16 {
        return Err("invalid encrypted payload".into());
    }
    let (nonce, msg) = blob.split_at(NONCE_LEN);
    XChaCha20Poly1305::new(Key::from_slice(key))
        .decrypt(XNonce::from_slice(nonce), Payload { msg, aad })
        .map(Zeroizing::new)
        .map_err(|_| "authentication failed".to_string())
}

// ── Settings key ────────────────────────────────────────────────────────

/// Builds a light settings-key archive (never encrypted).
pub fn export_key(
    settings: &Settings,
    session: &Session,
    app_version: &str,
    now: i64,
) -> Res<Vec<u8>> {
    export_key_with_bookmarks(settings, session, None, app_version, now)
}

/// Builds a light settings-key archive that additionally carries the user's
/// bookmarks (`bookmarks.json` bytes) when provided.
pub fn export_key_with_bookmarks(
    settings: &Settings,
    session: &Session,
    bookmarks_json: Option<&[u8]>,
    app_version: &str,
    now: i64,
) -> Res<Vec<u8>> {
    if let Some(bytes) = bookmarks_json {
        serde_json::from_slice::<bun_core::library::Bookmarks>(bytes)
            .map_err(|e| format!("bookmarks: {e}"))?;
    }
    let mut contents: Vec<String> = CONTENTS_KEY.iter().map(|c| c.to_string()).collect();
    if bookmarks_json.is_some() {
        contents.push("bookmarks".to_string());
    }
    let manifest = Manifest {
        format: FORMAT.to_string(),
        format_version: FORMAT_VERSION,
        kind: TransferKind::Key,
        created_at: now,
        app_version: app_version.to_string(),
        encrypted: false,
        contents,
        counts: Counts {
            tabs: session.tabs_len(),
            paused_sites: settings.disabled_sites.len(),
            ..Default::default()
        },
        cipher: None,
    };
    let mut entries = vec![
        ("manifest.json".to_string(), manifest_bytes(&manifest)?),
        (
            "settings.json".to_string(),
            serde_json::to_vec(settings).map_err(|e| format!("settings: {e}"))?,
        ),
        (
            "session.json".to_string(),
            serde_json::to_vec(session).map_err(|e| format!("session: {e}"))?,
        ),
    ];
    if let Some(bytes) = bookmarks_json {
        entries.push((KEY_BOOKMARKS_FILE.to_string(), bytes.to_vec()));
    }
    build_zip(&entries, true)
}

/// Reads a settings key archive.
pub fn read_key(archive_bytes: &[u8]) -> Res<KeyBundle> {
    let manifest = read_manifest(archive_bytes)?;
    if manifest.kind != TransferKind::Key {
        return Err("this is a full snapshot; import it from the Full snapshot section".into());
    }
    if manifest.encrypted {
        return Err("encrypted key files are not supported".into());
    }
    let entries = read_entries(archive_bytes)?;
    let settings_bytes = entry(&entries, "settings.json").ok_or("key has no settings.json")?;
    let session_bytes = entry(&entries, "session.json").ok_or("key has no session.json")?;
    let settings: Settings = parse_json(settings_bytes, "settings")?;
    let session: Session = parse_json(session_bytes, "session")?;
    validate_session(&session)?;
    let bookmarks = match entry(&entries, KEY_BOOKMARKS_FILE) {
        Some(bytes) => {
            serde_json::from_slice::<bun_core::library::Bookmarks>(bytes)
                .map_err(|e| format!("bookmarks: {e}"))?;
            Some(bytes.to_vec())
        }
        None => None,
    };
    Ok(KeyBundle {
        manifest,
        settings,
        session,
        bookmarks,
    })
}

// ── Full snapshot ───────────────────────────────────────────────────────

/// Builds a full snapshot archive. The payload (settings, session, cookies,
/// storage) is always encrypted with Argon2id + XChaCha20-Poly1305; a
/// non-empty `password` is required. `manifest.json` stays readable.
#[allow(clippy::too_many_arguments)]
pub fn export_snapshot(
    settings_json: &[u8],
    session_json: &[u8],
    cookies: &[StoredCookie],
    storage: &[StorageFile],
    password: Option<&str>,
    app_version: &str,
    now: i64,
) -> Res<Vec<u8>> {
    let settings: Settings = parse_json(settings_json, "settings")?;
    let session: Session = parse_json(session_json, "session")?;
    validate_session(&session)?;

    let history = storage
        .iter()
        .any(|file| file.path == HISTORY_FILE || file.path.starts_with("History-"));
    let mut contents: Vec<String> = ["settings", "session", "cookies", "storage"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    if history {
        contents.push("history".to_string());
    }
    let library = storage
        .iter()
        .any(|file| file.path.starts_with(&format!("{LIBRARY_DIR}/")));
    if library {
        contents.push("library".to_string());
    }
    let mut manifest = Manifest {
        format: FORMAT.to_string(),
        format_version: FORMAT_VERSION,
        kind: TransferKind::Snapshot,
        created_at: now,
        app_version: app_version.to_string(),
        encrypted: false,
        contents,
        counts: Counts {
            tabs: session.tabs_len(),
            paused_sites: settings.disabled_sites.len(),
            cookies: cookies.len(),
            storage_files: storage.len(),
            history,
        },
        cipher: None,
    };

    let mut payload_entries: Vec<(String, Vec<u8>)> = Vec::with_capacity(storage.len() + 4);
    payload_entries.push(("settings.json".to_string(), settings_json.to_vec()));
    payload_entries.push(("session.json".to_string(), session_json.to_vec()));
    payload_entries.push((
        "cookies.json".to_string(),
        serde_json::to_vec(cookies).map_err(|e| format!("cookies: {e}"))?,
    ));
    for file in storage {
        let safe = normalize_entry(&file.path)?;
        payload_entries.push((format!("storage/{safe}"), file.bytes.clone()));
    }

    let Some(password) = password.filter(|p| !p.is_empty()) else {
        return Err("a password is required to export a full snapshot".into());
    };
    let inner = Zeroizing::new(build_zip(&payload_entries, true)?);
    let salt = random_bytes(SALT_LEN)?;
    let key = derive_key(password, &salt, KDF_M_COST_KIB, KDF_T_COST, KDF_P_COST)?;
    let blob = seal(&key, AEAD_AAD, &inner)?;

    manifest.encrypted = true;
    manifest.cipher = Some(CipherInfo {
        kdf: "argon2id".to_string(),
        m_cost: KDF_M_COST_KIB,
        t_cost: KDF_T_COST,
        p_cost: KDF_P_COST,
        salt: to_hex(&salt),
    });
    let entries = vec![
        ("manifest.json".to_string(), manifest_bytes(&manifest)?),
        ("payload.bin".to_string(), blob),
    ];
    // The encrypted blob does not compress; store it as is.
    build_zip(&entries, false)
}

/// Reads (and, when encrypted, decrypts) a full snapshot archive.
pub fn read_snapshot(archive_bytes: &[u8], password: Option<&str>) -> Res<SnapshotPayload> {
    let manifest = read_manifest(archive_bytes)?;
    if manifest.kind != TransferKind::Snapshot {
        return Err("this is a settings key; import it from the Settings key section".into());
    }

    let entries = if manifest.encrypted {
        let password = password
            .filter(|p| !p.is_empty())
            .ok_or("password required")?;
        let cipher_info = manifest.cipher.as_ref().ok_or("missing cipher info")?;
        if cipher_info.kdf != "argon2id" {
            return Err("unsupported password hashing algorithm".into());
        }
        let outer = read_entries(archive_bytes)?;
        let blob = entry(&outer, "payload.bin").ok_or("missing encrypted payload")?;
        if blob.len() < NONCE_LEN + 16 {
            return Err("corrupted encrypted payload".into());
        }
        let salt = from_hex(&cipher_info.salt).ok_or("bad salt in manifest")?;
        let key = derive_key(
            password,
            &salt,
            cipher_info.m_cost,
            cipher_info.t_cost,
            cipher_info.p_cost,
        )?;
        let inner = unseal(&key, AEAD_AAD, blob)
            .map_err(|_| "wrong password or corrupted snapshot".to_string())?;
        read_entries(&inner)?
    } else {
        read_entries(archive_bytes)?
    };

    let settings_bytes = entry(&entries, "settings.json").ok_or("snapshot has no settings.json")?;
    let session_bytes = entry(&entries, "session.json").ok_or("snapshot has no session.json")?;
    let settings: Settings = parse_json(settings_bytes, "settings")?;
    let session: Session = parse_json(session_bytes, "session")?;
    validate_session(&session)?;
    let cookies: Vec<StoredCookie> = match entry(&entries, "cookies.json") {
        Some(bytes) => parse_json(bytes, "cookies")?,
        None => Vec::new(),
    };
    let mut storage = Vec::new();
    for (name, bytes) in &entries {
        if let Some(rel) = name.strip_prefix("storage/") {
            storage.push(StorageFile {
                path: validate_storage_path(rel)?,
                bytes: bytes.clone(),
            });
        }
    }
    Ok(SnapshotPayload {
        manifest,
        settings,
        session,
        cookies,
        storage,
    })
}

// ── Profile data (site storage + history) ───────────────────────────────

/// Validates a storage path from an archive: safe components and a top-level
/// entry that belongs to the whitelisted snapshot data.
pub fn validate_storage_path(rel: &str) -> Res<String> {
    let safe = normalize_entry(rel)?;
    let mut parts = safe.split('/');
    let top = parts.next().unwrap_or("");
    if safe == LOCAL_STORAGE {
        return Ok(safe);
    }
    if top == LIBRARY_DIR {
        // Only the whitelisted root-level library files are allowed, directly
        // inside the reserved folder.
        let name = parts.next().unwrap_or("");
        if !LIBRARY_FILES.contains(&name) || parts.next().is_some() {
            return Err(format!("unexpected library entry: {safe}"));
        }
        return Ok(safe);
    }
    let allowed = SNAPSHOT_DIRS.contains(&top) || top == HISTORY_FILE || top == "History-journal";
    if !allowed {
        return Err(format!("unexpected storage entry: {top}"));
    }
    Ok(safe)
}

/// Collect legacy storage from a closed profile, never a live WebView.
pub fn collect_profile_data(default_dir: &Path) -> Res<Vec<StorageFile>> {
    let mut out = Vec::new();
    let history = default_dir.join(HISTORY_FILE);
    if history.is_file() {
        let bytes = fs::read(&history).map_err(|e| format!("read History: {e}"))?;
        out.push(StorageFile {
            path: HISTORY_FILE.to_string(),
            bytes,
        });
    }
    for dir in SNAPSHOT_DIRS {
        let path = default_dir.join(dir);
        if path.is_dir() {
            collect_dir(&path, dir, &mut out)?;
        }
    }
    Ok(out)
}

fn collect_dir(dir: &Path, rel_prefix: &str, out: &mut Vec<StorageFile>) -> Res<()> {
    let reader = fs::read_dir(dir).map_err(|e| format!("read {rel_prefix}: {e}"))?;
    for item in reader {
        let item = item.map_err(|e| format!("read {rel_prefix}: {e}"))?;
        let path = item.path();
        let name = item.file_name().to_string_lossy().to_string();
        let rel = format!("{rel_prefix}/{name}");
        let meta = item.metadata().map_err(|e| format!("stat {rel}: {e}"))?;
        if meta.is_dir() {
            collect_dir(&path, &rel, out)?;
        } else if meta.is_file() {
            // LevelDB lock/log files are recreated by Chromium on startup.
            if matches!(name.as_str(), "LOCK" | "LOG" | "LOG.old") {
                continue;
            }
            if out.len() >= MAX_ENTRIES {
                return Err("profile storage has too many files".into());
            }
            let bytes = fs::read(&path).map_err(|e| format!("read {rel}: {e}"))?;
            out.push(StorageFile { path: rel, bytes });
        }
    }
    Ok(())
}

/// Replaces the whitelisted site data in a legacy `Default` directory with the
/// files from a snapshot. Old data of those kinds is removed first, so a
/// snapshot with no storage entries clears them.
pub fn apply_profile_data(default_dir: &Path, files: &[StorageFile]) -> Res<()> {
    let mut checked = Vec::with_capacity(files.len());
    for file in files {
        let rel = validate_storage_path(&file.path)?;
        // Library files live in the profile root and are applied separately
        // by `apply_library_files`.
        if rel.starts_with(&format!("{LIBRARY_DIR}/")) {
            continue;
        }
        checked.push((rel, file.bytes.as_slice()));
    }
    fs::create_dir_all(default_dir).map_err(|e| format!("create profile dir: {e}"))?;
    for dir in SNAPSHOT_DIRS {
        let path = default_dir.join(dir);
        if path.exists() {
            fs::remove_dir_all(&path).map_err(|e| format!("remove {dir}: {e}"))?;
        }
    }
    for name in [
        HISTORY_FILE,
        "History-journal",
        "History-wal",
        "History-shm",
    ] {
        let path = default_dir.join(name);
        if path.exists() {
            let _ = fs::remove_file(&path);
        }
    }
    for (rel, bytes) in checked {
        let path = default_dir.join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("create storage dir: {e}"))?;
        }
        fs::write(&path, bytes).map_err(|e| format!("write storage file: {e}"))?;
    }
    Ok(())
}

/// Collects Bun's own root-level library files (bookmarks, history log,
/// downloads list) from the profile root for a full snapshot.
pub fn collect_library_files(profile_root: &Path) -> Res<Vec<StorageFile>> {
    let mut out = Vec::new();
    for name in LIBRARY_FILES {
        let path = profile_root.join(name);
        if path.is_file() {
            let bytes = fs::read(&path).map_err(|e| format!("read {name}: {e}"))?;
            out.push(StorageFile {
                path: format!("{LIBRARY_DIR}/{name}"),
                bytes,
            });
        }
    }
    Ok(out)
}

/// Writes the library files of a snapshot back into the profile root; library
/// files absent from the snapshot are removed (the snapshot is authoritative).
pub fn apply_library_files(profile_root: &Path, files: &[StorageFile]) -> Res<()> {
    fs::create_dir_all(profile_root).map_err(|e| format!("create profile dir: {e}"))?;
    let mut written: Vec<String> = Vec::new();
    for file in files {
        let rel = validate_storage_path(&file.path)?;
        let Some(name) = rel.strip_prefix(&format!("{LIBRARY_DIR}/")) else {
            continue;
        };
        if !LIBRARY_FILES.contains(&name) {
            continue;
        }
        write_file_atomic(&profile_root.join(name), &file.bytes)?;
        written.push(name.to_string());
    }
    for name in LIBRARY_FILES {
        if !written.iter().any(|w| w == name) {
            let path = profile_root.join(name);
            if path.is_file() {
                let _ = fs::remove_file(&path);
            }
        }
    }
    Ok(())
}

/// Writes a file atomically (temporary sibling + rename).
pub fn write_file_atomic(path: &Path, bytes: &[u8]) -> Res<()> {
    stage_file(path, bytes)?
        .persist(path)
        .map_err(|e| format!("replace file: {e}"))?;
    Ok(())
}

/// Prepare the bytes without replacing the destination. Dropping the returned
/// file before `persist` discards a cancelled or outdated export.
pub fn stage_file(path: &Path, bytes: &[u8]) -> Res<tempfile::NamedTempFile> {
    let parent = path
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent).map_err(|e| format!("create folder: {e}"))?;
    // Never truncate an existing sibling (or follow a symlink) for staging.
    let mut tmp =
        tempfile::NamedTempFile::new_in(parent).map_err(|e| format!("create file: {e}"))?;
    tmp.write_all(bytes)
        .and_then(|_| tmp.as_file().sync_all())
        .map_err(|e| format!("write file: {e}"))?;
    Ok(tmp)
}

// ── Tests ───────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use bun_core::session::SessionTab;
    use bun_core::settings::{SidebarSide, UiState};

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "bun-transfer-test-{}-{}-{}",
            std::process::id(),
            name,
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn sample_settings() -> Settings {
        Settings {
            disabled_sites: vec!["example.org".into()],
            adblock_enabled: false,
            ui: UiState {
                sidebar_side: SidebarSide::Right,
                sidebar_width: 300,
                toolbar_height: 50,
                tab_height: 40,
                sidebar_shield_widget: true,
                ..UiState::default()
            },
            ..Settings::default()
        }
    }

    fn sample_session() -> Session {
        Session {
            version: Session::VERSION,
            windows: vec![bun_core::session::SessionWindow {
                window: Some(bun_core::session::WindowState {
                    x: 100,
                    y: 80,
                    w: 1200,
                    h: 800,
                    maximized: false,
                }),
                active: 1,
                tabs: vec![
                    SessionTab {
                        title: "Example".into(),
                        url: "https://example.org/".into(),
                    },
                    SessionTab {
                        title: "Rust".into(),
                        url: "https://www.rust-lang.org/".into(),
                    },
                ],
            }],
        }
    }

    fn sample_cookies() -> Vec<StoredCookie> {
        vec![
            StoredCookie {
                name: "sid".into(),
                value: "abc123".into(),
                domain: "example.org".into(),
                path: "/".into(),
                secure: true,
                httponly: true,
                expires: Some(1_900_000_000),
                same_site: Some("lax".into()),
            },
            StoredCookie {
                name: "theme".into(),
                value: "dark".into(),
                domain: ".example.org".into(),
                path: "/app".into(),
                secure: false,
                httponly: false,
                expires: None,
                same_site: None,
            },
        ]
    }

    fn sample_storage() -> Vec<StorageFile> {
        vec![
            StorageFile {
                path: "Local Storage/leveldb/000003.log".into(),
                bytes: b"leveldb-bytes".to_vec(),
            },
            StorageFile {
                path: "IndexedDB/https_example.org_0.indexeddb.leveldb/CURRENT".into(),
                bytes: b"MANIFEST-000001\n".to_vec(),
            },
            StorageFile {
                path: "History".into(),
                bytes: b"sqlite-history".to_vec(),
            },
        ]
    }

    #[test]
    fn date_stamp_formats_utc() {
        assert_eq!(date_stamp(0), "19700101-0000");
        // 2026-12-19 09:05 UTC
        assert_eq!(date_stamp(1_797_671_100), "20261219-0905");
    }

    #[test]
    fn hex_round_trip() {
        let bytes = [0u8, 1, 0xab, 0xff, 16, 32];
        let hex = to_hex(&bytes);
        assert_eq!(hex, "0001abff1020");
        assert_eq!(from_hex(&hex).unwrap(), bytes);
        assert_eq!(from_hex("0"), None);
        assert_eq!(from_hex("zz"), None);
    }

    #[test]
    fn key_round_trip() {
        let settings = sample_settings();
        let session = sample_session();
        let bytes = export_key(&settings, &session, "0.1.0", 1_797_671_100).unwrap();
        let bundle = read_key(&bytes).unwrap();
        assert_eq!(bundle.manifest.kind, TransferKind::Key);
        assert_eq!(bundle.manifest.format_version, FORMAT_VERSION);
        assert!(!bundle.manifest.encrypted);
        assert_eq!(bundle.manifest.counts.tabs, 2);
        assert_eq!(bundle.manifest.counts.paused_sites, 1);
        assert_eq!(bundle.settings, settings);
        assert_eq!(bundle.session, session);
        assert!(bundle.bookmarks.is_none());
        assert!(!bundle.manifest.contents.contains(&"bookmarks".to_string()));
        // The key is a zip with a readable manifest.
        let manifest = read_manifest(&bytes).unwrap();
        assert_eq!(manifest.kind, TransferKind::Key);
    }

    #[test]
    fn compact_keys_still_accept_indented_version_one_json() {
        let settings = sample_settings();
        let session = sample_session();
        let compact = export_key(&settings, &session, "2.2.1", 42).unwrap();
        let manifest = read_manifest(&compact).unwrap();
        let old = build_zip(
            &[
                (
                    "manifest.json".into(),
                    serde_json::to_vec_pretty(&manifest).unwrap(),
                ),
                (
                    "settings.json".into(),
                    serde_json::to_vec_pretty(&settings).unwrap(),
                ),
                (
                    "session.json".into(),
                    serde_json::to_vec_pretty(&session).unwrap(),
                ),
            ],
            true,
        )
        .unwrap();
        let legacy = read_key(&old).unwrap();
        assert_eq!(legacy.settings, settings);
        assert_eq!(legacy.session, session);
        assert!(compact.len() < old.len());
    }

    #[test]
    fn key_with_bookmarks_round_trip() {
        let settings = sample_settings();
        let session = sample_session();
        let bookmarks_json = br#"{"version":1,"items":[{"id":1,"title":"Example","url":"https://example.org/","createdAt":5}]}"#;
        let bytes =
            export_key_with_bookmarks(&settings, &session, Some(bookmarks_json), "0.1.0", 42)
                .unwrap();
        let bundle = read_key(&bytes).unwrap();
        assert!(bundle.manifest.contents.contains(&"bookmarks".to_string()));
        assert_eq!(bundle.bookmarks.as_deref(), Some(&bookmarks_json[..]));
        assert_eq!(bundle.settings, settings);
        assert_eq!(bundle.session, session);

        // Malformed bookmarks are rejected both on export and on read.
        assert!(
            export_key_with_bookmarks(&settings, &session, Some(b"{broken"), "0.1.0", 42).is_err()
        );
        let entries = read_entries(&bytes).unwrap();
        let tampered: Vec<(String, Vec<u8>)> = entries
            .iter()
            .map(|(name, bytes)| {
                if name == KEY_BOOKMARKS_FILE {
                    (name.clone(), b"{oops".to_vec())
                } else {
                    (name.clone(), bytes.to_vec())
                }
            })
            .collect();
        let bad = build_zip(&tampered, true).unwrap();
        assert!(read_key(&bad).is_err());
    }

    #[test]
    fn manifest_uses_camel_case() {
        let json = serde_json::to_string(
            &read_manifest(
                &export_key(&Settings::default(), &sample_session(), "0.1.0", 5).unwrap(),
            )
            .unwrap(),
        )
        .unwrap();
        assert!(json.contains("\"formatVersion\":1"), "{json}");
        assert!(json.contains("\"appVersion\":\"0.1.0\""), "{json}");
        assert!(json.contains("\"createdAt\":5"), "{json}");
        assert!(json.contains("\"pausedSites\":0"), "{json}");
        assert!(json.contains("\"kind\":\"key\""), "{json}");
    }

    #[test]
    fn garbage_and_foreign_files_are_rejected() {
        assert!(read_manifest(b"not a zip").is_err());
        // A zip without a manifest.
        let zip = build_zip(&[("hello.txt".into(), b"hi".to_vec())], false).unwrap();
        let err = read_manifest(&zip).unwrap_err();
        assert!(err.contains("manifest"), "{err}");
        // Wrong format/version.
        let bad = Manifest {
            format: "other".into(),
            format_version: 1,
            kind: TransferKind::Key,
            created_at: 0,
            app_version: "x".into(),
            encrypted: false,
            contents: vec![],
            counts: Counts::default(),
            cipher: None,
        };
        let zip = build_zip(
            &[("manifest.json".into(), manifest_bytes(&bad).unwrap())],
            false,
        )
        .unwrap();
        assert!(read_manifest(&zip).is_err());
    }

    #[test]
    fn kinds_do_not_mix() {
        let key = export_key(&Settings::default(), &sample_session(), "0.1.0", 1).unwrap();
        assert!(read_snapshot(&key, None).is_err());

        let snapshot = export_snapshot(
            &serde_json::to_vec(&Settings::default()).unwrap(),
            &serde_json::to_vec(&sample_session()).unwrap(),
            &[],
            &[],
            Some("pw"),
            "0.1.0",
            1,
        )
        .unwrap();
        assert!(read_key(&snapshot).is_err());
    }

    #[test]
    fn snapshot_requires_password() {
        let settings_json = serde_json::to_vec(&sample_settings()).unwrap();
        let session_json = serde_json::to_vec(&sample_session()).unwrap();
        for password in [None, Some("")] {
            let err = export_snapshot(
                &settings_json,
                &session_json,
                &sample_cookies(),
                &sample_storage(),
                password,
                "0.1.0",
                42,
            )
            .unwrap_err();
            assert!(err.contains("password"), "{err}");
        }
    }

    #[test]
    fn snapshot_encrypted_round_trip_and_wrong_password() {
        let bytes = export_snapshot(
            &serde_json::to_vec(&sample_settings()).unwrap(),
            &serde_json::to_vec(&sample_session()).unwrap(),
            &sample_cookies(),
            &sample_storage(),
            Some("correct horse battery staple"),
            "0.1.0",
            42,
        )
        .unwrap();
        let manifest = read_manifest(&bytes).unwrap();
        assert!(manifest.encrypted);
        assert_eq!(manifest.kind, TransferKind::Snapshot);
        assert_eq!(manifest.counts.cookies, 2);
        assert_eq!(manifest.counts.storage_files, 3);
        assert!(manifest.counts.history);
        assert!(manifest.contents.contains(&"history".to_string()));
        let cipher = manifest.cipher.unwrap();
        assert_eq!(cipher.kdf, "argon2id");
        assert_eq!(cipher.salt.len(), SALT_LEN * 2);
        // The payload is encrypted: plain cookie values must not appear.
        assert!(!bytes.windows(6).any(|w| w == b"abc123"));
        assert!(read_snapshot(&bytes, None).is_err());
        assert!(read_snapshot(&bytes, Some("")).is_err());
        let err = read_snapshot(&bytes, Some("wrong")).unwrap_err();
        assert!(err.contains("wrong password"), "{err}");

        let payload = read_snapshot(&bytes, Some("correct horse battery staple")).unwrap();
        assert_eq!(payload.settings, sample_settings());
        assert_eq!(payload.cookies, sample_cookies());
        assert_eq!(payload.storage, sample_storage());
    }

    #[test]
    fn tampered_ciphertext_is_rejected() {
        let bytes = export_snapshot(
            &serde_json::to_vec(&Settings::default()).unwrap(),
            &serde_json::to_vec(&sample_session()).unwrap(),
            &[],
            &[],
            Some("pw"),
            "0.1.0",
            42,
        )
        .unwrap();
        // Flip a byte in the stored payload.bin inside the outer zip.
        let entries = read_entries(&bytes).unwrap();
        let mut blob = entry(&entries, "payload.bin").unwrap().to_vec();
        let last = blob.len() - 1;
        blob[last] ^= 0x01;
        let mut outer = vec![(
            "manifest.json".to_string(),
            manifest_bytes(&read_manifest(&bytes).unwrap()).unwrap(),
        )];
        outer.push(("payload.bin".to_string(), blob));
        let tampered = build_zip(&outer, false).unwrap();
        assert!(read_snapshot(&tampered, Some("pw")).is_err());
    }

    #[test]
    fn imported_sessions_may_only_contain_web_or_newtab_urls() {
        assert!(validate_session(&sample_session()).is_ok());
        let mut session = sample_session();
        session.windows[0].tabs.push(SessionTab {
            title: "new".into(),
            url: bun_core::url::NEWTAB_URL.into(),
        });
        assert!(validate_session(&session).is_ok());
        for bad in [
            "file:///C:/Windows/win.ini",
            "javascript:alert(1)",
            "data:text/html,x",
            "bun://evil",
            "ftp://example.com/x",
        ] {
            let mut bad_session = sample_session();
            bad_session.windows[0].tabs[0].url = bad.into();
            assert!(validate_session(&bad_session).is_err(), "{bad}");
        }
    }

    #[test]
    fn malicious_kdf_parameters_are_rejected() {
        let bytes = export_snapshot(
            &serde_json::to_vec(&Settings::default()).unwrap(),
            &serde_json::to_vec(&sample_session()).unwrap(),
            &[],
            &[],
            Some("pw"),
            "0.1.0",
            42,
        )
        .unwrap();
        let entries = read_entries(&bytes).unwrap();
        let mut manifest = read_manifest(&bytes).unwrap();
        manifest.cipher.as_mut().unwrap().m_cost = 10_000_000;
        let outer = vec![
            (
                "manifest.json".to_string(),
                manifest_bytes(&manifest).unwrap(),
            ),
            (
                "payload.bin".to_string(),
                entry(&entries, "payload.bin").unwrap().to_vec(),
            ),
        ];
        let hostile = build_zip(&outer, false).unwrap();
        let err = read_snapshot(&hostile, Some("pw")).unwrap_err();
        assert!(err.contains("parameters"), "{err}");
    }

    #[test]
    fn unsafe_entry_names_are_rejected() {
        assert!(normalize_entry("../evil").is_err());
        assert!(normalize_entry("a/../../b").is_err());
        assert!(normalize_entry("/absolute").is_err());
        assert!(normalize_entry("C:/windows").is_err());
        assert!(normalize_entry("ok/fine.txt").is_ok());
        assert!(normalize_entry("a\\b").unwrap() == "a/b");

        // A key archive carrying a traversal entry is rejected on read.
        let manifest = Manifest {
            format: FORMAT.into(),
            format_version: FORMAT_VERSION,
            kind: TransferKind::Key,
            created_at: 0,
            app_version: "x".into(),
            encrypted: false,
            contents: vec![],
            counts: Counts::default(),
            cipher: None,
        };
        let zip = build_zip(
            &[
                ("manifest.json".into(), manifest_bytes(&manifest).unwrap()),
                ("../evil.txt".into(), b"x".to_vec()),
            ],
            false,
        )
        .unwrap();
        assert!(read_key(&zip).is_err());

        assert!(validate_storage_path("Local Storage/a").is_ok());
        assert!(validate_storage_path("History").is_ok());
        assert!(validate_storage_path("Network/Cookies").is_err());
        assert!(validate_storage_path("../x").is_err());
        assert!(validate_storage_path("Bun Library/bookmarks.json").is_ok());
        assert!(validate_storage_path("Bun Library/history.jsonl").is_ok());
        assert!(validate_storage_path("Bun Library/evil.exe").is_err());
        assert!(validate_storage_path("Bun Library/sub/bookmarks.json").is_err());
    }

    #[test]
    fn profile_data_collect_and_apply() {
        let root = temp_dir("profile");
        let default = root.join("Default");
        fs::create_dir_all(default.join("Local Storage").join("leveldb")).unwrap();
        fs::create_dir_all(default.join("IndexedDB").join("site")).unwrap();
        fs::create_dir_all(default.join("Cache")).unwrap();
        fs::write(default.join("Local Storage/leveldb/000003.log"), b"ls").unwrap();
        fs::write(default.join("Local Storage/leveldb/LOCK"), b"").unwrap();
        fs::write(default.join("IndexedDB/site/CURRENT"), b"idb").unwrap();
        fs::write(default.join("History"), b"hist").unwrap();
        fs::write(default.join("Cache/giant"), b"cache-is-skipped").unwrap();

        let collected = collect_profile_data(&default).unwrap();
        let names: Vec<&str> = collected.iter().map(|f| f.path.as_str()).collect();
        assert!(names.contains(&"Local Storage/leveldb/000003.log"));
        assert!(names.contains(&"IndexedDB/site/CURRENT"));
        assert!(names.contains(&"History"));
        assert!(!names.iter().any(|n| n.ends_with("LOCK")));
        assert!(!names.iter().any(|n| n.contains("Cache")));

        // Apply over a profile with different (older) data.
        let target = root.join("TargetDefault");
        fs::create_dir_all(target.join("Local Storage/leveldb")).unwrap();
        fs::write(target.join("Local Storage/leveldb/old.log"), b"old").unwrap();
        fs::write(target.join("History"), b"old-history").unwrap();
        fs::create_dir_all(target.join("Cache")).unwrap();
        fs::write(target.join("Cache/keep"), b"cache").unwrap();
        apply_profile_data(&target, &collected).unwrap();
        assert!(!target.join("Local Storage/leveldb/old.log").exists());
        assert_eq!(
            fs::read(target.join("Local Storage/leveldb/000003.log")).unwrap(),
            b"ls"
        );
        assert_eq!(
            fs::read(target.join("IndexedDB/site/CURRENT")).unwrap(),
            b"idb"
        );
        assert_eq!(fs::read(target.join("History")).unwrap(), b"hist");
        // Caches are not part of the snapshot and are left alone.
        assert_eq!(fs::read(target.join("Cache/keep")).unwrap(), b"cache");

        // Applying an empty snapshot clears the whitelisted data.
        apply_profile_data(&target, &[]).unwrap();
        assert!(!target.join("Local Storage").exists());
        assert!(!target.join("History").exists());
        assert!(target.join("Cache/keep").exists());

        // Bad path in a snapshot is rejected before anything is touched.
        let bad = vec![StorageFile {
            path: "Network/Cookies".into(),
            bytes: vec![1],
        }];
        assert!(apply_profile_data(&target, &bad).is_err());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn library_files_collect_apply_and_snapshot() {
        let root = temp_dir("library");
        let profile = root.join("profile");
        fs::create_dir_all(&profile).unwrap();
        fs::write(
            profile.join("bookmarks.json"),
            b"{\"version\":1,\"items\":[]}",
        )
        .unwrap();
        fs::write(profile.join("history.jsonl"), b"line1\n").unwrap();
        fs::write(
            profile.join("downloads.json"),
            b"{\"version\":1,\"items\":[]}",
        )
        .unwrap();
        let collected = collect_library_files(&profile).unwrap();
        let names: Vec<&str> = collected.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(names.len(), 3);
        assert!(names.contains(&"Bun Library/bookmarks.json"));
        assert!(names.contains(&"Bun Library/history.jsonl"));
        assert!(names.contains(&"Bun Library/downloads.json"));

        // A snapshot carrying library files round-trips and marks "library".
        let mut storage = sample_storage();
        storage.extend(collected.clone());
        let bytes = export_snapshot(
            &serde_json::to_vec(&Settings::default()).unwrap(),
            &serde_json::to_vec(&sample_session()).unwrap(),
            &[],
            &storage,
            Some("pw"),
            "0.1.0",
            42,
        )
        .unwrap();
        let manifest = read_manifest(&bytes).unwrap();
        assert!(manifest.contents.contains(&"library".to_string()));
        let payload = read_snapshot(&bytes, Some("pw")).unwrap();
        let library: Vec<StorageFile> = payload
            .storage
            .iter()
            .filter(|f| f.path.starts_with("Bun Library/"))
            .cloned()
            .collect();
        assert_eq!(library.len(), 3);

        // Applying replaces the root files and removes ones absent from the set.
        let target = root.join("target");
        fs::create_dir_all(&target).unwrap();
        fs::write(target.join("history.jsonl"), b"old").unwrap();
        fs::write(target.join("downloads.json"), b"old-dl").unwrap();
        let only_bookmarks = vec![StorageFile {
            path: "Bun Library/bookmarks.json".into(),
            bytes: b"new-bookmarks".to_vec(),
        }];
        apply_library_files(&target, &only_bookmarks).unwrap();
        assert_eq!(
            fs::read(target.join("bookmarks.json")).unwrap(),
            b"new-bookmarks"
        );
        assert!(!target.join("history.jsonl").exists());
        assert!(!target.join("downloads.json").exists());

        // apply_profile_data never touches the library folder inside Default.
        let default = root.join("Default");
        apply_profile_data(&default, &storage).unwrap();
        assert!(!default.join("Bun Library").exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn cookie_host_url_respects_secure_prefixes() {
        let plain = sample_cookies().remove(0);
        assert_eq!(plain.host_url(), "https://example.org/");
        let session = sample_cookies().remove(1);
        assert_eq!(session.host_url(), "http://example.org/app");
        let host_cookie = StoredCookie {
            name: "__Host-id".into(),
            value: "1".into(),
            domain: "example.org".into(),
            path: "/".into(),
            secure: false,
            httponly: true,
            expires: None,
            same_site: None,
        };
        assert_eq!(host_cookie.host_url(), "https://example.org/");
    }

    #[test]
    #[cfg(all(target_arch = "x86_64", any(windows, target_os = "linux")))]
    fn export_preserves_unrelated_sibling_files() {
        let root = temp_dir("unrelated");
        let existing = root.join("out.bun.tmp");
        fs::write(&existing, b"personal").unwrap();
        let target = root.join("out.bun");
        write_file_atomic(&target, b"archive").unwrap();
        assert_eq!(fs::read(&existing).unwrap(), b"personal");
        assert_eq!(fs::read(&target).unwrap(), b"archive");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(target.metadata().unwrap().permissions().mode() & 0o077, 0);
        }
        assert_eq!(root.read_dir().unwrap().count(), 2);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn atomic_write_replaces_file() {
        let root = temp_dir("atomic");
        let path = root.join("out.bun");
        write_file_atomic(&path, b"one").unwrap();
        write_file_atomic(&path, b"two").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"two");
        assert!(!root.join("out.bun.tmp").exists());
        let _ = fs::remove_dir_all(&root);
    }
}
