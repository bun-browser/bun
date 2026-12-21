//! Bun Extensions: a small extension runtime on top of CEF's content layer.
//!
//! CEF 156 does not expose Chrome's extension system, so this module
//! implements a pragmatic subset for simple extensions installed from the
//! Chrome Web Store (or unpacked / local CRX files):
//!
//! * manifest parsing (MV2/MV3 subset): `content_scripts`, `action` /
//!   `browser_action` popup, `background` scripts / service worker;
//! * CRX2/CRX3 decoding with extension-id verification against the public key,
//!   safe zip extraction;
//! * content script injection (main frame, document-end) with a `chrome.*`
//!   shim (runtime messaging, storage, basic tabs, action);
//! * popup pages in a frameless WS_POPUP window (like the "⋮" menu), served
//!   from the extension folder through the loopback UI server;
//! * background pages in hidden CEF browsers;
//! * a store helper injected on chromewebstore.google.com that adds an
//!   "Install in Bun" button and downloads the CRX from Google's update
//!   service, followed by an in-UI confirmation prompt.
//!
//! Extension pages are served from a separate loopback origin with their own
//! per-launch token and per-extension secret, and never get access to the
//! shell IPC: they talk to the browser process only through the `extRpc`
//! handler in `bridge.rs`.

use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

use cef::wrapper::message_router::BrowserSideCallback;
use cef::*;
use bun_ipc::{ExtensionInfo, ExtensionInstallPrompt, MenuAnchor, ShellEvent};

use super::tabs::WindowId;
use super::{bridge, host, tabs, ui_server, window};

/// Maximum size of one extension's persisted storage JSON.
const MAX_STORAGE_BYTES: usize = 5 * 1024 * 1024;
/// Lifetime of a pending runtime/tabs message reply token.
const REPLY_TTL_SECS: u64 = 45;

const EXT_STATE_VERSION: u32 = 1;
const MAX_EXTENSION_BYTES: usize = 64 * 1024 * 1024;
const MAX_UNPACKED_BYTES: u64 = 100 * 1024 * 1024;
const MAX_FILES: usize = 5000;
const POPUP_WIDTH_CSS: i32 = 360;
const POPUP_HEIGHT_CSS: i32 = 480;

// ── Files & state ────────────────────────────────────────────────────────

fn root() -> PathBuf {
    bun_core::ProfilePaths::active().root.clone()
}

fn extensions_dir() -> PathBuf {
    root().join("extensions")
}

fn state_path() -> PathBuf {
    root().join("extensions.json")
}

fn storage_dir() -> PathBuf {
    root().join("ext-storage")
}

fn now_unix() -> i64 {
    bun_transfer::unix_now()
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct StateItem {
    id: String,
    #[serde(default = "default_true")]
    enabled: bool,
    #[serde(default)]
    source: String,
    #[serde(default, rename = "installedAt")]
    installed_at: i64,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct StateFile {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    items: Vec<StateItem>,
}

#[derive(Debug, Clone, Default)]
pub struct ActionInfo {
    pub popup: Option<String>,
    pub title: Option<String>,
    pub icon: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct ContentScript {
    pub matches: Vec<String>,
    pub exclude_matches: Vec<String>,
    pub js: Vec<String>,
    pub css: Vec<String>,
    pub run_at: String,
}

#[derive(Debug, Clone, Default)]
pub struct BackgroundInfo {
    pub scripts: Vec<String>,
    pub service_worker: Option<String>,
    pub page: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct ExtManifest {
    pub name: String,
    pub version: String,
    pub description: String,
    pub icon: Option<String>,
    pub action: Option<ActionInfo>,
    pub content_scripts: Vec<ContentScript>,
    pub background: Option<BackgroundInfo>,
    pub permissions: Vec<String>,
    pub host_permissions: Vec<String>,
}

struct ExtEntry {
    id: String,
    dir: PathBuf,
    enabled: bool,
    source: String,
    installed_at: i64,
    manifest: ExtManifest,
    badge: String,
    errors: Vec<String>,
}

static REGISTRY: Mutex<Option<Vec<ExtEntry>>> = Mutex::new(None);

fn with_registry<R>(f: impl FnOnce(&mut Vec<ExtEntry>) -> R) -> Option<R> {
    let mut guard = REGISTRY.lock().ok()?;
    if guard.is_none() {
        *guard = Some(load_registry());
    }
    guard.as_mut().map(f)
}

fn load_registry() -> Vec<ExtEntry> {
    let mut items: Vec<ExtEntry> = Vec::new();
    if host::is_ephemeral() {
        return items;
    }
    let Ok(text) = std::fs::read_to_string(state_path()) else {
        return items;
    };
    let Ok(state) = serde_json::from_str::<StateFile>(&text) else {
        return items;
    };
    for saved in state.items {
        let dir = extensions_dir().join(&saved.id);
        match parse_manifest(&dir) {
            Ok(manifest) => items.push(ExtEntry {
                id: saved.id,
                dir,
                enabled: saved.enabled,
                source: saved.source,
                installed_at: saved.installed_at,
                manifest,
                badge: String::new(),
                errors: Vec::new(),
            }),
            Err(err) => host::host_log(&format!(
                "extension {} skipped: {err}",
                saved.id
            )),
        }
    }
    items
}

fn save_state(items: &[ExtEntry]) {
    let state = StateFile {
        version: EXT_STATE_VERSION,
        items: items
            .iter()
            .map(|e| StateItem {
                id: e.id.clone(),
                enabled: e.enabled,
                source: e.source.clone(),
                installed_at: e.installed_at,
            })
            .collect(),
    };
    let Ok(json) = serde_json::to_vec_pretty(&state) else {
        return;
    };
    let path = state_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let tmp = path.with_extension("json.tmp");
    if std::fs::write(&tmp, &json).is_ok() {
        if std::fs::rename(&tmp, &path).is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
    }
}

/// Loads the extension registry from disk. Call once during startup.
pub fn init() {
    let _ = ensure_server();
    let mut guard = match REGISTRY.lock() {
        Ok(guard) => guard,
        Err(_) => return,
    };
    if guard.is_none() {
        *guard = Some(load_registry());
    }
}

// ── Isolated loopback origin + per-extension capability secrets ─────────

static EXT_SERVER_PREFIX: OnceLock<Option<String>> = OnceLock::new();
/// `(ext_id, secret)` — unguessable per-launch path component that isolates
/// extension files from other extensions and from the UI origin.
static EXT_SECRETS: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

/// A per-page-load capability for a content script of one extension.
#[derive(Debug, Clone)]
struct ContentCap {
    ext_id: String,
    cap: String,
    recv_key: String,
    recv_secret: String,
}

struct ContentCaps {
    browser_id: i32,
    page_url: String,
    caps: Vec<ContentCap>,
}

/// Capabilities handed to content scripts of the current document, keyed by
/// the browser that hosts them. A web page never sees these values: they
/// live only inside the injected script closure and are required on every
/// `extRpc` / receiver call.
static CONTENT_CAPS: Mutex<Vec<ContentCaps>> = Mutex::new(Vec::new());

fn ensure_server() -> Option<String> {
    EXT_SERVER_PREFIX
        .get_or_init(|| match ui_server::start_extensions() {
            Ok(server) => {
                host::host_log("extensions server ready");
                Some(server.base_prefix)
            }
            Err(err) => {
                host::host_log(&format!("extensions server failed: {err}"));
                None
            }
        })
        .clone()
}

/// Full URL prefix of the extension server, e.g.
/// `http://127.0.0.2:<port>/s/<token>/`.
pub(crate) fn ext_prefix() -> Option<String> {
    ensure_server()
}

/// True for URLs served by the extension origin.
pub(crate) fn is_extension_url(url: &str) -> bool {
    ext_prefix()
        .map(|prefix| url.starts_with(&prefix))
        .unwrap_or(false)
}

fn secret_for(ext_id: &str) -> String {
    if let Ok(mut guard) = EXT_SECRETS.lock() {
        if let Some((_, secret)) = guard.iter().find(|(id, _)| id == ext_id) {
            return secret.clone();
        }
        let secret = ui_server::random_hex(16);
        guard.push((ext_id.to_string(), secret.clone()));
        return secret;
    }
    ui_server::random_hex(16)
}

fn ext_id_for_secret(secret: &str) -> Option<String> {
    if secret.is_empty() {
        return None;
    }
    EXT_SECRETS
        .lock()
        .ok()
        .and_then(|guard| guard.iter().find(|(_, sec)| sec == secret).map(|(id, _)| id.clone()))
}

fn forget_secret(ext_id: &str) {
    if let Ok(mut guard) = EXT_SECRETS.lock() {
        guard.retain(|(id, _)| id != ext_id);
    }
    if let Ok(mut guard) = CONTENT_CAPS.lock() {
        for entry in guard.iter_mut() {
            entry.caps.retain(|cap| cap.ext_id != ext_id);
        }
    }
}

/// Full URL of a file/page belonging to `ext_id` on the extension origin.
fn ext_url(ext_id: &str, rel: &str) -> Option<String> {
    let prefix = ext_prefix()?;
    let secret = secret_for(ext_id);
    Some(format!("{prefix}x/{secret}/{rel}"))
}

/// True when `url` belongs to `ext_id`'s own namespace on the extension origin.
pub(crate) fn is_ext_page_url_for(url: &str, ext_id: &str) -> bool {
    let Some(prefix) = ext_url(ext_id, "") else {
        return false;
    };
    url.starts_with(&prefix)
}

/// Public id for a `Role::ExtPopup` / `Role::ExtBackground` hash.
pub(crate) fn ext_id_for_hash(hash: u64) -> Option<String> {
    with_registry(|items| {
        items
            .iter()
            .find(|entry| fnv64(&entry.id) == hash)
            .map(|entry| entry.id.clone())
    })
    .flatten()
}

/// Called when a content browser goes away: forget its per-document caps.
pub(crate) fn forget_browser(browser_id: i32) {
    if let Ok(mut guard) = CONTENT_CAPS.lock() {
        guard.retain(|entry| entry.browser_id != browser_id);
    }
}

/// Allows navigations only inside an extension's own loopback namespace for
/// extension popup/background browsers (external pages can never inherit the
/// extension's `extRpc` context).
pub(crate) fn allow_extension_navigation(browser_id: i32, url: &str) -> bool {
    let Some((ext_id, _is_popup)) = host::ext_browser_info(browser_id) else {
        return true;
    };
    url == "about:blank" || is_ext_page_url_for(url, &ext_id)
}

// ── Crypto & encoding helpers ────────────────────────────────────────────

fn sha256(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut message = data.to_vec();
    let bit_len = (data.len() as u64).wrapping_mul(8);
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in message.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh) =
            (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]);
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }
    let mut out = [0u8; 32];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

/// Chrome extension id (32 letters a-p) from a 16-byte public-key hash.
fn extension_id_from_hash(hash: &[u8]) -> String {
    let mut id = String::with_capacity(32);
    for byte in hash.iter().take(16) {
        id.push((b'a' + (byte >> 4)) as char);
        id.push((b'a' + (byte & 0x0f)) as char);
    }
    id
}

fn extension_id_from_pubkey(pubkey: &[u8]) -> String {
    extension_id_from_hash(&sha256(pubkey))
}

/// Stable internal id (32 chars a-p) derived from arbitrary seed text.
fn internal_id(seed: &str) -> String {
    extension_id_from_hash(&sha256(seed.as_bytes()))
}

fn base64_encode(data: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((data.len() + 2) / 3 * 4);
    for chunk in data.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((n >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(n & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut buf: u32 = 0;
    let mut bits = 0u32;
    for ch in text.bytes() {
        if ch == b'=' || ch.is_ascii_whitespace() {
            continue;
        }
        let value = match ch {
            b'A'..=b'Z' => ch - b'A',
            b'a'..=b'z' => ch - b'a' + 26,
            b'0'..=b'9' => ch - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        } as u32;
        buf = (buf << 6) | value;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xff) as u8);
        }
    }
    Some(out)
}

fn fnv64(text: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in text.as_bytes() {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x1000_0000_01b3);
    }
    hash
}

// ── Manifest parsing ─────────────────────────────────────────────────────

fn string_list(value: Option<&serde_json::Value>) -> Vec<String> {
    match value {
        Some(serde_json::Value::Array(items)) => items
            .iter()
            .filter_map(|item| item.as_str().map(str::to_string))
            .collect(),
        Some(serde_json::Value::String(text)) => vec![text.clone()],
        _ => Vec::new(),
    }
}

fn icon_path_from_value(value: &serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::String(path) => Some(path.clone()),
        serde_json::Value::Object(map) => {
            let mut items: Vec<(u32, String)> = map
                .iter()
                .filter_map(|(size, v)| {
                    v.as_str()
                        .map(|path| (size.parse::<u32>().unwrap_or(0), path.to_string()))
                })
                .collect();
            items.sort_by_key(|(size, _)| *size);
            items
                .iter()
                .find(|(size, _)| *size >= 16)
                .or(items.last())
                .map(|(_, path)| path.clone())
        }
        _ => None,
    }
}

fn load_locale_messages(dir: &Path, default_locale: Option<&str>) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let mut candidates: Vec<String> = Vec::new();
    if let Some(locale) = default_locale {
        candidates.push(locale.to_string());
    }
    candidates.push("en".to_string());
    candidates.push("en_US".to_string());
    for locale in candidates {
        let Ok(text) = std::fs::read_to_string(
            dir.join("_locales").join(&locale).join("messages.json"),
        ) else {
            continue;
        };
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
            continue;
        };
        if let Some(obj) = value.as_object() {
            for (key, entry) in obj {
                let message = entry
                    .get("message")
                    .and_then(|m| m.as_str())
                    .or_else(|| entry.as_str());
                if let Some(message) = message {
                    map.insert(key.to_ascii_lowercase(), message.to_string());
                }
            }
            if !map.is_empty() {
                break;
            }
        }
    }
    map
}

/// Resolves `__MSG_key__` localized manifest strings using `_locales`.
fn localized_value(
    value: Option<&serde_json::Value>,
    messages: &HashMap<String, String>,
) -> Option<String> {
    let text = value?.as_str()?.trim();
    if text.starts_with("__MSG_") && text.ends_with("__") && text.len() > 8 {
        let key = text[6..text.len() - 2].to_ascii_lowercase();
        if let Some(message) = messages.get(&key) {
            return Some(message.clone());
        }
    }
    Some(text.to_string())
}

fn parse_manifest(dir: &Path) -> Result<ExtManifest, String> {
    let manifest_path = dir.join("manifest.json");
    match std::fs::metadata(&manifest_path) {
        Ok(meta) if meta.len() > 4 * 1024 * 1024 => {
            return Err("manifest.json is too large (limit 4 MB)".into());
        }
        _ => {}
    }
    let text = std::fs::read_to_string(&manifest_path)
        .map_err(|err| format!("manifest.json: {err}"))?;
    let value: serde_json::Value =
        serde_json::from_str(&text).map_err(|err| format!("manifest.json: {err}"))?;
    let manifest_version = value
        .get("manifest_version")
        .and_then(|v| v.as_u64())
        .unwrap_or(2);
    if manifest_version != 2 && manifest_version != 3 {
        return Err(format!("unsupported manifest_version {manifest_version}"));
    }
    let messages = load_locale_messages(
        dir,
        value.get("default_locale").and_then(|v| v.as_str()),
    );
    let name = localized_value(value.get("name"), &messages)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Extension".to_string());
    let version = value
        .get("version")
        .and_then(|v| v.as_str())
        .unwrap_or("0")
        .to_string();
    let description = localized_value(value.get("description"), &messages).unwrap_or_default();
    let icon = value.get("icons").and_then(icon_path_from_value);

    let action_value = value
        .get("action")
        .or_else(|| value.get("browser_action"))
        .or_else(|| value.get("page_action"));
    let action = action_value.map(|action| ActionInfo {
        popup: action
            .get("default_popup")
            .and_then(|v| v.as_str())
            .map(|s| s.trim_start_matches('/').to_string())
            .filter(|s| !s.is_empty()),
        title: localized_value(action.get("default_title"), &messages),
        icon: action.get("default_icon").and_then(icon_path_from_value),
    });

    let mut content_scripts = Vec::new();
    if let Some(list) = value.get("content_scripts").and_then(|v| v.as_array()) {
        for script in list {
            let matches = string_list(script.get("matches"));
            if matches.is_empty() {
                continue;
            }
            content_scripts.push(ContentScript {
                matches,
                exclude_matches: string_list(script.get("exclude_matches")),
                js: string_list(script.get("js")),
                css: string_list(script.get("css")),
                run_at: script
                    .get("run_at")
                    .and_then(|v| v.as_str())
                    .unwrap_or("document_idle")
                    .to_string(),
            });
        }
    }

    let background = value.get("background").map(|bg| BackgroundInfo {
        scripts: string_list(bg.get("scripts")),
        service_worker: bg
            .get("service_worker")
            .and_then(|v| v.as_str())
            .map(str::to_string),
        page: bg
            .get("page")
            .and_then(|v| v.as_str())
            .map(str::to_string),
    });
    let background = background.filter(|bg| {
        !bg.scripts.is_empty() || bg.service_worker.is_some() || bg.page.is_some()
    });

    let mut permissions = string_list(value.get("permissions"));
    let mut host_permissions = string_list(value.get("host_permissions"));
    // MV2 manifests mix site patterns into `permissions`; surface them as
    // host permissions in the install prompt instead.
    for permission in &permissions {
        if permission.contains("://") || permission.contains('<') {
            if !host_permissions.contains(permission) {
                host_permissions.push(permission.clone());
            }
        }
    }
    permissions.retain(|p| !p.contains("://") && !p.contains('<'));
    permissions.sort();
    permissions.dedup();
    host_permissions.sort();
    host_permissions.dedup();

    Ok(ExtManifest {
        name,
        version,
        description,
        icon,
        action,
        content_scripts,
        background,
        permissions,
        host_permissions,
    })
}

// ── Path safety & file helpers ───────────────────────────────────────────

/// Resolves `relative` inside `base` (which must be a directory inside the
/// extensions folder). Rejects traversal and absolute paths.
fn resolve_in(base: &Path, relative: &str) -> Option<PathBuf> {
    let cleaned = relative.replace('\\', "/");
    let mut out = base.to_path_buf();
    for part in cleaned.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." || part.contains(':') {
            return None;
        }
        out.push(part);
    }
    let base_canon = std::fs::canonicalize(base).ok()?;
    let target_canon = std::fs::canonicalize(&out).ok()?;
    if target_canon.starts_with(&base_canon) {
        Some(target_canon)
    } else {
        None
    }
}

fn copy_dir(src: &Path, dest: &Path) -> Result<(), String> {
    let mut total: u64 = 0;
    let mut count = 0usize;
    fn recurse(
        src: &Path,
        dest: &Path,
        total: &mut u64,
        count: &mut usize,
    ) -> Result<(), String> {
        std::fs::create_dir_all(dest).map_err(|e| format!("create dir: {e}"))?;
        let entries = std::fs::read_dir(src).map_err(|e| format!("read dir: {e}"))?;
        for entry in entries {
            let entry = entry.map_err(|e| format!("read dir: {e}"))?;
            let name = entry.file_name();
            let name_str = name.to_string_lossy();
            if name_str == "." || name_str == ".." {
                continue;
            }
            let from = entry.path();
            let to = dest.join(&name);
            let meta = entry.metadata().map_err(|e| format!("stat: {e}"))?;
            *count += 1;
            if *count > MAX_FILES {
                return Err("too many files".into());
            }
            if meta.is_dir() {
                recurse(&from, &to, total, count)?;
            } else if meta.is_file() {
                *total += meta.len();
                if *total > MAX_UNPACKED_BYTES {
                    return Err("extension too large".into());
                }
                std::fs::copy(&from, &to).map_err(|e| format!("copy: {e}"))?;
            }
        }
        Ok(())
    }
    recurse(src, dest, &mut total, &mut count)
}

fn extract_zip(zip_bytes: &[u8], dest: &Path) -> Result<(), String> {
    let mut archive =
        zip::ZipArchive::new(Cursor::new(zip_bytes)).map_err(|e| format!("bad archive: {e}"))?;
    if archive.len() > MAX_FILES {
        return Err("archive has too many files".into());
    }
    let mut total: u64 = 0;
    for index in 0..archive.len() {
        let mut file = archive
            .by_index(index)
            .map_err(|e| format!("archive entry: {e}"))?;
        let Some(rel) = file.enclosed_name().map(PathBuf::from) else {
            return Err("unsafe path in archive".into());
        };
        let out_path = dest.join(&rel);
        if file.is_dir() {
            std::fs::create_dir_all(&out_path).map_err(|e| format!("mkdir: {e}"))?;
            continue;
        }
        if let Some(parent) = out_path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("mkdir: {e}"))?;
        }
        let mut out = std::fs::File::create(&out_path).map_err(|e| format!("create file: {e}"))?;
        let remaining = MAX_UNPACKED_BYTES.saturating_sub(total);
        let mut limited = file.by_ref().take(remaining + 1);
        let copied = std::io::copy(&mut limited, &mut out).map_err(|e| format!("extract: {e}"))?;
        total = total.saturating_add(copied);
        if total > MAX_UNPACKED_BYTES {
            let _ = std::fs::remove_file(&out_path);
            return Err("archive too large".into());
        }
    }
    Ok(())
}

// ── CRX decoding ─────────────────────────────────────────────────────────

struct CrxContent {
    zip: Vec<u8>,
    id: String,
}

fn read_varint(data: &[u8], pos: &mut usize) -> Option<u64> {
    let mut result: u64 = 0;
    let mut shift = 0u32;
    loop {
        let byte = *data.get(*pos)?;
        *pos += 1;
        result |= ((byte & 0x7f) as u64) << shift;
        if byte & 0x80 == 0 {
            return Some(result);
        }
        shift += 7;
        if shift > 63 {
            return None;
        }
    }
}

fn proto_bytes<'a>(data: &'a [u8], pos: &mut usize) -> Option<&'a [u8]> {
    let len = read_varint(data, pos)? as usize;
    if *pos + len > data.len() {
        return None;
    }
    let slice = &data[*pos..*pos + len];
    *pos += len;
    Some(slice)
}

enum CrxPublicKey {
    Rsa { n: Vec<u8>, e: Vec<u8> },
    EcP256(Vec<u8>),
}

fn der_tlv<'a>(data: &'a [u8], pos: &mut usize) -> Option<(u8, &'a [u8])> {
    let tag = *data.get(*pos)?;
    *pos += 1;
    let first = *data.get(*pos)?;
    *pos += 1;
    let len = if first & 0x80 == 0 {
        first as usize
    } else {
        let count = (first & 0x7f) as usize;
        if count == 0 || count > 4 || *pos + count > data.len() {
            return None;
        }
        let mut value = 0usize;
        for _ in 0..count {
            value = (value << 8) | *data.get(*pos)? as usize;
            *pos += 1;
        }
        value
    };
    if *pos + len > data.len() {
        return None;
    }
    let value = &data[*pos..*pos + len];
    *pos += len;
    Some((tag, value))
}

fn strip_der_integer(value: &[u8]) -> Option<Vec<u8>> {
    if value.is_empty() || value[0] & 0x80 != 0 {
        return None;
    }
    let mut out = value;
    while out.len() > 1 && out[0] == 0 {
        out = &out[1..];
    }
    if out.is_empty() {
        None
    } else {
        Some(out.to_vec())
    }
}

/// Parses a SubjectPublicKeyInfo DER public key (RSA PKCS#1 or EC P-256).
fn parse_spki_public_key(spki: &[u8], ecdsa: bool) -> Option<CrxPublicKey> {
    const RSA_OID: &[u8] = &[0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x01, 0x01];
    const EC_OID: &[u8] = &[0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x02, 0x01];
    const P256_OID: &[u8] = &[0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x03, 0x01, 0x07];
    let mut pos = 0usize;
    let (tag, outer) = der_tlv(spki, &mut pos)?;
    if tag != 0x30 || pos != spki.len() {
        return None;
    }
    let mut outer_pos = 0usize;
    let (tag, alg) = der_tlv(outer, &mut outer_pos)?;
    if tag != 0x30 {
        return None;
    }
    let mut alg_pos = 0usize;
    let (tag, alg_oid) = der_tlv(alg, &mut alg_pos)?;
    if tag != 0x06 {
        return None;
    }
    let (tag, bits) = der_tlv(outer, &mut outer_pos)?;
    if tag != 0x03 || outer_pos != outer.len() || bits.is_empty() || bits[0] != 0 {
        return None;
    }
    let key_bytes = &bits[1..];
    if !ecdsa {
        if alg_oid != RSA_OID {
            return None;
        }
        let mut seq_pos = 0usize;
        let (tag, seq) = der_tlv(key_bytes, &mut seq_pos)?;
        if tag != 0x30 || seq_pos != key_bytes.len() {
            return None;
        }
        let mut inner = 0usize;
        let (tag_n, n) = der_tlv(seq, &mut inner)?;
        let (tag_e, e) = der_tlv(seq, &mut inner)?;
        if tag_n != 0x02 || tag_e != 0x02 || inner != seq.len() {
            return None;
        }
        Some(CrxPublicKey::Rsa {
            n: strip_der_integer(n)?,
            e: strip_der_integer(e)?,
        })
    } else {
        if alg_oid != EC_OID {
            return None;
        }
        let (tag, curve) = der_tlv(alg, &mut alg_pos)?;
        if tag != 0x06 || curve != P256_OID || alg_pos != alg.len() {
            return None;
        }
        if key_bytes.len() != 65 || key_bytes[0] != 0x04 {
            return None;
        }
        Some(CrxPublicKey::EcP256(key_bytes.to_vec()))
    }
}

fn verify_crx_signature(
    public_key: &[u8],
    signature: &[u8],
    message: &[u8],
    ecdsa: bool,
) -> bool {
    if signature.is_empty() {
        return false;
    }
    match parse_spki_public_key(public_key, ecdsa) {
        Some(CrxPublicKey::Rsa { n, e }) => {
            let components = ring::signature::RsaPublicKeyComponents {
                n: n.as_slice(),
                e: e.as_slice(),
            };
            components
                .verify(
                    &ring::signature::RSA_PKCS1_2048_8192_SHA256,
                    message,
                    signature,
                )
                .is_ok()
        }
        Some(CrxPublicKey::EcP256(point)) => {
            ring::signature::UnparsedPublicKey::new(
                &ring::signature::ECDSA_P256_SHA256_ASN1,
                &point,
            )
            .verify(message, signature)
            .is_ok()
        }
        None => false,
    }
}

fn parse_key_proof(payload: &[u8]) -> Result<(Vec<u8>, Vec<u8>), String> {
    let mut inner = 0usize;
    let mut public_key = Vec::new();
    let mut signature = Vec::new();
    while inner < payload.len() {
        let key = read_varint(payload, &mut inner).ok_or("bad CRX3 key proof")?;
        let field = key >> 3;
        let wire = key & 7;
        match wire {
            0 => {
                read_varint(payload, &mut inner).ok_or("bad CRX3 key proof")?;
            }
            2 => {
                let blob = proto_bytes(payload, &mut inner).ok_or("bad CRX3 key proof")?;
                if field == 1 {
                    public_key = blob.to_vec();
                } else if field == 2 {
                    signature = blob.to_vec();
                }
            }
            1 => inner = inner.checked_add(8).ok_or("bad CRX3 key proof")?,
            5 => inner = inner.checked_add(4).ok_or("bad CRX3 key proof")?,
            _ => return Err("bad CRX3 key proof".into()),
        }
        if inner > payload.len() {
            return Err("bad CRX3 key proof".into());
        }
    }
    if public_key.is_empty() || signature.is_empty() {
        return Err("incomplete CRX3 key proof".into());
    }
    Ok((public_key, signature))
}

fn parse_signed_data_crx_id(payload: &[u8]) -> Result<Vec<u8>, String> {
    let mut inner = 0usize;
    let mut crx_id = Vec::new();
    while inner < payload.len() {
        let key = read_varint(payload, &mut inner).ok_or("bad CRX3 signed data")?;
        let field = key >> 3;
        let wire = key & 7;
        match wire {
            0 => {
                read_varint(payload, &mut inner).ok_or("bad CRX3 signed data")?;
            }
            2 => {
                let blob = proto_bytes(payload, &mut inner).ok_or("bad CRX3 signed data")?;
                if field == 1 {
                    crx_id = blob.to_vec();
                }
            }
            1 => inner = inner.checked_add(8).ok_or("bad CRX3 signed data")?,
            5 => inner = inner.checked_add(4).ok_or("bad CRX3 signed data")?,
            _ => return Err("bad CRX3 signed data".into()),
        }
        if inner > payload.len() {
            return Err("bad CRX3 signed data".into());
        }
    }
    if crx_id.len() != 16 {
        return Err("CRX3 crx_id must be 16 bytes".into());
    }
    Ok(crx_id)
}

/// Parses a CRX2 or CRX3 archive, verifies its cryptographic signature
/// against the embedded public key / signed header, verifies the CRX id
/// (including `expected_id` when given) and returns the zip payload.
fn parse_crx(bytes: &[u8], expected_id: Option<&str>) -> Result<CrxContent, String> {
    if bytes.len() < 16 || &bytes[0..4] != b"Cr24" {
        return Err("not a CRX file (bad magic)".into());
    }
    let version = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    let (id, zip_offset) = match version {
        2 => {
            let pk_len = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) as usize;
            let sig_len = u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]) as usize;
            let start = 16usize;
            let zip_offset = start
                .checked_add(pk_len)
                .and_then(|v| v.checked_add(sig_len))
                .ok_or("bad CRX2 header")?;
            if zip_offset > bytes.len() || pk_len == 0 || sig_len == 0 || pk_len > 64 * 1024 {
                return Err("truncated CRX2 header".into());
            }
            let public_key = &bytes[start..start + pk_len];
            let signature = &bytes[start + pk_len..start + pk_len + sig_len];
            let zip = &bytes[zip_offset..];
            if !verify_crx_signature(public_key, signature, zip, false) {
                return Err("CRX2 signature verification failed".into());
            }
            (extension_id_from_pubkey(public_key), zip_offset)
        }
        3 => {
            let header_len = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) as usize;
            let zip_offset = 12usize.checked_add(header_len).ok_or("bad CRX3 header")?;
            if zip_offset > bytes.len() || header_len == 0 {
                return Err("truncated CRX3 header".into());
            }
            let header = &bytes[12..zip_offset];
            let mut pos = 0usize;
            let mut proofs: Vec<(Vec<u8>, Vec<u8>, bool)> = Vec::new();
            let mut signed_header: Option<&[u8]> = None;
            while pos < header.len() {
                let key = read_varint(header, &mut pos).ok_or("bad CRX3 protobuf")?;
                let field = key >> 3;
                let wire = key & 7;
                match wire {
                    0 => {
                        read_varint(header, &mut pos).ok_or("bad CRX3 protobuf")?;
                    }
                    1 => {
                        if pos + 8 > header.len() {
                            return Err("bad CRX3 protobuf".into());
                        }
                        pos += 8;
                    }
                    5 => {
                        if pos + 4 > header.len() {
                            return Err("bad CRX3 protobuf".into());
                        }
                        pos += 4;
                    }
                    2 => {
                        let payload = proto_bytes(header, &mut pos).ok_or("bad CRX3 protobuf")?;
                        match field {
                            2 | 3 => {
                                let (pk, sig) = parse_key_proof(payload)?;
                                if pk.len() > 64 * 1024 || sig.len() > 64 * 1024 {
                                    return Err("CRX3 key proof too large".into());
                                }
                                proofs.push((pk, sig, field == 3));
                            }
                            // Field 4 is `verified_contents` (optional signed
                            // file-tree metadata); the signed header that
                            // carries `crx_id` is field 10000.
                            4 => {}
                            10000 => {
                                if payload.len() > 64 * 1024 {
                                    return Err("CRX3 signed header too large".into());
                                }
                                if signed_header.replace(payload).is_some() {
                                    return Err("duplicate CRX3 signed header".into());
                                }
                            }
                            _ => {}
                        }
                    }
                    _ => return Err("bad CRX3 protobuf".into()),
                }
            }
            let signed_header = signed_header.ok_or("CRX3 has no signed header")?;
            let crx_id = parse_signed_data_crx_id(signed_header)?;
            let zip = &bytes[zip_offset..];
            let mut signed_message = Vec::with_capacity(16 + 4 + signed_header.len() + zip.len());
            signed_message.extend_from_slice(b"CRX3 SignedData\0");
            signed_message.extend_from_slice(&(signed_header.len() as u32).to_le_bytes());
            signed_message.extend_from_slice(signed_header);
            signed_message.extend_from_slice(zip);
            let mut verified_key: Option<Vec<u8>> = None;
            for (public_key, signature, ecdsa) in proofs {
                let digest = sha256(&public_key);
                if digest[..16] != crx_id[..] {
                    continue;
                }
                if verify_crx_signature(&public_key, &signature, &signed_message, ecdsa) {
                    verified_key = Some(public_key);
                    break;
                }
            }
            let Some(public_key) = verified_key else {
                return Err("CRX3 signature verification failed".into());
            };
            (extension_id_from_pubkey(&public_key), zip_offset)
        }
        other => return Err(format!("unsupported CRX version {other}")),
    };
    if let Some(expected) = expected_id {
        if !expected.is_empty() && id != expected {
            return Err("CRX id does not match the requested extension".into());
        }
    }
    Ok(CrxContent {
        zip: bytes[zip_offset..].to_vec(),
        id,
    })
}

// ── Info & events ────────────────────────────────────────────────────────

fn icon_data_url(entry: &ExtEntry) -> Option<String> {
    let rel = entry
        .manifest
        .icon
        .clone()
        .or_else(|| entry.manifest.action.as_ref().and_then(|a| a.icon.clone()))?;
    let path = resolve_in(&entry.dir, &rel)?;
    let bytes = std::fs::read(&path).ok()?;
    if bytes.len() > 2 * 1024 * 1024 {
        return None;
    }
    let mime = match path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "svg" => "image/svg+xml",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "ico" => "image/x-icon",
        _ => "image/png",
    };
    Some(format!("data:{mime};base64,{}", base64_encode(&bytes)))
}

fn entry_info(entry: &ExtEntry) -> ExtensionInfo {
    let mut permissions = entry.manifest.permissions.clone();
    for host in &entry.manifest.host_permissions {
        if !permissions.contains(host) {
            permissions.push(host.clone());
        }
    }
    ExtensionInfo {
        id: entry.id.clone(),
        name: entry.manifest.name.clone(),
        version: entry.manifest.version.clone(),
        description: entry.manifest.description.clone(),
        enabled: entry.enabled,
        source: entry.source.clone(),
        icon: icon_data_url(entry),
        popup: entry
            .manifest
            .action
            .as_ref()
            .and_then(|a| a.popup.as_ref())
            .is_some(),
        background: entry.manifest.background.is_some(),
        badge: entry.badge.clone(),
        permissions,
        errors: entry.errors.clone(),
    }
}

pub fn list() -> Vec<ExtensionInfo> {
    with_registry(|items| items.iter().map(entry_info).collect()).unwrap_or_default()
}

pub fn emit_extensions() {
    bridge::broadcast(ShellEvent::ExtensionsChanged {
        extensions: list(),
    });
}

// ── Extension pages served by the loopback UI server ─────────────────────

const EXT_SHIM_BODY: &str = r#"
  var EXT_ID = CFG.id;
  var CAP = CFG.cap || '';
  var CTX = CFG.ctx;
  if (CTX !== 'content') {
    var SHIM_GUARD = '__bunExtShim_' + EXT_ID;
    if (window[SHIM_GUARD]) return;
    window[SHIM_GUARD] = true;
  }
  var PREFIX = CFG.prefix;
  var BASE = CFG.base;
  var MANIFEST = CFG.manifest || {};
  var RPC_COUNTER = 1;
  var RPC_PENDING = {};
  var __bunCefQuery = window.cefQuery;
  function rpc(method, params, cb) {
    var id = RPC_COUNTER++;
    if (cb) RPC_PENDING[id] = cb;
    if (typeof __bunCefQuery !== 'function') { if (cb) cb(null); return; }
    __bunCefQuery.call(window, {
      request: JSON.stringify({ type: 'extRpc', ext: EXT_ID, ctx: CTX, cap: CAP, callId: id, method: method, params: params || {} }),
      onSuccess: function (response) {
        var value = null;
        try { value = JSON.parse(response); } catch (e) { value = response; }
        var fn = RPC_PENDING[id];
        delete RPC_PENDING[id];
        if (fn) fn(value);
      },
      onFailure: function () {
        var fn = RPC_PENDING[id];
        delete RPC_PENDING[id];
        if (fn) fn(null);
      }
    });
  }
  function dual(exec) {
    return function () {
      var args = Array.prototype.slice.call(arguments);
      var cb = null;
      if (args.length && typeof args[args.length - 1] === 'function') cb = args.pop();
      return new Promise(function (resolve) {
        exec(args, function (value) {
          if (cb) { try { cb(value); } catch (e) {} }
          resolve(value);
        });
      });
    };
  }
  function makeEvent() {
    var ls = [];
    return {
      addListener: function (fn) { if (typeof fn === 'function') ls.push(fn); },
      removeListener: function (fn) { var i = ls.indexOf(fn); if (i >= 0) ls.splice(i, 1); },
      hasListener: function (fn) { return ls.indexOf(fn) >= 0; },
      _fire: function () { var args = arguments; ls.slice().forEach(function (fn) { try { fn.apply(null, args); } catch (e) {} }); }
    };
  }
  var listeners = [];
  var onMessageEvent = {
    addListener: function (fn) { if (typeof fn === 'function') listeners.push(fn); },
    removeListener: function (fn) { var i = listeners.indexOf(fn); if (i >= 0) listeners.splice(i, 1); },
    hasListener: function (fn) { return listeners.indexOf(fn) >= 0; }
  };
  var onInstalled = makeEvent();
  var onStartup = makeEvent();
  var onChanged = makeEvent();
  var storageAreas = {};
  function storageArea(area) {
    if (storageAreas[area]) return storageAreas[area];
    storageAreas[area] = {
      get: dual(function (args, done) {
        var keys = args[0];
        if (keys === undefined) keys = null;
        rpc('storage.get', { area: area, keys: keys }, function (items) { done(items || {}); });
      }),
      set: dual(function (args, done) {
        var items = args[0] || {};
        rpc('storage.set', { area: area, items: items }, function () {
          try { onChanged._fire(items, area); } catch (e) {}
          done();
        });
      }),
      remove: dual(function (args, done) {
        rpc('storage.remove', { area: area, keys: args[0] }, function () { done(); });
      }),
      clear: dual(function (args, done) {
        rpc('storage.clear', { area: area }, function () { done(); });
      })
    };
    return storageAreas[area];
  }
  var runtime = {
    id: EXT_ID,
    getManifest: function () { return MANIFEST; },
    getURL: function (path) { return BASE + String(path || '').replace(/^\/+/, ''); },
    sendMessage: dual(function (args, done) {
      var message = args[0];
      rpc('runtime.sendMessage', { message: message === undefined ? null : message }, function (resp) { done(resp); });
    }),
    onMessage: onMessageEvent,
    onInstalled: onInstalled,
    onStartup: onStartup,
    onConnect: makeEvent(),
    connect: function () { return { name: '', postMessage: function () {}, disconnect: function () {}, onMessage: makeEvent(), onDisconnect: makeEvent() }; },
    getPlatformInfo: dual(function (args, done) { done({ os: 'win', arch: 'x86-64' }); }),
    lastError: undefined,
    openOptionsPage: function () {}
  };
  var tabs = {
    query: dual(function (args, done) { rpc('tabs.query', { query: args[0] || {} }, function (list) { done(list || []); }); }),
    sendMessage: dual(function (args, done) {
      rpc('tabs.sendMessage', { tabId: args[0], message: args[1] === undefined ? null : args[1] }, function (resp) { done(resp); });
    }),
    create: dual(function (args, done) {
      var props = args[0] || {};
      rpc('tabs.create', { url: props.url || null, active: props.active !== false }, function (tab) { done(tab || {}); });
    }),
    update: dual(function (args, done) { done({}); }),
    get: dual(function (args, done) { done({}); }),
    onUpdated: makeEvent(),
    onActivated: makeEvent(),
    onRemoved: makeEvent(),
    onCreated: makeEvent()
  };
  function makeActionApi() {
    return {
      setBadgeText: dual(function (args, done) { rpc('action.setBadgeText', { text: (args[0] && args[0].text) || '' }, function () { done(); }); }),
      setBadgeBackgroundColor: dual(function (args, done) { done(); }),
      setTitle: dual(function (args, done) { done(); }),
      setIcon: dual(function (args, done) { done(); }),
      setPopup: dual(function (args, done) { done(); }),
      getPopup: dual(function (args, done) { done(''); }),
      onClicked: makeEvent()
    };
  }
  var action = makeActionApi();
  var chromeObj = {
    runtime: runtime,
    storage: { local: storageArea('local'), sync: storageArea('sync'), session: storageArea('session'), onChanged: onChanged },
    tabs: tabs,
    action: action,
    browserAction: action,
    pageAction: action,
    i18n: { getMessage: function (key) { return key; }, getUILanguage: function () { return 'en-US'; } },
    extension: { getURL: runtime.getURL, getManifest: runtime.getManifest, sendMessage: runtime.sendMessage, onMessage: onMessageEvent, id: EXT_ID },
    alarms: { create: function () {}, clear: dual(function (args, done) { done(true); }), onAlarm: makeEvent() },
    notifications: { create: dual(function (args, done) { done(''); }), onClicked: makeEvent(), onClosed: makeEvent() },
    contextMenus: { create: function () {}, removeAll: dual(function (args, done) { done(); }), onClicked: makeEvent() },
    scripting: { executeScript: dual(function (args, done) { done([]); }) }
  };
  var __bunChrome = chromeObj;
  if (CTX !== 'content') {
    try { if (!window.chrome) window.chrome = {}; } catch (e) {}
    try { if (!window.chrome) Object.defineProperty(window, 'chrome', { value: {}, configurable: true, writable: true }); } catch (e) {}
    Object.keys(chromeObj).forEach(function (k) {
      try {
        if (!window.chrome[k]) window.chrome[k] = chromeObj[k];
        else { Object.keys(chromeObj[k]).forEach(function (kk) { try { if (window.chrome[k][kk] === undefined) window.chrome[k][kk] = chromeObj[k][kk]; } catch (e) {} }); }
      } catch (e) {}
    });
    try {
      if (!window.chrome.runtime) {
        window.chrome = chromeObj;
        if (window.chrome.runtime) {} else Object.defineProperty(window, 'chrome', { value: chromeObj, configurable: true, writable: true });
      }
    } catch (e) {
      try { Object.defineProperty(window, 'chrome', { value: chromeObj, configurable: true, writable: true }); } catch (e2) {}
    }
    if (typeof window.browser === 'undefined') { try { window.browser = window.chrome; } catch (e) {} }
  }
  if (CTX === 'background' && typeof self === 'undefined') { try { window.self = window; } catch (e) {} }
  if (CTX === 'background' && typeof window.importScripts !== 'function') {
    window.importScripts = function () {
      for (var i = 0; i < arguments.length; i++) {
        var url = String(arguments[i]);
        if (!/^https?:/.test(url)) url = BASE + url.replace(/^\/+/, '');
        try {
          var xhr = new XMLHttpRequest();
          xhr.open('GET', url, false);
          xhr.send();
          if (xhr.status === 200) { (0, eval)(xhr.responseText); }
        } catch (e) {}
      }
    };
  }
  function dispatchTo(list, replyMethod, message, token) {
    var responded = false;
    function reply(v) {
      if (responded) return;
      responded = true;
      rpc(replyMethod, { token: token, value: v === undefined ? null : v }, function () {});
    }
    var async = false;
    list.slice().forEach(function (fn) {
      try {
        var ret = fn(message, { id: EXT_ID }, reply);
        if (ret === true) async = true;
        else if (ret && typeof ret.then === 'function') { async = true; ret.then(reply, function () { reply(null); }); }
        else if (ret !== undefined) reply(ret);
      } catch (e) {}
    });
    if (!async) setTimeout(function () { reply(undefined); }, 25);
  }
  if (CTX === 'content') {
    var RECV_KEY = CFG.recvKey || '';
    var RECV_SECRET = CFG.recvSecret || '';
    if (RECV_KEY) {
      try {
        // Hidden, read-only receiver: page scripts cannot enumerate it or
        // replace it with a wrapper to observe the per-document secret.
        Object.defineProperty(window, RECV_KEY, {
          value: function (secret, message, token) {
            if (secret !== RECV_SECRET) return;
            dispatchTo(listeners, 'runtime.replyContent', message, token);
          },
          writable: false,
          configurable: false,
          enumerable: false
        });
      } catch (e) {}
    }
  } else {
    window.__bunExtDispatchMessage = function (ext, message, token) {
      if (ext !== EXT_ID) return;
      dispatchTo(listeners, 'runtime.reply', message, token);
    };
  }
  if (CTX === 'background') {
    setTimeout(function () { try { onInstalled._fire({ reason: 'install' }); onStartup._fire(); } catch (e) {} }, 0);
  }
  if (CTX === 'popup') {
    window.addEventListener('load', function () {
      setTimeout(function () {
        try {
          var body = document.body || document.documentElement;
          var r = body.getBoundingClientRect();
          var cs = window.getComputedStyle(body);
          var w = Math.ceil(r.width + (parseFloat(cs.marginLeft) || 0) + (parseFloat(cs.marginRight) || 0));
          var h = Math.ceil(r.height + (parseFloat(cs.marginTop) || 0) + (parseFloat(cs.marginBottom) || 0));
          if (w > 0 && h > 0) rpc('popup.resize', { width: w, height: h }, function () {});
        } catch (e) {}
      }, 80);
    });
  }
"#;

fn shim_script() -> String {
    format!(
        "(function(){{\n\
  var s = document.currentScript; var src = s ? s.src : '';\n\
  var q = src.indexOf('?'); var params = {{}};\n\
  if (q >= 0) {{ src.slice(q + 1).split('&').forEach(function(p){{ var kv = p.split('='); params[decodeURIComponent(kv[0])] = decodeURIComponent(kv[1] || ''); }}); }}\n\
  var ctx = params.ctx || 'popup';\n\
  var base = src.split('?')[0]; var idx = base.lastIndexOf('/ext-shim.js');\n\
  var prefixUrl = idx >= 0 ? base.slice(0, idx + 1) : '/';\n\
  var prefix = prefixUrl; var origin = location.origin;\n\
  if (prefix.indexOf(origin) === 0) prefix = prefix.slice(origin.length);\n\
  var meta = {{}};\n\
  try {{ var xhr = new XMLHttpRequest(); xhr.open('GET', prefix + 'ext-meta/', false); xhr.send(); if (xhr.status === 200) meta = JSON.parse(xhr.responseText); }} catch (e) {{}}\n\
  var CFG = {{ id: meta.id || '', ctx: ctx, cap: '', prefix: prefix, base: meta.base || (prefix + 'ext-asset/'), manifest: meta.manifest || {{}} }};\n\
{EXT_SHIM_BODY}\n\
}})();"
    )
}

fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn json_for_js(value: &serde_json::Value) -> String {
    serde_json::to_string(value)
        .unwrap_or_else(|_| "null".to_string())
        .replace('<', "\\u003c")
}

fn manifest_json(entry: &ExtEntry) -> serde_json::Value {
    serde_json::from_str::<serde_json::Value>(
        &std::fs::read_to_string(entry.dir.join("manifest.json")).unwrap_or_default(),
    )
    .unwrap_or(serde_json::Value::Null)
}

/// Serves a request on the dedicated extension origin.
///
/// Every path lives under the per-launch server token *and* the per-extension
/// secret: `/s/<token>/x/<secret>/{ext-page,ext-asset,ext-bg,ext-meta}/...`.
/// Knowing one extension's secret never exposes another extension's files or
/// the browser UI origin.
pub fn serve(raw_path: &str, server_prefix: &str) -> Option<(Vec<u8>, String)> {
    let (path_only, _query) = raw_path.split_once('?').unwrap_or((raw_path, ""));
    let rel = path_only.strip_prefix(server_prefix)?;
    let rest = rel.strip_prefix("x/")?;
    let (secret, tail) = rest.split_once('/')?;
    let ext_id = ext_id_for_secret(secret)?;
    let enabled = with_registry(|items| {
        items
            .iter()
            .any(|entry| entry.id == ext_id && entry.enabled)
    })
    .unwrap_or(false);
    if !enabled {
        return None;
    }
    let path_prefix = format!("{server_prefix}x/{secret}/");
    if tail == "ext-shim.js" {
        return Some((shim_script().into_bytes(), "text/javascript".to_string()));
    }
    if tail == "ext-meta/" || tail == "ext-meta" {
        let (manifest, base) = with_registry(|items| {
            let entry = items.iter().find(|e| e.id == ext_id)?;
            Some((
                manifest_json(entry),
                format!("{path_prefix}ext-asset/"),
            ))
        })??;
        let body = serde_json::json!({ "id": ext_id, "manifest": manifest, "base": base });
        return Some((body.to_string().into_bytes(), "application/json".to_string()));
    }
    if let Some(file) = tail.strip_prefix("ext-bg/") {
        let html = background_html(&ext_id, &path_prefix, file)?;
        return Some((html.into_bytes(), "text/html".to_string()));
    }
    if let Some(file) = tail.strip_prefix("ext-page/") {
        let lower = file.to_ascii_lowercase();
        if lower.ends_with(".html") || lower.ends_with(".htm") || !lower.contains('.') {
            let html = inject_shim_into_page(&ext_id, file, &path_prefix)?;
            return Some((html.into_bytes(), "text/html".to_string()));
        }
        // Relative assets of a popup page (scripts, styles, images) resolve
        // under ext-page/ as well; serve them verbatim.
        return read_extension_file(&ext_id, file);
    }
    if let Some(file) = tail.strip_prefix("ext-asset/") {
        let lower = file.to_ascii_lowercase();
        if lower.ends_with(".html") || lower.ends_with(".htm") {
            // Extension pages reached through `chrome.runtime.getURL(...)`.
            let html = inject_shim_into_page(&ext_id, file, &path_prefix)?;
            return Some((html.into_bytes(), "text/html".to_string()));
        }
        return read_extension_file(&ext_id, file);
    }
    None
}

fn valid_ext_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn ext_dir_for(ext_id: &str) -> Option<PathBuf> {
    if !valid_ext_id(ext_id) {
        return None;
    }
    let dir = extensions_dir().join(ext_id);
    if dir.is_dir() {
        Some(dir)
    } else {
        None
    }
}

fn read_extension_file(ext_id: &str, file: &str) -> Option<(Vec<u8>, String)> {
    let dir = ext_dir_for(ext_id)?;
    let path = resolve_in(&dir, file)?;
    let meta = std::fs::metadata(&path).ok()?;
    if !meta.is_file() || meta.len() > 32 * 1024 * 1024 {
        return None;
    }
    let bytes = std::fs::read(&path).ok()?;
    Some((bytes, bun_core::assets::mime_for(file).to_string()))
}

fn inject_shim_into_page(ext_id: &str, file: &str, path_prefix: &str) -> Option<String> {
    let (bytes, _) = read_extension_file(ext_id, file)?;
    let html = String::from_utf8_lossy(&bytes).to_string();
    let tag = format!(
        "<script src=\"{path_prefix}ext-shim.js?ctx=popup\"></script>"
    );
    let lower = html.to_ascii_lowercase();
    if let Some(pos) = lower.find("<head") {
        if let Some(close) = html[pos..].find('>') {
            let insert_at = pos + close + 1;
            let mut out = String::with_capacity(html.len() + tag.len());
            out.push_str(&html[..insert_at]);
            out.push_str(&tag);
            out.push_str(&html[insert_at..]);
            return Some(out);
        }
    }
    if let Some(pos) = lower.find("<html") {
        if let Some(close) = html[pos..].find('>') {
            let insert_at = pos + close + 1;
            let mut out = String::with_capacity(html.len() + tag.len());
            out.push_str(&html[..insert_at]);
            out.push_str(&tag);
            out.push_str(&html[insert_at..]);
            return Some(out);
        }
    }
    Some(format!("{tag}{html}"))
}

fn background_html(ext_id: &str, path_prefix: &str, page_file: &str) -> Option<String> {
    let (name, bg) = with_registry(|items| {
        let entry = items.iter().find(|e| e.id == ext_id && e.enabled)?;
        let bg = entry.manifest.background.clone()?;
        Some((entry.manifest.name.clone(), bg))
    })??;
    if let Some(page) = &bg.page {
        // MV2 background.page: serve that page with the shim injected.
        if page == page_file || page_file == format!("{ext_id}.html") {
            return inject_shim_into_page(ext_id, page, path_prefix);
        }
    }
    let mut html = String::new();
    html.push_str("<!doctype html><html><head><meta charset=\"utf-8\"><title>");
    html.push_str(&escape_html(&name));
    html.push_str("</title><script src=\"");
    html.push_str(path_prefix);
    html.push_str("ext-shim.js?ctx=background\"></script></head><body>");
    let mut scripts: Vec<String> = bg.scripts.clone();
    if let Some(worker) = &bg.service_worker {
        scripts.push(worker.clone());
    }
    for script in scripts {
        let safe = script.trim_start_matches('/');
        html.push_str("<script src=\"");
        html.push_str(path_prefix);
        html.push_str("ext-asset/");
        html.push_str(&escape_html(safe));
        html.push_str("\"></script>");
    }
    html.push_str("</body></html>");
    Some(html)
}

// ── Content scripts ──────────────────────────────────────────────────────

fn wildcard_match(pattern: &str, text: &str) -> bool {
    // Simple glob matcher supporting `*` (no other metacharacters needed for
    // match patterns).
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let (mut star, mut mark) = (usize::MAX, 0usize);
    while ti < t.len() {
        if pi < p.len() && p[pi] == t[ti] {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = pi;
            mark = ti;
            pi += 1;
        } else if star != usize::MAX {
            pi = star + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

fn split_url(url: &str) -> Option<(String, String, String)> {
    let (scheme, rest) = url.split_once("://")?;
    let rest = rest.split('#').next().unwrap_or(rest);
    let (host_port, path) = match rest.find('/') {
        Some(pos) => (&rest[..pos], &rest[pos..]),
        None => (rest, "/"),
    };
    let host = host_port.split(':').next().unwrap_or(host_port);
    Some((
        scheme.to_ascii_lowercase(),
        host.to_ascii_lowercase(),
        path.to_string(),
    ))
}

fn matches_pattern(pattern: &str, url: &str) -> bool {
    let pattern = pattern.trim();
    if pattern == "<all_urls>" {
        return url.starts_with("http://") || url.starts_with("https://") || url.starts_with("file://");
    }
    let Some((pscheme, prest)) = pattern.split_once("://") else {
        return false;
    };
    let (p_host, p_path) = match prest.find('/') {
        Some(pos) => (&prest[..pos], &prest[pos..]),
        None => (prest, "/*"),
    };
    let Some((scheme, host, path)) = split_url(url) else {
        return false;
    };
    if pscheme == "*" {
        if scheme != "http" && scheme != "https" {
            return false;
        }
    } else if pscheme.to_ascii_lowercase() != scheme {
        return false;
    }
    // Chrome match patterns ignore the port part of the host (a pattern may
    // carry one, e.g. `http://127.0.0.1:8765/*`, but `host` never does).
    let p_host = p_host.to_ascii_lowercase();
    let p_host = p_host.split(':').next().unwrap_or(&p_host).to_string();
    let host_ok = if p_host == "*" {
        true
    } else if let Some(suffix) = p_host.strip_prefix("*.") {
        host == suffix || host.ends_with(&format!(".{suffix}"))
    } else {
        host == p_host
    };
    if !host_ok {
        return false;
    }
    wildcard_match(p_path, &path)
}

fn url_matches(script: &ContentScript, url: &str) -> bool {
    script.matches.iter().any(|p| matches_pattern(p, url))
        && !script.exclude_matches.iter().any(|p| matches_pattern(p, url))
}

fn read_ext_text(entry: &ExtEntry, rel: &str) -> Option<String> {
    let path = resolve_in(&entry.dir, rel.trim_start_matches('/'))?;
    std::fs::read_to_string(path).ok()
}

/// Injects matching content scripts (and the store helper on Chrome Web
/// Store pages) into the page's main frame. Called from `on_load_end`.
pub fn inject_for_page(browser_id: i32, frame: &Frame, page_url: &str) {
    let Some(prefix) = ext_prefix() else {
        return;
    };
    if page_url.starts_with("https://chromewebstore.google.com/") {
        let code = CefString::from(store_helper_script());
        frame.execute_java_script(Some(&code), None, 0);
    }
    let plans: Vec<(String, String, String, String)> = with_registry(|items| {
        let mut out = Vec::new();
        for entry in items.iter().filter(|e| e.enabled) {
            let mut css_all = String::new();
            let mut js_all = String::new();
            for script in &entry.manifest.content_scripts {
                if !url_matches(script, page_url) {
                    continue;
                }
                for css_file in &script.css {
                    if let Some(text) = read_ext_text(entry, css_file) {
                        css_all.push_str(&text);
                        css_all.push('\n');
                    }
                }
                for js_file in &script.js {
                    if let Some(text) = read_ext_text(entry, js_file) {
                        js_all.push_str("try {\n");
                        js_all.push_str(&text);
                        js_all.push_str("\n} catch (e) {}\n");
                    }
                }
                if js_all.len() > 4 * 1024 * 1024 {
                    break;
                }
            }
            if !css_all.is_empty() || !js_all.is_empty() {
                let manifest = manifest_json(entry);
                out.push((
                    entry.id.clone(),
                    json_for_js(&manifest),
                    css_all,
                    js_all,
                ));
            }
        }
        out
    })
    .unwrap_or_default();
    // A fresh per-document capability for every extension whose JS runs here.
    let mut caps_map: HashMap<String, ContentCap> = HashMap::new();
    for (ext_id, _, _, js) in &plans {
        if js.is_empty() {
            continue;
        }
        caps_map.insert(
            ext_id.clone(),
            ContentCap {
                ext_id: ext_id.clone(),
                cap: ui_server::random_hex(16),
                recv_key: format!("__bunRecv_{}", ui_server::random_hex(8)),
                recv_secret: ui_server::random_hex(16),
            },
        );
    }
    if let Ok(mut guard) = CONTENT_CAPS.lock() {
        guard.retain(|entry| entry.browser_id != browser_id);
        if !caps_map.is_empty() {
            guard.push(ContentCaps {
                browser_id,
                page_url: page_url.to_string(),
                caps: caps_map.values().cloned().collect(),
            });
        }
    }
    for (ext_id, manifest_json, css, js) in plans {
        let secret = secret_for(&ext_id);
        let base = format!("{prefix}x/{secret}/ext-asset/");
        if !css.is_empty() {
            let css_js = format!(
                "(function(){{var s=document.createElement('style');s.setAttribute('data-bun-ext','{ext_id}');s.textContent={};var h=document.head||document.documentElement;if(h)h.appendChild(s);}})();",
                serde_json::to_string(&css).unwrap_or_else(|_| "\"\"".to_string())
            );
            let code = CefString::from(css_js.as_str());
            frame.execute_java_script(Some(&code), None, 0);
        }
        if !js.is_empty() {
            let cap = caps_map.get(&ext_id).cloned().unwrap_or_else(|| ContentCap {
                ext_id: ext_id.clone(),
                cap: String::new(),
                recv_key: String::new(),
                recv_secret: String::new(),
            });
            let script = format!(
                "(function(){{\nvar CFG = {{ id: {id}, ctx: 'content', prefix: {prefix}, base: {base}, manifest: {manifest}, cap: {cap}, recvKey: {recv_key}, recvSecret: {recv_secret} }};\n{body}\n;(function(){{ var chrome = __bunChrome; var browser = __bunChrome; {code} }})();\n}})();",
                id = serde_json::to_string(&ext_id).unwrap_or_default(),
                prefix = serde_json::to_string(&prefix).unwrap_or_default(),
                base = serde_json::to_string(&base).unwrap_or_default(),
                manifest = manifest_json,
                cap = serde_json::to_string(&cap.cap).unwrap_or_default(),
                recv_key = serde_json::to_string(&cap.recv_key).unwrap_or_default(),
                recv_secret = serde_json::to_string(&cap.recv_secret).unwrap_or_default(),
                body = EXT_SHIM_BODY,
                code = js,
            );
            let code = CefString::from(script.as_str());
            frame.execute_java_script(Some(&code), None, 0);
        }
    }
}

fn store_helper_script() -> &'static str {
    r#"(function () {
  if (window.__bunStoreHelper) { if (window.__bunStoreRefresh) window.__bunStoreRefresh(); return; }
  window.__bunStoreHelper = true;
  function extIdFromUrl() {
    var m = location.pathname.match(/\/([a-p]{32})(?:[\/?]|$)/);
    if (m) return m[1];
    var m2 = location.href.match(/\/([a-p]{32})/);
    return m2 ? m2[1] : '';
  }
  function setLabel(text) {
    var btn = document.getElementById('bun-store-install');
    if (btn) btn.textContent = text;
  }
  function onClick() {
    var btn = document.getElementById('bun-store-install');
    if (!btn) return;
    var id = btn.dataset.extId;
    if (!id) return;
    setLabel('Preparing…');
    if (typeof window.cefQuery !== 'function') { setLabel('Install in Bun (unavailable)'); return; }
    window.cefQuery({
      request: JSON.stringify({ type: 'storeInstall', id: id }),
      onSuccess: function (resp) {
        resp = String(resp || '');
        if (resp === 'prompt') setLabel('Confirm in the Bun window');
        else if (resp.indexOf('error:') === 0) setLabel('Failed: ' + resp.slice(6).slice(0, 90));
        else setLabel('Install in Bun');
      },
      onFailure: function () { setLabel('Failed'); }
    });
  }
  function ensureButton() {
    var id = extIdFromUrl();
    var btn = document.getElementById('bun-store-install');
    if (!id) {
      if (btn) btn.style.display = 'none';
      return;
    }
    if (!btn) {
      btn = document.createElement('button');
      btn.id = 'bun-store-install';
      btn.type = 'button';
      btn.style.cssText = 'position:fixed;right:24px;bottom:24px;z-index:2147483640;display:flex;align-items:center;gap:8px;padding:12px 18px;border:0;border-radius:16px;background:#1f2430;color:#e8eaf2;font:600 14px system-ui,sans-serif;cursor:pointer;box-shadow:0 10px 30px rgba(0,0,0,.45),inset 0 0 0 1px rgba(255,255,255,.12);';
      btn.addEventListener('click', onClick);
      document.documentElement.appendChild(btn);
    }
    btn.style.display = 'flex';
    btn.dataset.extId = id;
    if (btn.textContent === '' || btn.textContent.indexOf('Preparing') === 0) setLabel('Install in Bun');
  }
  window.__bunStoreRefresh = ensureButton;
  ensureButton();
  var lastHref = location.href;
  setInterval(function () {
    if (location.href !== lastHref) {
      lastHref = location.href;
      setTimeout(ensureButton, 350);
    }
  }, 500);
})();"#
}

// ── Background pages (hidden browsers) ───────────────────────────────────

struct BgEntry {
    window: WindowId,
    ext_id: String,
    browser: Browser,
    /// Background scripts finished loading (`on_load_end`): queued messages
    /// can be dispatched now.
    ready: bool,
}

struct QueuedBgMessage {
    ext_id: String,
    message: serde_json::Value,
    token: String,
}

static BACKGROUNDS: Mutex<Vec<BgEntry>> = Mutex::new(Vec::new());
/// Extension ids whose hidden background browser is being created right now.
static BG_PENDING: Mutex<Vec<String>> = Mutex::new(Vec::new());
/// `runtime.sendMessage` payloads waiting for a lazy background to finish
/// loading its scripts.
static BG_QUEUE: Mutex<Vec<QueuedBgMessage>> = Mutex::new(Vec::new());

fn has_background(ext_id: &str) -> bool {
    with_registry(|items| {
        items
            .iter()
            .any(|e| e.id == ext_id && e.enabled && e.manifest.background.is_some())
    })
    .unwrap_or(false)
}

fn background_is_starting(ext_id: &str) -> bool {
    let loaded = BACKGROUNDS
        .lock()
        .map(|list| list.iter().any(|b| b.ext_id == ext_id))
        .unwrap_or(false);
    if loaded {
        return true;
    }
    BG_PENDING
        .lock()
        .map(|pending| pending.iter().any(|id| id == ext_id))
        .unwrap_or(false)
}

fn take_queued_messages(ext_id: &str) -> Vec<QueuedBgMessage> {
    let Ok(mut queue) = BG_QUEUE.lock() else {
        return Vec::new();
    };
    let mut ready = Vec::new();
    let mut keep = Vec::new();
    for msg in queue.drain(..) {
        if msg.ext_id == ext_id {
            ready.push(msg);
        } else {
            keep.push(msg);
        }
    }
    *queue = keep;
    ready
}

fn dispatch_background_message(browser: &Browser, message: QueuedBgMessage) {
    let js = format!(
        "window.__bunExtDispatchMessage && window.__bunExtDispatchMessage({ext}, {message}, {token});",
        ext = serde_json::to_string(&message.ext_id).unwrap_or_default(),
        message = json_for_js(&message.message),
        token = serde_json::to_string(&message.token).unwrap_or_default()
    );
    eval_in_browser(browser, &js);
}

/// Fails queued `runtime.sendMessage` calls (resolves them as `null`) when a
/// lazy background could not start or was stopped.
fn reject_queued_messages(ext_id: &str) {
    for message in take_queued_messages(ext_id) {
        let callback = PENDING_REPLIES.lock().ok().and_then(|mut list| {
            list.iter()
                .position(|p| {
                    p.token == message.token
                        && p.ext_id == message.ext_id
                        && p.source == ReplySource::Background
                })
                .map(|pos| list.remove(pos).callback)
        });
        if let Some(cb) = callback {
            respond(&cb, &serde_json::Value::Null);
        }
    }
}

/// Starts the hidden background browser for `ext_id` in `window_hint` (or the
/// first window with a native handle). Backgrounds are lazy: they start on
/// the first popup open or the first `runtime.sendMessage`, never eagerly for
/// every installed extension at browser startup.
fn ensure_background(ext_id: &str, window_hint: Option<WindowId>) {
    if !has_background(ext_id) || background_is_starting(ext_id) {
        return;
    }
    let Some(window) = window_hint
        .filter(|w| tabs::window_hwnd(*w) != 0)
        .or_else(|| {
            tabs::window_ids()
                .into_iter()
                .find(|w| tabs::window_hwnd(*w) != 0)
        })
    else {
        return;
    };
    let hwnd = tabs::window_hwnd(window);
    if hwnd == 0 {
        return;
    }
    spawn_background(window, hwnd, ext_id);
}

fn spawn_background(window: WindowId, hwnd: isize, ext_id: &str) {
    if hwnd == 0 || !has_background(ext_id) || background_is_starting(ext_id) {
        return;
    }
    let Some(url) = ext_url(ext_id, &format!("ext-bg/{ext_id}.html")) else {
        return;
    };
    if let Ok(mut pending) = BG_PENDING.lock() {
        if pending.iter().any(|id| id == ext_id) {
            return;
        }
        pending.push(ext_id.to_string());
    } else {
        return;
    }
    let bounds = Rect {
        x: 0,
        y: 0,
        width: 2,
        height: 2,
    };
    let window_info = WindowInfo {
        runtime_style: RuntimeStyle::ALLOY,
        ..Default::default()
    }
    .set_as_child(host::cef_window(hwnd), &bounds);
    let browser_settings = BrowserSettings::default();
    let url = CefString::from(url.as_str());
    let mut client = host::BunClient::new(host::Role::ExtBackground(window, fnv64(ext_id)));
    browser_host_create_browser(
        Some(&window_info),
        Some(&mut client),
        Some(&url),
        Some(&browser_settings),
        None,
        None,
    );
}

pub fn on_background_created(window: WindowId, hash: u64, browser: Browser) {
    let Some((ext_id, enabled)) = with_registry(|items| {
        items
            .iter()
            .find(|e| fnv64(&e.id) == hash)
            .map(|e| (e.id.clone(), e.enabled && e.manifest.background.is_some()))
    })
    .flatten() else {
        host::destroy_browser(&browser);
        return;
    };
    if let Ok(mut pending) = BG_PENDING.lock() {
        pending.retain(|id| id != &ext_id);
    }
    if !enabled {
        // Disabled/removed while the browser was starting.
        host::destroy_browser(&browser);
        return;
    }
    if let Some(h) = browser.host() {
        let child = host::raw_window(h.window_handle());
        window::set_child_visible(child, false);
        h.was_hidden(1);
    }
    if let Ok(mut list) = BACKGROUNDS.lock() {
        list.retain(|b| b.ext_id != ext_id);
        list.push(BgEntry {
            window,
            ext_id,
            browser,
            ready: false,
        });
    }
}

/// Called from `on_load_end` for an extension background browser: its scripts
/// have registered listeners, so flush queued `runtime.sendMessage` payloads.
pub fn on_background_ready(ext_id: &str) {
    let browser = {
        let Ok(mut list) = BACKGROUNDS.lock() else {
            return;
        };
        let Some(entry) = list.iter_mut().find(|b| b.ext_id == ext_id) else {
            return;
        };
        entry.ready = true;
        entry.browser.clone()
    };
    for message in take_queued_messages(ext_id) {
        dispatch_background_message(&browser, message);
    }
}

pub fn on_background_closed(hash: u64, browser_id: i32) {
    let ext_id = ext_id_for_hash(hash);
    let mut removed = false;
    if let Ok(mut list) = BACKGROUNDS.lock() {
        let before = list.len();
        list.retain(|b| {
            !(fnv64(&b.ext_id) == hash && b.browser.identifier() == browser_id)
        });
        removed = list.len() != before;
    }
    if removed {
        if let Some(id) = ext_id {
            // A newer lazy instance may already be starting; only fail queued
            // messages when nothing is left to take over.
            if !background_is_starting(&id) {
                reject_queued_messages(&id);
            }
        }
    }
}

/// True when `browser_id` is one of our hidden background browsers.
pub fn is_background_browser(browser_id: i32) -> bool {
    BACKGROUNDS
        .lock()
        .map(|list| list.iter().any(|b| b.browser.identifier() == browser_id))
        .unwrap_or(false)
}

/// Keeps background browsers hidden if CEF tries to show them on load.
pub fn keep_hidden(browser: &Browser) {
    if let Some(h) = browser.host() {
        let _ = h;
        let child = host::raw_window(h.window_handle());
        window::set_child_visible(child, false);
    }
}

fn take_backgrounds(window: Option<WindowId>) -> Vec<BgEntry> {
    match BACKGROUNDS.lock() {
        Ok(mut list) => {
            let mut keep = Vec::new();
            let mut take = Vec::new();
            for entry in list.drain(..) {
                if window.is_none() || window == Some(entry.window) {
                    take.push(entry);
                } else {
                    keep.push(entry);
                }
            }
            *list = keep;
            take
        }
        Err(_) => Vec::new(),
    }
}

fn stop_backgrounds(window: Option<WindowId>) {
    for entry in take_backgrounds(window) {
        if let Ok(mut pending) = BG_PENDING.lock() {
            pending.retain(|id| id != &entry.ext_id);
        }
        reject_queued_messages(&entry.ext_id);
        host::destroy_browser(&entry.browser);
    }
}

// ── Extension popup window ───────────────────────────────────────────────

struct PopupState {
    window: WindowId,
    ext_id: String,
    hwnd: isize,
    browser: Option<Browser>,
    browser_hwnd: isize,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
}

static POPUP: Mutex<Option<PopupState>> = Mutex::new(None);

pub fn open_popup(window: WindowId, ext_id: &str, anchor: Option<MenuAnchor>) -> Result<(), String> {
    close_popup();
    let owner = tabs::window_hwnd(window);
    if owner == 0 {
        return Err("no window".into());
    }
    let popup_path = with_registry(|items| {
        let entry = items.iter().find(|e| e.id == ext_id && e.enabled)?;
        entry.manifest.action.as_ref().and_then(|a| a.popup.clone())
    })
    .flatten()
    .ok_or("extension has no popup")?;
    let url = ext_url(ext_id, &format!("ext-page/{popup_path}"))
        .ok_or("extension server not running")?;
    // Popup open is an explicit extension activation: start its lazy
    // background too (if it has one) so messaging works immediately.
    ensure_background(ext_id, Some(window));
    let scale = window::dpi_scale(owner);
    let px = |v: i32| (v as f32 * scale).round() as i32;
    let width = px(POPUP_WIDTH_CSS).max(120);
    let height = px(POPUP_HEIGHT_CSS).max(80);
    let (mx, my, mw, _mh) = window::window_rect(owner);
    let (wx, wy, ww, wh) = window::work_area(owner);
    let gap = px(6);
    let (mut x, mut y) = if let Some(a) = anchor {
        (
            mx + px(a.x) + px(a.width) - width,
            my + px(a.y) + px(a.height) + gap,
        )
    } else {
        (mx + mw - width - px(16), my + px(60))
    };
    x = x.clamp(wx + gap, (wx + ww - width - gap).max(wx + gap));
    if y + height > wy + wh - gap {
        y = (wy + wh - height - gap).max(wy + gap);
    }
    let hwnd = window::create_ext_popup_window(x, y, width, height, owner, scale)?;
    {
        let mut guard = POPUP.lock().map_err(|_| "popup state poisoned")?;
        *guard = Some(PopupState {
            window,
            ext_id: ext_id.to_string(),
            hwnd,
            browser: None,
            browser_hwnd: 0,
            x,
            y,
            width,
            height,
        });
    }
    let bounds = Rect {
        x: 0,
        y: 0,
        width,
        height,
    };
    let window_info = WindowInfo {
        runtime_style: RuntimeStyle::ALLOY,
        ..Default::default()
    }
    .set_as_child(host::cef_window(hwnd), &bounds);
    let browser_settings = BrowserSettings::default();
    let url = CefString::from(url.as_str());
    let mut client = host::BunClient::new(host::Role::ExtPopup(window, fnv64(ext_id)));
    browser_host_create_browser(
        Some(&window_info),
        Some(&mut client),
        Some(&url),
        Some(&browser_settings),
        None,
        None,
    );
    window::show_ext_popup_window(hwnd);
    Ok(())
}

pub fn on_popup_created(window: WindowId, hash: u64, browser: Browser) {
    let mut guard = POPUP.lock().unwrap_or_else(|p| p.into_inner());
    let Some(state) = guard.as_mut() else {
        if let Some(h) = browser.host() {
            window::destroy_child(host::raw_window(h.window_handle()));
        }
        return;
    };
    let matches = state.window == window && fnv64(&state.ext_id) == hash;
    if matches {
        state.browser_hwnd = browser
            .host()
            .map(|h| host::raw_window(h.window_handle()))
            .unwrap_or(0);
        state.browser = Some(browser.clone());
        if let Some(h) = browser.host() {
            h.was_hidden(0);
            h.set_focus(1);
        }
    } else if let Some(h) = browser.host() {
        window::destroy_child(host::raw_window(h.window_handle()));
    }
}

pub fn on_popup_browser_closed(window: WindowId, hash: u64) {
    if let Ok(mut guard) = POPUP.lock() {
        if let Some(state) = guard.as_mut() {
            if state.window == window && fnv64(&state.ext_id) == hash {
                state.browser = None;
                state.browser_hwnd = 0;
            }
        }
    }
}

pub fn close_popup() {
    let state = match POPUP.lock() {
        Ok(mut guard) => guard.take(),
        Err(_) => None,
    };
    let Some(state) = state else {
        return;
    };
    if state.browser_hwnd != 0 {
        window::destroy_child(state.browser_hwnd);
    }
    if state.hwnd != 0 {
        window::destroy_ext_popup_window(state.hwnd);
    }
}

pub fn close_popup_by_hwnd(hwnd: isize) {
    let matches = POPUP
        .lock()
        .map(|g| g.as_ref().map(|s| s.hwnd == hwnd).unwrap_or(false))
        .unwrap_or(false);
    if matches {
        close_popup();
    }
}

pub fn resize_popup(width_css: i32, height_css: i32) {
    let (hwnd, x, y, width, height, browser_hwnd, scale) = {
        let Ok(mut guard) = POPUP.lock() else {
            return;
        };
        let Some(state) = guard.as_mut() else {
            return;
        };
        let owner = tabs::window_hwnd(state.window);
        let scale = window::dpi_scale(owner);
        let px = |v: i32| (v as f32 * scale).round() as i32;
        let width = px(width_css.clamp(120, 900));
        let height = px(height_css.clamp(60, 760));
        if state.width == width && state.height == height {
            return;
        }
        state.width = width;
        state.height = height;
        if owner != 0 {
            let (_wx, wy, _ww, wh) = window::work_area(owner);
            let gap = px(6);
            if state.y + height > wy + wh - gap {
                state.y = (wy + wh - height - gap).max(wy + gap);
            }
        }
        (
            state.hwnd,
            state.x,
            state.y,
            width,
            height,
            state.browser_hwnd,
            scale,
        )
    };
    window::resize_ext_popup_window(hwnd, x, y, width, height, scale);
    if browser_hwnd != 0 {
        window::move_child(
            browser_hwnd,
            &bun_shell::Rect {
                x: 0,
                y: 0,
                w: width,
                h: height,
            },
        );
    }
}

/// Destroys hidden background browsers of one extension (before its files
/// are replaced or it is disabled).
fn stop_backgrounds_for(ext_id: &str) {
    if let Ok(mut pending) = BG_PENDING.lock() {
        pending.retain(|id| id != ext_id);
    }
    reject_queued_messages(ext_id);
    let removed: Vec<BgEntry> = BACKGROUNDS
        .lock()
        .map(|mut list| {
            let mut keep = Vec::new();
            let mut take = Vec::new();
            for entry in list.drain(..) {
                if entry.ext_id == ext_id {
                    take.push(entry);
                } else {
                    keep.push(entry);
                }
            }
            *list = keep;
            take
        })
        .unwrap_or_default();
    for entry in removed {
        host::destroy_browser(&entry.browser);
    }
}

wrap_task! {
    struct RehostBackgroundsTask {
        window: WindowId,
        ext_ids: Vec<String>,
    }

    impl Task {
        fn execute(&self) {
            let hwnd = tabs::window_hwnd(self.window);
            if hwnd == 0 {
                return;
            }
            for ext_id in &self.ext_ids {
                spawn_background(self.window, hwnd, ext_id);
            }
        }
    }
}

/// Closes the popup and stops background browsers when a window closes. If
/// other windows remain, backgrounds that were actually running are re-hosted
/// in the next window after the old native children finish closing. Lazy,
/// never-started backgrounds stay stopped.
pub fn on_window_closing(window: WindowId) {
    let popup_here = POPUP
        .lock()
        .map(|g| g.as_ref().map(|s| s.window == window).unwrap_or(false))
        .unwrap_or(false);
    if popup_here {
        close_popup();
    }
    let running: Vec<String> = take_backgrounds(Some(window))
        .into_iter()
        .map(|entry| {
            host::destroy_browser(&entry.browser);
            entry.ext_id
        })
        .collect();
    if running.is_empty() {
        return;
    }
    if let Some(other) = tabs::window_ids().into_iter().find(|w| *w != window) {
        let mut task = RehostBackgroundsTask::new(other, running);
        post_delayed_task(ThreadId::UI, Some(&mut task), 120);
    }
}

/// Closes the popup and stops every background browser (application exit).
pub fn on_all_windows_closing() {
    close_popup();
    stop_backgrounds(None);
}

// ── RPC (popup / background / content scripts -> browser process) ───────

#[derive(Clone, Debug, PartialEq, Eq)]
enum ReplySource {
    Background,
    Content(i32),
}

struct PendingReply {
    token: String,
    ext_id: String,
    source: ReplySource,
    at: Instant,
    callback: Arc<Mutex<dyn BrowserSideCallback>>,
}

static PENDING_REPLIES: Mutex<Vec<PendingReply>> = Mutex::new(Vec::new());

fn respond(callback: &Arc<Mutex<dyn BrowserSideCallback>>, value: &serde_json::Value) {
    let text = serde_json::to_string(value).unwrap_or_else(|_| "null".to_string());
    let guard = callback
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    guard.success_str(&text);
}

/// Denies an `extRpc` request (unknown extension, unauthorized caller, or a
/// missing permission). The shim treats a failure like a `null` result.
fn respond_denied(callback: &Arc<Mutex<dyn BrowserSideCallback>>) {
    let guard = callback
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    guard.failure(-1, "denied");
}

/// Checks whether the caller is allowed to use `ext_id`'s RPC surface.
///
/// * Popup/background browsers may only act for their own extension, only
///   from the main frame, and only while showing that extension's own page
///   on the extension origin.
/// * Content browsers need a per-document capability token created when the
///   content script was injected (kept in a closure, never on `window`).
fn content_cap_matches(browser_id: i32, frame_url: &str, ext_id: &str, cap: &str) -> bool {
    if cap.is_empty() {
        return false;
    }
    let Ok(guard) = CONTENT_CAPS.lock() else {
        return false;
    };
    let Some(entry) = guard.iter().find(|entry| entry.browser_id == browser_id) else {
        return false;
    };
    if entry.page_url != frame_url {
        return false;
    }
    entry
        .caps
        .iter()
        .any(|c| c.ext_id == ext_id && c.cap == cap)
}

fn authorize_rpc(
    browser_id: i32,
    frame: Option<&Frame>,
    ext_id: &str,
    cap: &str,
) -> Option<bool> {
    // Returns Some(is_popup) for extension surfaces, Some(false) for an
    // authorized content script, None when rejected.
    let main = frame.map(|f| f.is_main() != 0).unwrap_or(false);
    if let Some((role_ext, is_popup)) = host::ext_browser_info(browser_id) {
        let frame_url = frame
            .map(|f| CefString::from(&f.url()).to_string())
            .unwrap_or_default();
        if main && role_ext == ext_id && is_ext_page_url_for(&frame_url, &role_ext) {
            return Some(is_popup);
        }
        return None;
    }
    if !host::is_content_browser(browser_id) || !main {
        return None;
    }
    let frame_url = frame.map(|f| CefString::from(&f.url()).to_string())?;
    if content_cap_matches(browser_id, &frame_url, ext_id, cap) {
        Some(false)
    } else {
        None
    }
}

fn content_cap_for(browser_id: i32, ext_id: &str) -> Option<ContentCap> {
    CONTENT_CAPS.lock().ok().and_then(|guard| {
        guard
            .iter()
            .find(|entry| entry.browser_id == browser_id)
            .and_then(|entry| entry.caps.iter().find(|cap| cap.ext_id == ext_id).cloned())
    })
}

fn has_permission(ext_id: &str, permission: &str) -> bool {
    with_registry(|items| {
        items
            .iter()
            .find(|e| e.id == ext_id && e.enabled)
            .map(|e| {
                e.manifest
                    .permissions
                    .iter()
                    .any(|p| p.eq_ignore_ascii_case(permission))
            })
            .unwrap_or(false)
    })
    .unwrap_or(false)
}

fn prune_pending_replies(pending: &mut Vec<PendingReply>) {
    pending.retain(|entry| entry.at.elapsed().as_secs() < REPLY_TTL_SECS);
}

fn storage_path(ext_id: &str) -> PathBuf {
    storage_dir().join(format!("{ext_id}.json"))
}

/// In-memory mirror of extension storage. `storage.get`/`set`/`remove` RPCs
/// run on the UI thread and previously re-read `ext-storage/<id>.json` for
/// every call; the cache avoids that disk traffic while `save_storage` still
/// persists atomically to disk on every mutation.
static STORAGE_CACHE: Mutex<Option<HashMap<String, serde_json::Value>>> = Mutex::new(None);

fn normalize_storage(mut value: serde_json::Value) -> serde_json::Value {
    if !value.is_object() {
        value = serde_json::json!({});
    }
    for area in ["local", "sync", "session"] {
        if !value.get(area).map(|v| v.is_object()).unwrap_or(false) {
            value[area] = serde_json::json!({});
        }
    }
    value
}

fn cached_storage(ext_id: &str) -> Option<serde_json::Value> {
    STORAGE_CACHE
        .lock()
        .ok()
        .and_then(|guard| guard.as_ref().and_then(|map| map.get(ext_id).cloned()))
}

fn cache_storage(ext_id: &str, value: serde_json::Value) {
    if let Ok(mut guard) = STORAGE_CACHE.lock() {
        guard
            .get_or_insert_with(HashMap::new)
            .insert(ext_id.to_string(), value);
    }
}

fn forget_cached_storage(ext_id: &str) {
    if let Ok(mut guard) = STORAGE_CACHE.lock() {
        if let Some(map) = guard.as_mut() {
            map.remove(ext_id);
        }
    }
}

fn load_storage(ext_id: &str) -> serde_json::Value {
    if let Some(value) = cached_storage(ext_id) {
        return value;
    }
    let path = storage_path(ext_id);
    let text = match std::fs::metadata(&path) {
        Ok(meta) if meta.len() <= MAX_STORAGE_BYTES as u64 => {
            std::fs::read_to_string(&path).unwrap_or_default()
        }
        _ => String::new(),
    };
    let value = normalize_storage(
        serde_json::from_str(&text).unwrap_or_else(|_| serde_json::json!({})),
    );
    cache_storage(ext_id, value.clone());
    value
}

fn save_storage(ext_id: &str, value: &serde_json::Value) {
    let Ok(json) = serde_json::to_vec(value) else {
        return;
    };
    if json.len() > MAX_STORAGE_BYTES {
        return;
    }
    cache_storage(ext_id, value.clone());
    let path = storage_path(ext_id);
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let tmp = path.with_extension("json.tmp");
    if std::fs::write(&tmp, &json).is_ok() {
        if std::fs::rename(&tmp, &path).is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
    }
}

fn area_name(params: &serde_json::Value) -> String {
    match params.get("area").and_then(|v| v.as_str()) {
        Some("sync") => "sync".to_string(),
        Some("session") => "session".to_string(),
        _ => "local".to_string(),
    }
}

fn eval_in_browser(browser: &Browser, js: &str) {
    if let Some(frame) = browser.main_frame() {
        let code = CefString::from(js);
        frame.execute_java_script(Some(&code), None, 0);
    }
}

/// Handles one `extRpc` query (already parsed) on the UI thread.
pub fn handle_rpc(
    browser: Browser,
    frame: Option<Frame>,
    value: serde_json::Value,
    callback: Arc<Mutex<dyn BrowserSideCallback>>,
) {
    let browser_id = browser.identifier();
    let ext_id = value
        .get("ext")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let method = value
        .get("method")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let params = value
        .get("params")
        .cloned()
        .unwrap_or_else(|| serde_json::json!({}));
    let cap = value
        .get("cap")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let known = with_registry(|items| items.iter().any(|e| e.id == ext_id && e.enabled)).unwrap_or(false);
    if !valid_ext_id(&ext_id) || !known {
        respond_denied(&callback);
        return;
    }
    if authorize_rpc(browser_id, frame.as_ref(), &ext_id, cap).is_none() {
        host::host_log("extRpc rejected: unauthorized caller");
        respond_denied(&callback);
        return;
    }
    if method.starts_with("storage.") && !has_permission(&ext_id, "storage") {
        respond_denied(&callback);
        return;
    }
    match method.as_str() {
        "storage.get" => {
            let area = area_name(&params);
            let storage = load_storage(&ext_id);
            let store = storage.get(&area).cloned().unwrap_or_else(|| serde_json::json!({}));
            let result = match params.get("keys") {
                None | Some(serde_json::Value::Null) => store,
                Some(serde_json::Value::String(key)) => {
                    let mut obj = serde_json::Map::new();
                    if let Some(v) = store.get(key.as_str()) {
                        obj.insert(key.clone(), v.clone());
                    }
                    serde_json::Value::Object(obj)
                }
                Some(serde_json::Value::Array(keys)) => {
                    let mut obj = serde_json::Map::new();
                    for key in keys {
                        if let Some(k) = key.as_str() {
                            if let Some(v) = store.get(k) {
                                obj.insert(k.to_string(), v.clone());
                            }
                        }
                    }
                    serde_json::Value::Object(obj)
                }
                Some(serde_json::Value::Object(defaults)) => {
                    let mut obj = serde_json::Map::new();
                    for (key, default) in defaults {
                        if let Some(v) = store.get(key) {
                            obj.insert(key.clone(), v.clone());
                        } else {
                            obj.insert(key.clone(), default.clone());
                        }
                    }
                    serde_json::Value::Object(obj)
                }
                _ => serde_json::json!({}),
            };
            respond(&callback, &result);
        }
        "storage.set" => {
            let area = area_name(&params);
            let mut storage = load_storage(&ext_id);
            let items = params.get("items").cloned().unwrap_or_else(|| serde_json::json!({}));
            if let (Some(dst), Some(src)) = (
                storage.get_mut(&area).and_then(|v| v.as_object_mut()),
                items.as_object(),
            ) {
                for (key, val) in src {
                    dst.insert(key.clone(), val.clone());
                }
            }
            save_storage(&ext_id, &storage);
            respond(&callback, &serde_json::Value::Null);
        }
        "storage.remove" => {
            let area = area_name(&params);
            let mut storage = load_storage(&ext_id);
            if let Some(dst) = storage.get_mut(&area).and_then(|v| v.as_object_mut()) {
                match params.get("keys") {
                    Some(serde_json::Value::String(key)) => {
                        dst.remove(key.as_str());
                    }
                    Some(serde_json::Value::Array(keys)) => {
                        for key in keys {
                            if let Some(k) = key.as_str() {
                                dst.remove(k);
                            }
                        }
                    }
                    _ => {}
                }
            }
            save_storage(&ext_id, &storage);
            respond(&callback, &serde_json::Value::Null);
        }
        "storage.clear" => {
            let area = area_name(&params);
            let mut storage = load_storage(&ext_id);
            storage[area] = serde_json::json!({});
            save_storage(&ext_id, &storage);
            respond(&callback, &serde_json::Value::Null);
        }
        "runtime.sendMessage" => {
            if !has_background(&ext_id) {
                respond(&callback, &serde_json::Value::Null);
                return;
            }
            let token = ui_server::random_hex(16);
            if let Ok(mut pending) = PENDING_REPLIES.lock() {
                prune_pending_replies(&mut pending);
                pending.push(PendingReply {
                    token: token.clone(),
                    ext_id: ext_id.clone(),
                    source: ReplySource::Background,
                    at: Instant::now(),
                    callback,
                });
            } else {
                return;
            }
            let message = params.get("message").cloned().unwrap_or(serde_json::Value::Null);
            // Lazy start: spawn the hidden background only when it's needed.
            let window_hint = host::window_of_browser(browser_id);
            ensure_background(&ext_id, window_hint);
            let ready = BACKGROUNDS.lock().ok().and_then(|list| {
                list.iter()
                    .find(|b| b.ext_id == ext_id && b.ready)
                    .map(|b| b.browser.clone())
            });
            if let Some(bg) = ready {
                dispatch_background_message(
                    &bg,
                    QueuedBgMessage {
                        ext_id: ext_id.clone(),
                        message,
                        token,
                    },
                );
            } else if background_is_starting(&ext_id) {
                // Still loading (or starting): queue until `on_background_ready`.
                let queued = BG_QUEUE.lock().map(|mut queue| {
                    queue.push(QueuedBgMessage {
                        ext_id: ext_id.clone(),
                        message,
                        token: token.clone(),
                    });
                });
                if queued.is_err() {
                    let cb = PENDING_REPLIES.lock().ok().and_then(|mut list| {
                        list.iter()
                            .position(|p| p.token == token && p.ext_id == ext_id)
                            .map(|pos| list.remove(pos).callback)
                    });
                    if let Some(cb) = cb {
                        respond(&cb, &serde_json::Value::Null);
                    }
                }
            } else {
                let cb = PENDING_REPLIES.lock().ok().and_then(|mut list| {
                    list.iter()
                        .position(|p| p.token == token && p.ext_id == ext_id)
                        .map(|pos| list.remove(pos).callback)
                });
                if let Some(cb) = cb {
                    respond(&cb, &serde_json::Value::Null);
                }
            }
        }
        "runtime.reply" | "runtime.replyContent" => {
            let expected_source = if method == "runtime.reply" {
                match host::ext_browser_info(browser_id) {
                    Some((role_ext, false)) if role_ext == ext_id => ReplySource::Background,
                    _ => {
                        respond(&callback, &serde_json::Value::Null);
                        return;
                    }
                }
            } else {
                if !host::is_content_browser(browser_id) {
                    respond(&callback, &serde_json::Value::Null);
                    return;
                }
                ReplySource::Content(browser_id)
            };
            let token = params
                .get("token")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let reply_cb = PENDING_REPLIES.lock().ok().and_then(|mut list| {
                prune_pending_replies(&mut list);
                list.iter()
                    .position(|p| {
                        p.token == token
                            && p.ext_id == ext_id
                            && p.source == expected_source
                    })
                    .map(|pos| list.remove(pos).callback)
            });
            if let Some(cb) = reply_cb {
                let value = params.get("value").cloned().unwrap_or(serde_json::Value::Null);
                respond(&cb, &value);
            }
            respond(&callback, &serde_json::Value::Null);
        }
        "tabs.query" => {
            let window = host::window_of_browser(browser_id);
            let active_only = params
                .get("query")
                .and_then(|q| q.get("active"))
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let can_see_urls = has_permission(&ext_id, "tabs");
            let mut tabs_json = Vec::new();
            if let Some(window) = window {
                for (id, url, title, active) in tabs::extension_tabs_snapshot(window) {
                    if active_only && !active {
                        continue;
                    }
                    if can_see_urls {
                        tabs_json.push(serde_json::json!({
                            "id": id,
                            "url": url,
                            "title": title,
                            "active": active,
                            "windowId": window
                        }));
                    } else {
                        tabs_json.push(serde_json::json!({
                            "id": id,
                            "active": active,
                            "windowId": window
                        }));
                    }
                }
            }
            respond(&callback, &serde_json::Value::Array(tabs_json));
        }
        "tabs.sendMessage" => {
            if !has_permission(&ext_id, "tabs") {
                respond(&callback, &serde_json::Value::Null);
                return;
            }
            let tab_id = params.get("tabId").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
            let Some(content) = tabs::extension_content_browser(tab_id) else {
                respond(&callback, &serde_json::Value::Null);
                return;
            };
            let target_browser_id = content.identifier();
            let Some(target_cap) = content_cap_for(target_browser_id, &ext_id) else {
                respond(&callback, &serde_json::Value::Null);
                return;
            };
            let token = ui_server::random_hex(16);
            if let Ok(mut pending) = PENDING_REPLIES.lock() {
                prune_pending_replies(&mut pending);
                pending.push(PendingReply {
                    token: token.clone(),
                    ext_id: ext_id.clone(),
                    source: ReplySource::Content(target_browser_id),
                    at: Instant::now(),
                    callback,
                });
            }
            let message = params.get("message").cloned().unwrap_or(serde_json::Value::Null);
            let js = format!(
                "(function(){{var f=window[{key}];if(typeof f==='function')f({secret},{message},{token});}})();",
                key = serde_json::to_string(&target_cap.recv_key).unwrap_or_default(),
                secret = serde_json::to_string(&target_cap.recv_secret).unwrap_or_default(),
                message = json_for_js(&message),
                token = serde_json::to_string(&token).unwrap_or_default()
            );
            eval_in_browser(&content, &js);
        }
        "tabs.create" => {
            let window = host::window_of_browser(browser_id).unwrap_or_else(tabs::active_window);
            let url = params.get("url").and_then(|v| v.as_str()).map(str::to_string);
            let tab = tabs::extension_new_tab(window, url.as_deref());
            let response = match tab {
                Some((id, url)) => serde_json::json!({ "id": id, "url": url, "active": true }),
                None => serde_json::Value::Null,
            };
            respond(&callback, &response);
        }
        "popup.resize" => {
            if !host::is_ext_popup_browser(browser.identifier()) {
                respond(&callback, &serde_json::Value::Null);
                return;
            }
            let width = params.get("width").and_then(|v| v.as_i64()).unwrap_or(360) as i32;
            let height = params.get("height").and_then(|v| v.as_i64()).unwrap_or(480) as i32;
            resize_popup(width, height);
            respond(&callback, &serde_json::Value::Null);
        }
        "action.setBadgeText" => {
            let text = params
                .get("text")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            with_registry(|items| {
                if let Some(entry) = items.iter_mut().find(|e| e.id == ext_id) {
                    entry.badge = text;
                }
            });
            emit_extensions();
            respond(&callback, &serde_json::Value::Null);
        }
        _ => respond(&callback, &serde_json::Value::Null),
    }
}

// ── Store install & local installs ───────────────────────────────────────

#[derive(Clone)]
struct PreparedInstall {
    id: String,
    name: String,
    version: String,
    description: String,
    icon: Option<String>,
    permissions: Vec<String>,
    hosts: Vec<String>,
    temp_dir: PathBuf,
    source: String,
}

static PENDING_INSTALL: Mutex<Option<PreparedInstall>> = Mutex::new(None);

fn temp_install_dir(id: &str) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    extensions_dir().join(format!(".tmp-{id}-{}-{n}", std::process::id()))
}

fn prepare_from_dir(
    id: &str,
    source_dir: &Path,
    source: &str,
) -> Result<PreparedInstall, String> {
    let manifest = parse_manifest(source_dir)?;
    // Validate that the icon exists inside the folder before advertising it.
    let temp_dir = temp_install_dir(id);
    if temp_dir.exists() {
        let _ = std::fs::remove_dir_all(&temp_dir);
    }
    copy_dir(source_dir, &temp_dir)?;
    let entry = ExtEntry {
        id: id.to_string(),
        dir: temp_dir.clone(),
        enabled: true,
        source: source.to_string(),
        installed_at: now_unix(),
        manifest: manifest.clone(),
        badge: String::new(),
        errors: Vec::new(),
    };
    let icon = icon_data_url(&entry);
    let permissions = manifest.permissions.clone();
    let hosts = manifest.host_permissions.clone();
    Ok(PreparedInstall {
        id: id.to_string(),
        name: manifest.name,
        version: manifest.version,
        description: manifest.description,
        icon,
        permissions,
        hosts,
        temp_dir,
        source: source.to_string(),
    })
}

fn prepare_from_crx(bytes: &[u8], expected_id: Option<&str>, source: &str) -> Result<PreparedInstall, String> {
    let crx = parse_crx(bytes, expected_id)?;
    let temp_raw = temp_install_dir(&crx.id);
    if temp_raw.exists() {
        let _ = std::fs::remove_dir_all(&temp_raw);
    }
    std::fs::create_dir_all(&temp_raw).map_err(|e| format!("create temp dir: {e}"))?;
    if let Err(err) = extract_zip(&crx.zip, &temp_raw) {
        let _ = std::fs::remove_dir_all(&temp_raw);
        return Err(err);
    }
    match prepare_from_dir(&crx.id, &temp_raw, source) {
        Ok(prepared) => {
            let _ = std::fs::remove_dir_all(&temp_raw);
            Ok(prepared)
        }
        Err(err) => {
            let _ = std::fs::remove_dir_all(&temp_raw);
            Err(err)
        }
    }
}

fn prompt_from(prepared: &PreparedInstall) -> ExtensionInstallPrompt {
    ExtensionInstallPrompt {
        id: prepared.id.clone(),
        name: prepared.name.clone(),
        version: prepared.version.clone(),
        description: prepared.description.clone(),
        icon: prepared.icon.clone(),
        permissions: prepared.permissions.clone(),
        hosts: prepared.hosts.clone(),
    }
}

fn show_prompt(window: WindowId) {
    let prompt = PENDING_INSTALL
        .lock()
        .ok()
        .and_then(|g| g.as_ref().map(prompt_from));
    if let Some(prompt) = prompt {
        bridge::push_event(window, ShellEvent::ExtensionInstallPrompt { prompt });
    }
}

/// Downloads a CRX from Google's official update service, unpacks it into a
/// temporary folder and sends an install prompt to the window's UI. The cefQuery
/// callback of the store helper receives `"prompt"` or `"error:..."`.
pub fn install_from_store(
    window: WindowId,
    ext_id: String,
    callback: Arc<Mutex<dyn BrowserSideCallback>>,
) {
    if !valid_ext_id(&ext_id) {
        respond_raw(&callback, "error:bad extension id");
        return;
    }
    if PENDING_INSTALL
        .lock()
        .ok()
        .and_then(|g| g.as_ref().map(|p| p.id == ext_id))
        .unwrap_or(false)
    {
        show_prompt(window);
        respond_raw(&callback, "prompt");
        return;
    }
    let thread_callback = Arc::clone(&callback);
    let spawn = std::thread::Builder::new()
        .name("bun-ext-download".to_string())
        .spawn(move || {
            let url = format!(
                "https://clients2.google.com/service/update2/crx?response=redirect&prodversion=156.0.0.0&acceptformat=crx2,crx3&x=id%3D{ext_id}%26uc"
            );
            let allowed = |target: &str| {
                target.starts_with("https://")
                    && bun_core::url::host_of(target)
                        .map(|host| !super::library::host_is_local_or_private(&host))
                        .unwrap_or(false)
            };
            let result = match super::http::get_checked(&url, MAX_EXTENSION_BYTES, allowed) {
                Ok(bytes) => prepare_from_crx(&bytes, Some(&ext_id), "store"),
                Err(err) => Err(format!("download failed: {err}")),
            };
            let mut task = StorePreparedTask::new(window, thread_callback, ext_id, result);
            post_task(ThreadId::UI, Some(&mut task));
        });
    if let Err(err) = spawn {
        respond_raw(&callback, &format!("error:{err}"));
    }
}

fn respond_raw(callback: &Arc<Mutex<dyn BrowserSideCallback>>, text: &str) {
    let guard = callback
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    guard.success_str(text);
}

wrap_task! {
    struct StorePreparedTask {
        window: WindowId,
        callback: Arc<Mutex<dyn BrowserSideCallback>>,
        ext_id: String,
        result: Result<PreparedInstall, String>,
    }

    impl Task {
        fn execute(&self) {
            match &self.result {
                Ok(prepared) => {
                    if prepared.id != self.ext_id {
                        let _ = std::fs::remove_dir_all(&prepared.temp_dir);
                        respond_raw(&self.callback, "error:CRX id mismatch");
                        return;
                    }
                    if let Ok(mut guard) = PENDING_INSTALL.lock() {
                        if let Some(old) = guard.take() {
                            let _ = std::fs::remove_dir_all(&old.temp_dir);
                        }
                        *guard = Some(PreparedInstall {
                            id: prepared.id.clone(),
                            name: prepared.name.clone(),
                            version: prepared.version.clone(),
                            description: prepared.description.clone(),
                            icon: prepared.icon.clone(),
                            permissions: prepared.permissions.clone(),
                            hosts: prepared.hosts.clone(),
                            temp_dir: prepared.temp_dir.clone(),
                            source: prepared.source.clone(),
                        });
                    }
                    show_prompt(self.window);
                    respond_raw(&self.callback, "prompt");
                }
                Err(err) => {
                    host::host_log(&format!("extension install failed: {err}"));
                    respond_raw(&self.callback, &format!("error:{}", err.replace('\n', " ")));
                }
            }
        }
    }
}

/// Installs the prepared extension after the user confirmed the prompt.
pub fn confirm_install(window: WindowId, ext_id: &str) -> Result<(), String> {
    let prepared = PENDING_INSTALL
        .lock()
        .ok()
        .and_then(|mut g| {
            if g.as_ref().map(|p| p.id == ext_id).unwrap_or(false) {
                g.take()
            } else {
                None
            }
        })
        .ok_or("no pending installation")?;
    let dest = extensions_dir().join(&prepared.id);
    if let Some(parent) = dest.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if dest.exists() {
        let _ = std::fs::remove_dir_all(&dest);
    }
    if let Err(err) = std::fs::rename(&prepared.temp_dir, &dest) {
        // Cross-device fallback: copy then remove.
        copy_dir(&prepared.temp_dir, &dest).map_err(|e| format!("install failed: {err} ({e})"))?;
        let _ = std::fs::remove_dir_all(&prepared.temp_dir);
    }
    install_registered(dest, &prepared.id, &prepared.source)?;
    // Backgrounds are lazy: drop any old instance; the new extension's
    // background starts on its first popup open / message.
    stop_backgrounds_for(&prepared.id);
    emit_extensions();
    let _ = window;
    Ok(())
}

fn install_registered(dir: PathBuf, id: &str, source: &str) -> Result<(), String> {
    let manifest = parse_manifest(&dir)?;
    with_registry(|items| {
        items.retain(|e| e.id != id);
        items.push(ExtEntry {
            id: id.to_string(),
            dir: dir.clone(),
            enabled: true,
            source: source.to_string(),
            installed_at: now_unix(),
            manifest,
            badge: String::new(),
            errors: Vec::new(),
        });
        save_state(items);
    })
    .ok_or("registry unavailable".to_string())?;
    Ok(())
}

pub fn cancel_install(ext_id: &str) {
    let removed = PENDING_INSTALL.lock().ok().and_then(|mut g| {
        if g.as_ref().map(|p| p.id == ext_id).unwrap_or(false) {
            g.take()
        } else {
            None
        }
    });
    if let Some(prepared) = removed {
        let _ = std::fs::remove_dir_all(&prepared.temp_dir);
    }
}

/// Loads an unpacked extension folder (native folder picker).
pub fn load_unpacked_dialog(window: WindowId) {
    let owner = tabs::window_hwnd(window);
    let Some(folder) = window::open_folder_dialog(owner, "Load unpacked extension") else {
        return;
    };
    load_unpacked_folder(window, &folder);
}

fn push_error_prompt(window: WindowId, message: String) {
    bridge::push_event(
        window,
        ShellEvent::ExtensionInstallPrompt {
            prompt: ExtensionInstallPrompt {
                id: String::new(),
                name: "Cannot load extension".into(),
                version: String::new(),
                description: message,
                icon: None,
                permissions: Vec::new(),
                hosts: Vec::new(),
            },
        },
    );
}

pub fn load_unpacked_folder(window: WindowId, folder: &Path) {
    let manifest = match parse_manifest(folder) {
        Ok(manifest) => manifest,
        Err(err) => {
            host::host_log(&format!("unpacked extension rejected: {err}"));
            push_error_prompt(window, err);
            return;
        }
    };
    // Chrome id from the manifest `key` when present, else a stable id from
    // the canonical folder path.
    let id = std::fs::read_to_string(folder.join("manifest.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .and_then(|v| v.get("key").and_then(|k| k.as_str()).map(str::to_string))
        .and_then(|key| base64_decode(&key))
        .map(|bytes| extension_id_from_pubkey(&bytes))
        .unwrap_or_else(|| {
            let canon = std::fs::canonicalize(folder)
                .unwrap_or_else(|_| folder.to_path_buf())
                .to_string_lossy()
                .to_ascii_lowercase();
            internal_id(&format!("unpacked:{canon}:{}", manifest.name))
        });
    let existing_source = with_registry(|items| {
        items
            .iter()
            .find(|entry| entry.id == id)
            .map(|entry| entry.source.clone())
    })
    .flatten();
    if let Some(source) = existing_source {
        if source != "unpacked" {
            push_error_prompt(
                window,
                "An extension with this ID is already installed from the Web Store or a file. Remove it first."
                    .to_string(),
            );
            return;
        }
    }
    let dest = extensions_dir().join(&id);
    if let Some(parent) = dest.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if dest.exists() {
        // Already installed from this folder (e.g. reload): update in place.
        if std::fs::canonicalize(&dest).ok() == std::fs::canonicalize(folder).ok() {
            if let Err(err) = install_registered(dest.clone(), &id, "unpacked") {
                host::host_log(&format!("unpacked reload failed: {err}"));
            }
            emit_extensions();
            return;
        }
        let _ = std::fs::remove_dir_all(&dest);
    }
    let temp = temp_install_dir(&id);
    let copied = copy_dir(folder, &temp).and_then(|_| {
        std::fs::rename(&temp, &dest).map_err(|e| {
            let _ = std::fs::remove_dir_all(&temp);
            format!("install failed: {e}")
        })
    });
    match copied.and_then(|_| install_registered(dest.clone(), &id, "unpacked")) {
        Ok(()) => {
            host::host_log(&format!("unpacked extension installed: {} ({id})", manifest.name));
            stop_backgrounds_for(&id);
            emit_extensions();
        }
        Err(err) => {
            host::host_log(&format!("unpacked install failed: {err}"));
            push_error_prompt(window, err);
        }
    }
}

/// Installs a local `.crx` / `.zip` extension file (native Open dialog),
/// asking for confirmation through the same prompt as store installs.
pub fn install_from_file_dialog(window: WindowId) {
    let owner = tabs::window_hwnd(window);
    let Some(path) = window::open_file_dialog(
        owner,
        "Install extension",
        "Extension archive",
        "*.crx;*.zip",
    ) else {
        return;
    };
    install_from_file(window, &path);
}

pub fn install_from_file(window: WindowId, path: &Path) {
    match std::fs::metadata(path) {
        Ok(meta) if meta.len() > MAX_EXTENSION_BYTES as u64 => {
            host::host_log("extension file too large");
            push_error_prompt(window, "The extension file is too large (limit 64 MB).".into());
            return;
        }
        Ok(_) => {}
        Err(err) => {
            host::host_log(&format!("extension file stat failed: {err}"));
            push_error_prompt(window, format!("Cannot read the file: {err}"));
            return;
        }
    }
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(err) => {
            host::host_log(&format!("extension file read failed: {err}"));
            push_error_prompt(window, format!("Cannot read the file: {err}"));
            return;
        }
    };
    if bytes.len() > MAX_EXTENSION_BYTES {
        host::host_log("extension file too large");
        push_error_prompt(window, "The extension file is too large (limit 64 MB).".into());
        return;
    }
    let result = if bytes.starts_with(b"Cr24") {
        prepare_from_crx(&bytes, None, "file")
    } else if bytes.starts_with(b"PK") {
        let id = internal_id(&format!("file:{}", path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()));
        let temp_raw = temp_install_dir(&id);
        if let Some(parent) = temp_raw.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let unpacked = extract_zip(&bytes, &temp_raw)
            .and_then(|_| prepare_from_dir(&id, &temp_raw, "file"));
        let _ = std::fs::remove_dir_all(&temp_raw);
        unpacked
    } else {
        Err("unsupported file format (expected .crx or .zip)".to_string())
    };
    match result {
        Ok(prepared) => {
            let prompt = prompt_from(&prepared);
            if let Ok(mut guard) = PENDING_INSTALL.lock() {
                if let Some(old) = guard.take() {
                    let _ = std::fs::remove_dir_all(&old.temp_dir);
                }
                *guard = Some(prepared);
            }
            bridge::push_event(
                window,
                ShellEvent::ExtensionInstallPrompt { prompt },
            );
        }
        Err(err) => {
            host::host_log(&format!("extension file install failed: {err}"));
            push_error_prompt(window, err);
        }
    }
}

// ── Extension management ─────────────────────────────────────────────────

pub fn set_enabled(window: WindowId, ext_id: &str, enabled: bool) {
    let changed = with_registry(|items| {
        let Some(entry) = items.iter_mut().find(|e| e.id == ext_id) else {
            return false;
        };
        if entry.enabled == enabled {
            return false;
        }
        entry.enabled = enabled;
        save_state(items);
        true
    })
    .unwrap_or(false);
    if !changed {
        return;
    }
    let popup_here = POPUP
        .lock()
        .map(|g| g.as_ref().map(|s| s.ext_id == ext_id).unwrap_or(false))
        .unwrap_or(false);
    if popup_here {
        close_popup();
    }
    if enabled {
        // Lazy: do not start the background until the first popup/message.
        let _ = window;
    } else {
        stop_backgrounds_for(ext_id);
    }
    emit_extensions();
}

pub fn remove(ext_id: &str) {
    let popup_here = POPUP
        .lock()
        .map(|g| g.as_ref().map(|s| s.ext_id == ext_id).unwrap_or(false))
        .unwrap_or(false);
    if popup_here {
        close_popup();
    }
    let removed: Vec<BgEntry> = BACKGROUNDS
        .lock()
        .map(|mut list| {
            let mut keep = Vec::new();
            let mut take = Vec::new();
            for entry in list.drain(..) {
                if entry.ext_id == ext_id {
                    take.push(entry);
                } else {
                    keep.push(entry);
                }
            }
            *list = keep;
            take
        })
        .unwrap_or_default();
    for entry in removed {
        host::destroy_browser(&entry.browser);
    }
    let known = with_registry(|items| {
        let before = items.len();
        items.retain(|e| e.id != ext_id);
        if items.len() != before {
            save_state(items);
            true
        } else {
            false
        }
    })
    .unwrap_or(false);
    if known {
        let dir = extensions_dir().join(ext_id);
        if dir.exists() {
            let _ = std::fs::remove_dir_all(dir);
        }
        let _ = std::fs::remove_file(storage_path(ext_id));
        forget_cached_storage(ext_id);
        forget_secret(ext_id);
        emit_extensions();
    }
}

pub fn reload_extension(window: WindowId, ext_id: &str) {
    let result = with_registry(|items| {
        let entry = items.iter_mut().find(|e| e.id == ext_id)?;
        match parse_manifest(&entry.dir) {
            Ok(manifest) => {
                entry.manifest = manifest;
                entry.errors.clear();
                save_state(items);
                Some(Ok(()))
            }
            Err(err) => {
                entry.errors = vec![err.clone()];
                Some(Err(err))
            }
        }
    })
    .flatten();
    if let Some(Err(err)) = result {
        host::host_log(&format!("extension reload failed: {err}"));
    }
    // Drop the old background; it restarts lazily on the next message/popup.
    let _ = window;
    stop_backgrounds_for(ext_id);
    emit_extensions();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn match_patterns_cover_basic_forms() {
        let script = ContentScript {
            matches: vec![
                "https://*.example.com/*".into(),
                "*://127.0.0.1/*".into(),
                "http://127.0.0.1:8765/*".into(),
            ],
            exclude_matches: vec!["https://admin.example.com/*".into()],
            ..Default::default()
        };
        assert!(url_matches(&script, "https://example.com/page"));
        assert!(url_matches(&script, "https://www.example.com/page"));
        assert!(url_matches(&script, "http://127.0.0.1:8765/x"));
        assert!(url_matches(&script, "http://127.0.0.1:8765/ext.html?v=1"));
        assert!(matches_pattern(
            "http://127.0.0.1:8765/*",
            "http://127.0.0.1:8765/x"
        ));
        assert!(!url_matches(&script, "https://admin.example.com/page"));
        assert!(!url_matches(&script, "https://example.org/"));
        assert!(matches_pattern("<all_urls>", "http://anything.test/"));
        assert!(wildcard_match("/*/ads/*", "/a/b/ads/x.js"));
    }

    #[test]
    fn base64_and_sha256_sanity() {
        assert_eq!(base64_encode(b"hello"), "aGVsbG8=");
        assert_eq!(base64_decode("aGVsbG8=").unwrap(), b"hello");
        assert_eq!(
            base64_encode(&sha256(b"abc")),
            "ungWv48Bz+pBQUDeXa4iI7ADYaOWF3qctBD/YfIAFa0="
        );
        let id = extension_id_from_hash(&sha256(b"key"));
        assert_eq!(id.len(), 32);
        assert!(id.chars().all(|c| ('a'..='p').contains(&c)));
    }

    #[test]
    fn parses_minimal_manifest() {
        let dir = std::env::temp_dir().join(format!("bun-ext-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        std::fs::write(
            dir.join("manifest.json"),
            r#"{"manifest_version":2,"name":"Test","version":"1.2","description":"d",
               "browser_action":{"default_popup":"popup.html"},
               "content_scripts":[{"matches":["https://example.com/*"],"js":["cs.js"],"css":["cs.css"]}],
               "background":{"scripts":["bg.js"]},
               "permissions":["storage"],
               "host_permissions":["https://example.com/*"]}"#,
        )
        .unwrap();
        let manifest = parse_manifest(&dir).unwrap();
        assert_eq!(manifest.name, "Test");
        assert_eq!(manifest.version, "1.2");
        assert_eq!(manifest.action.unwrap().popup.as_deref(), Some("popup.html"));
        assert_eq!(manifest.content_scripts.len(), 1);
        assert_eq!(manifest.background.unwrap().scripts, vec!["bg.js"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn content_caps_are_scoped_to_browser_page_and_extension() {
        if let Ok(mut guard) = CONTENT_CAPS.lock() {
            guard.push(ContentCaps {
                browser_id: 4242,
                page_url: "https://example.com/page".into(),
                caps: vec![ContentCap {
                    ext_id: "ext-a".into(),
                    cap: "secret-cap".into(),
                    recv_key: "__bunRecv_test".into(),
                    recv_secret: "recv-secret".into(),
                }],
            });
        }
        assert!(content_cap_matches(
            4242,
            "https://example.com/page",
            "ext-a",
            "secret-cap"
        ));
        assert!(!content_cap_matches(
            4242,
            "https://example.com/page",
            "ext-a",
            ""
        ));
        assert!(!content_cap_matches(
            4242,
            "https://example.com/page",
            "ext-b",
            "secret-cap"
        ));
        assert!(!content_cap_matches(
            4242,
            "https://example.com/other",
            "ext-a",
            "secret-cap"
        ));
        assert!(!content_cap_matches(
            9999,
            "https://example.com/page",
            "ext-a",
            "secret-cap"
        ));
        forget_browser(4242);
        assert!(!content_cap_matches(
            4242,
            "https://example.com/page",
            "ext-a",
            "secret-cap"
        ));
    }

    fn push_varint(out: &mut Vec<u8>, mut value: usize) {
        while value >= 128 {
            out.push((value & 0x7f) as u8 | 0x80);
            value >>= 7;
        }
        out.push(value as u8);
    }

    fn push_field(out: &mut Vec<u8>, field: usize, data: &[u8]) {
        push_varint(out, (field << 3) | 2);
        push_varint(out, data.len());
        out.extend_from_slice(data);
    }

    fn test_truthy(result: Result<CrxContent, String>) -> bool {
        result.is_ok()
    }

    #[test]
    fn crx3_ecdsa_signature_is_verified() {
        use ring::signature::{
            EcdsaKeyPair, KeyPair, ECDSA_P256_SHA256_ASN1_SIGNING,
        };
        let rng = ring::rand::SystemRandom::new();
        let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &rng)
            .expect("generate key");
        let key_pair = EcdsaKeyPair::from_pkcs8(
            &ECDSA_P256_SHA256_ASN1_SIGNING,
            pkcs8.as_ref(),
            &rng,
        )
        .expect("load key");
        let point = key_pair.public_key().as_ref().to_vec();
        // SubjectPublicKeyInfo for an uncompressed P-256 point.
        let alg = [
            0x30, 0x13, 0x06, 0x07, 0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x02, 0x01, 0x06, 0x08,
            0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x03, 0x01, 0x07,
        ];
        let mut inner = Vec::new();
        inner.extend_from_slice(&alg);
        inner.push(0x03);
        inner.push((point.len() + 1) as u8);
        inner.push(0);
        inner.extend_from_slice(&point);
        let mut spki = vec![0x30, inner.len() as u8];
        spki.extend_from_slice(&inner);

        let zip = b"PK\x03\x04fake-zip-payload".to_vec();
        let hash = sha256(&spki);
        let crx_id = &hash[..16];
        let mut signed_header = Vec::new();
        push_field(&mut signed_header, 1, crx_id);
        let mut signed_message = Vec::new();
        signed_message.extend_from_slice(b"CRX3 SignedData\0");
        signed_message.extend_from_slice(&(signed_header.len() as u32).to_le_bytes());
        signed_message.extend_from_slice(&signed_header);
        signed_message.extend_from_slice(&zip);
        let signature = key_pair.sign(&rng, &signed_message).unwrap();
        let mut key_proof = Vec::new();
        push_field(&mut key_proof, 1, &spki);
        push_field(&mut key_proof, 2, signature.as_ref());
        let mut header = Vec::new();
        push_field(&mut header, 3, &key_proof);
        // Real Chrome Web Store archives also carry `verified_contents`
        // (field 4, gzip); it must be ignored rather than mistaken for the
        // signed header (field 10000).
        push_field(&mut header, 4, &[0x1f, 0x8b, 0x08, 0x00, 0xde, 0xad]);
        push_field(&mut header, 10000, &signed_header);
        let mut crx = Vec::new();
        crx.extend_from_slice(b"Cr24");
        crx.extend_from_slice(&3u32.to_le_bytes());
        crx.extend_from_slice(&(header.len() as u32).to_le_bytes());
        crx.extend_from_slice(&header);
        crx.extend_from_slice(&zip);
        let expected = extension_id_from_pubkey(&spki);
        let parsed = parse_crx(&crx, Some(&expected));
        assert!(test_truthy(parsed));
        assert!(parse_crx(&crx, Some("wrongidextension")).is_err());

        // A modified zip payload must invalidate the signature.
        let mut tampered = crx.clone();
        let last = tampered.len() - 1;
        tampered[last] ^= 0xff;
        assert!(parse_crx(&tampered, Some(&expected)).is_err());

        // Removing the signed header must be rejected.
        let mut header_no_signed = Vec::new();
        push_field(&mut header_no_signed, 3, &key_proof);
        let mut crx_no_signed = Vec::new();
        crx_no_signed.extend_from_slice(b"Cr24");
        crx_no_signed.extend_from_slice(&3u32.to_le_bytes());
        crx_no_signed.extend_from_slice(&(header_no_signed.len() as u32).to_le_bytes());
        crx_no_signed.extend_from_slice(&header_no_signed);
        crx_no_signed.extend_from_slice(&zip);
        assert!(parse_crx(&crx_no_signed, None).is_err());
    }

    #[test]
    fn rsa_spki_parser_extracts_modulus_and_exponent() {
        // Minimal structurally valid 2048-bit RSA SPKI DER.
        let mut rsa_key = Vec::new();
        rsa_key.push(0x30);
        rsa_key.push(0x82);
        rsa_key.push(0x01);
        rsa_key.push(0x0a);
        rsa_key.extend_from_slice(&[0x02, 0x82, 0x01, 0x01, 0x00]);
        rsa_key.extend_from_slice(&[0x80; 256]);
        rsa_key.extend_from_slice(&[0x02, 0x03, 0x01, 0x00, 0x01]);
        let alg = [
            0x30, 0x0d, 0x06, 0x09, 0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x01, 0x01,
            0x05, 0x00,
        ];
        let mut inner = Vec::new();
        inner.extend_from_slice(&alg);
        inner.push(0x03);
        inner.push(0x82);
        inner.push(((rsa_key.len() + 1) >> 8) as u8);
        inner.push((rsa_key.len() + 1) as u8);
        inner.push(0);
        inner.extend_from_slice(&rsa_key);
        let mut spki = vec![0x30, 0x82];
        spki.push((inner.len() >> 8) as u8);
        spki.push(inner.len() as u8);
        spki.extend_from_slice(&inner);
        match parse_spki_public_key(&spki, false) {
            Some(CrxPublicKey::Rsa { n, e }) => {
                assert_eq!(n.len(), 256);
                assert_eq!(e, vec![0x01, 0x00, 0x01]);
            }
            _ => panic!("RSA SPKI was not parsed"),
        }
    }
}
