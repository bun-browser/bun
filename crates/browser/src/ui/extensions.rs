use super::{library::confirm, Change, Panel, State};
use crate::engine::{Event, PopupBundle, PopupRequest, StorageOp, ViewId};
use anyhow::{ensure, Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use bun_shell::Rect;
use dioxus::prelude::*;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    io::{Cursor, Read},
    path::{Component, Path, PathBuf},
};
use url::Url;

mod crx;

const LIMIT: u64 = 4 * 1024 * 1024;
const ARCHIVE_LIMIT: usize = 32 * 1024 * 1024;
#[derive(Deserialize)]
struct Manifest {
    manifest_version: u8,
    name: String,
    version: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    content_scripts: Vec<Scripts>,
    #[serde(default)]
    action: Option<ManifestAction>,
    #[serde(default)]
    browser_action: Option<ManifestAction>,
    #[serde(default)]
    background: Background,
    #[serde(default)]
    icons: serde_json::Value,
    #[serde(default)]
    default_locale: String,
    #[serde(default)]
    permissions: Vec<String>,
}

#[derive(Deserialize, Default)]
struct Background {
    #[serde(default)]
    scripts: Vec<String>,
    service_worker: Option<String>,
}

#[derive(Deserialize, Default)]
struct ManifestAction {
    #[serde(default)]
    default_popup: String,
    #[serde(default)]
    default_icon: serde_json::Value,
}

#[derive(Serialize, Deserialize)]
struct Scripts {
    matches: Vec<String>,
    #[serde(default)]
    exclude_matches: Vec<String>,
    #[serde(default)]
    js: Vec<String>,
    #[serde(default)]
    css: Vec<String>,
}

impl Scripts {
    fn applies_to(&self, page: &Url) -> bool {
        self.matches.iter().any(|pattern| matches(pattern, page))
            && !self
                .exclude_matches
                .iter()
                .any(|pattern| matches(pattern, page))
    }
}

#[derive(Serialize, Deserialize)]
pub(super) struct Extension {
    pub name: String,
    version: String,
    description: String,
    scripts: Vec<Scripts>,
    pub enabled: bool,
    #[serde(default)]
    source: Option<PathBuf>,
    #[serde(default)]
    publisher: Option<String>,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub popup: Option<PopupBundle>,
    #[serde(default)]
    storage: serde_json::Value,
    #[serde(default)]
    permissions: Vec<String>,
    #[serde(default)]
    messages: BTreeMap<String, String>,
    #[serde(skip)]
    pub badge: String,
}

fn messages(
    locale: &str,
    read: &mut impl FnMut(&str) -> Result<Vec<u8>>,
) -> BTreeMap<String, String> {
    for tag in [locale, "en", "en_US"] {
        if tag.is_empty()
            || tag.len() > 32
            || !tag
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
        {
            continue;
        }
        let Ok(bytes) = read(&format!("_locales/{tag}/messages.json")) else {
            continue;
        };
        let Ok(items) = serde_json::from_slice::<BTreeMap<String, serde_json::Value>>(&bytes)
        else {
            continue;
        };
        let result: BTreeMap<_, _> = items
            .into_iter()
            .filter_map(|(key, item)| {
                let text = item["message"].as_str().or_else(|| item.as_str())?;
                Some((key.to_ascii_lowercase(), text.to_owned()))
            })
            .collect();
        if !result.is_empty() {
            return result;
        }
    }
    BTreeMap::new()
}

fn icon_path(icons: &serde_json::Value) -> Option<&str> {
    icons.as_str().or_else(|| {
        let sizes = icons.as_object()?;
        ["32", "24", "19", "16", "48", "64", "128"]
            .iter()
            .find_map(|s| sizes.get(*s)?.as_str())
    })
}

fn store_id(url: &str) -> Option<String> {
    let url = Url::parse(url).ok()?;
    if url.scheme() != "https"
        || url.host_str() != Some("chromewebstore.google.com")
        || !url.path().starts_with("/detail/")
    {
        return None;
    }
    let id = url.path().trim_end_matches('/').rsplit('/').next()?;
    (id.len() == 32 && id.bytes().all(|c| (b'a'..=b'p').contains(&c))).then(|| id.to_owned())
}

fn matches(pattern: &str, page: &Url) -> bool {
    if !matches!(page.scheme(), "http" | "https") {
        return false;
    }
    if pattern == "<all_urls>" {
        return true;
    }
    let Some((scheme, rest)) = pattern.split_once("://") else {
        return false;
    };
    let Some((host, path)) = rest.split_once('/') else {
        return false;
    };
    if scheme != "*" && scheme != page.scheme() {
        return false;
    }
    let domain = page.host_str().unwrap_or_default();
    if host != "*"
        && host != domain
        && !host
            .strip_prefix("*.")
            .is_some_and(|suffix| domain == suffix || domain.ends_with(&format!(".{suffix}")))
    {
        return false;
    }
    let target = &page[url::Position::BeforePath..url::Position::AfterQuery];
    let mut remaining = target.trim_start_matches('/');
    let mut pieces = path.split('*').peekable();
    let start = pieces.next().unwrap_or_default();
    if pieces.peek().is_none() {
        return remaining == start;
    }
    let Some(tail) = remaining.strip_prefix(start) else {
        return false;
    };
    remaining = tail;
    while let Some(piece) = pieces.next() {
        if pieces.peek().is_none() {
            return remaining.ends_with(piece);
        }
        let Some((_, tail)) = remaining.split_once(piece) else {
            return false;
        };
        remaining = tail;
    }
    false
}

impl Extension {
    pub(super) fn read(path: &Path) -> Result<Self> {
        let root = path.canonicalize()?;
        let mut data = Vec::new();
        if root.is_file() {
            fs::File::open(&root)?
                .take(ARCHIVE_LIMIT as u64 + 1)
                .read_to_end(&mut data)?;
            ensure!(
                !data.is_empty() && data.len() <= ARCHIVE_LIMIT,
                "expected a non-empty package up to 32 MiB"
            );
        }
        let mut extension = Self::package(&root, &data, None)?;
        extension.source = Some(root);
        Ok(extension)
    }

    fn package(root: &Path, data: &[u8], expected: Option<&str>) -> Result<Self> {
        let (payload, publisher) = if expected.is_some()
            || data.starts_with(b"Cr24")
            || (!data.is_empty()
                && root
                    .extension()
                    .is_some_and(|s| s.eq_ignore_ascii_case("crx")))
        {
            let (zip, id) = crx::verified(data, expected)?;
            (zip, Some(id))
        } else {
            (data, None)
        };
        let mut zip = if !payload.is_empty() {
            ensure!(payload.starts_with(b"PK\x03\x04"), "invalid extension ZIP");
            let archive = zip::ZipArchive::new(Cursor::new(payload))?;
            ensure!(archive.len() <= 10000, "too many extension files");
            Some(archive)
        } else {
            ensure!(
                expected.is_none() && root.is_dir(),
                "missing extension folder"
            );
            None
        };
        let mut budget = LIMIT;
        let mut read = |name: &str| -> Result<Vec<u8>> {
            ensure!(
                !name.is_empty()
                    && !name.contains(['\\', ':'])
                    && Path::new(name)
                        .components()
                        .all(|c| matches!(c, Component::Normal(_))),
                "invalid extension path"
            );
            let mut bytes = Vec::new();
            if let Some(archive) = &mut zip {
                archive
                    .by_name(name)?
                    .take(budget + 1)
                    .read_to_end(&mut bytes)?;
            } else {
                let file = root.join(name).canonicalize()?;
                ensure!(
                    file.starts_with(root) && file.is_file(),
                    "extension file outside folder"
                );
                fs::File::open(file)?
                    .take(budget + 1)
                    .read_to_end(&mut bytes)?;
            }
            budget = budget
                .checked_sub(bytes.len() as u64)
                .context("extension exceeds 4 MiB")?;
            Ok(bytes)
        };
        let mut manifest: Manifest = serde_json::from_slice(&read("manifest.json")?)?;
        let messages = messages(&manifest.default_locale, &mut read);
        for field in [&mut manifest.name, &mut manifest.description] {
            if let Some(text) = field
                .trim()
                .strip_prefix("__MSG_")
                .and_then(|v| v.strip_suffix("__"))
                .and_then(|k| messages.get(&k.to_ascii_lowercase()))
            {
                field.clone_from(text);
            }
        }
        let action = manifest
            .action
            .or(manifest.browser_action)
            .unwrap_or_default();
        ensure!(
            matches!(manifest.manifest_version, 2 | 3)
                && (!manifest.content_scripts.is_empty() || !action.default_popup.is_empty()),
            "requires Manifest V2/V3 content scripts or a popup"
        );
        ensure!(
            !manifest.name.trim().is_empty() && manifest.name.len() <= 256,
            "invalid extension name"
        );
        for scripts in &mut manifest.content_scripts {
            for file in scripts.js.iter_mut().chain(&mut scripts.css) {
                *file = String::from_utf8(read(file)?)?;
            }
        }
        let popup = if action.default_popup.is_empty() {
            None
        } else {
            let entry = action.default_popup;
            ensure!(
                PopupBundle::mime(&entry) == Some("text/html") && !entry.contains(['?', '#', '%']),
                "invalid popup entry"
            );
            let html = String::from_utf8(read(&entry)?)?;
            let base = Url::parse("bunext://localhost/")?.join(&entry)?;
            let mut files = std::collections::BTreeMap::new();
            files.insert(entry.clone(), STANDARD.encode(&html));
            // Only package quoted, local resource references from the entry
            // document. The popup cannot request arbitrary files at runtime.
            for value in html.split(['\'', '"']).skip(1).step_by(2) {
                if value.len() > 1024 || PopupBundle::mime(value).is_none() {
                    continue;
                }
                let Ok(resource) = base.join(value) else {
                    continue;
                };
                if resource.scheme() != "bunext" || resource.host_str() != Some("localhost") {
                    continue;
                }
                let path = resource.path().trim_start_matches('/');
                if !files.contains_key(path) {
                    ensure!(files.len() < 256, "too many popup resources");
                    files.insert(path.to_owned(), STANDARD.encode(read(path)?));
                }
            }
            let mut background = manifest.background.scripts;
            background.extend(manifest.background.service_worker);
            ensure!(background.len() <= 32, "too many background scripts");
            for path in &background {
                ensure!(
                    path.len() <= 1024
                        && !path.contains(['?', '#', '%'])
                        && PopupBundle::mime(path) == Some("text/javascript"),
                    "invalid background script"
                );
                if !files.contains_key(path) {
                    ensure!(files.len() < 256, "too many popup resources");
                    files.insert(path.clone(), STANDARD.encode(read(path)?));
                }
            }
            Some(PopupBundle {
                entry,
                files,
                background,
            })
        };
        let icon = icon_path(&action.default_icon)
            .or_else(|| icon_path(&manifest.icons))
            .and_then(|path| read(path).ok())
            .filter(|data| data.len() <= 96_000 && data.starts_with(b"\x89PNG\r\n\x1a\n"))
            .map(|data| format!("data:image/png;base64,{}", STANDARD.encode(data)));
        Ok(Self {
            name: manifest.name,
            description: manifest.description,
            version: manifest.version,
            scripts: manifest.content_scripts,
            enabled: true,
            source: None,
            publisher,
            popup,
            icon,
            storage: serde_json::Value::Null,
            permissions: manifest.permissions,
            messages,
            badge: String::new(),
        })
    }

    fn hosts(&self) -> String {
        self.permissions
            .iter()
            .chain(self.scripts.iter().flat_map(|s| &s.matches))
            .cloned()
            .collect::<Vec<_>>()
            .join(", ")
    }

    fn has(&self, permission: &str) -> bool {
        self.permissions.iter().any(|p| p == permission)
    }

    fn storage_key(&self) -> Option<String> {
        if !self.has("storage") {
            return None;
        }
        // Use the same identity as the install/replace confirmation below.
        // An unsigned package cannot choose a publisher ID via its manifest.
        Some(match &self.publisher {
            Some(id) => format!("extension.local:crx:{id}"),
            None => format!("extension.local:path:{}", self.source.as_ref()?.to_str()?),
        })
    }

    pub(super) fn storage_request(
        &self,
        db: &crate::profile::Profile,
        op: StorageOp,
    ) -> Result<serde_json::Value> {
        use serde_json::Value;
        ensure!(self.enabled, "extension disabled");
        let key = self
            .storage_key()
            .context("extension storage unavailable")?;
        // All windows dispatch on the same GUI thread. Read the latest value
        // and commit the operation without yielding or rewriting the package.
        // Older profiles kept their initial value in the manifest record.
        let mut data = db
            .get(&key)?
            .or_else(|| self.storage.as_object().cloned())
            .unwrap_or_default();
        match op {
            StorageOp::Get => return Ok(Value::Object(data)),
            StorageOp::Set(items) => data.extend(items),
            StorageOp::Remove(keys) => {
                for k in keys {
                    data.remove(&k);
                }
            }
            StorageOp::Clear => data.clear(),
        }
        ensure!(
            serde_json::to_vec(&data)?.len() <= 256 * 1024,
            "extension storage limit exceeded"
        );
        db.put(&key, &data)?;
        Ok(Value::Bool(true))
    }

    fn channel(&self) -> String {
        // A routing name, not a capability. Content scripts and their replies
        // live in the untrusted page and have no browser IPC privileges.
        use ring::digest::{digest, SHA256};
        let key = format!(
            "{:?}:{:?}:{}:{}",
            self.publisher, self.source, self.name, self.version
        );
        format!(
            "bun-message-{}",
            STANDARD.encode(digest(&SHA256, key.as_bytes()))
        )
    }

    fn tab_info(&self, tab: &bun_automation::Tab) -> serde_json::Value {
        let mut info = serde_json::json!({"id":tab.id,"active":tab.active});
        if self.has("tabs") {
            info["title"] = tab.title.as_str().into();
            info["url"] = tab.url.as_str().into();
        }
        info
    }
}

impl State {
    pub(super) fn popup_area(&self, index: usize) -> Rect {
        let size = self.window.inner_size();
        let scale = self.window.scale_factor();
        let px = |n: i32| (f64::from(n) * scale).round() as i32;
        let prefs = &self.settings.ui;
        let top = prefs.sidebar_side == bun_core::settings::SidebarSide::Top;
        let offset =
            i32::from(prefs.toolbar_height) + if top { i32::from(prefs.tab_height) } else { 0 };
        let y = px(offset + 34);
        let w = px(self.popup.size.0).min(size.width as i32 - px(16)).max(1);
        let h = px(self.popup.size.1)
            .min(size.height as i32 - y - px(8))
            .max(1);
        // The menu and each enabled extension after this one take 30px
        // plus the 2px toolbar gap. Keep the popup aligned as it resizes.
        let following = self
            .extensions
            .iter()
            .skip(index + 1)
            .filter(|e| e.enabled)
            .count();
        let gap = px(i32::from(self.toolbar_end_gap()) + 32 * (1 + following as i32))
            .min(size.width as i32 - w - px(8))
            .max(0);
        let x = if self.lang.rtl() {
            gap
        } else {
            size.width as i32 - w - gap
        };
        Rect::new(x, y, w, h)
    }

    pub(super) fn open_popup(&mut self, index: usize) -> Result<()> {
        ensure!(
            !self.desktop.ephemeral && !self.tabs.is_disposable(self.tabs.active().id),
            "extensions disabled"
        );
        ensure!(
            self.extension_revision == self.desktop.extension_revision.get(),
            "extension list changed"
        );
        if matches!(self.panel, Panel::Popup(_)) {
            self.show(Panel::None);
        }
        let ext = self
            .extensions
            .get(index)
            .filter(|e| e.enabled)
            .context("extension unavailable")?;
        let Some(bundle) = ext.popup.clone() else {
            self.show(Panel::Extensions);
            return Ok(());
        };
        // Only a user-opened popup receives these bindings. Content scripts
        // never receive the extension's storage or tab list.
        let info = serde_json::json!({
            "manifest":{"name":ext.name,"version":ext.version,"description":ext.description,"permissions":ext.permissions},
            "locale":self.lang.code(), "messages":ext.messages,
            "badge":ext.badge, "background":bundle.background
        });
        self.popup.open(
            bundle,
            self.popup_area(index),
            info,
            ext.storage_key().is_some(),
        )?;
        self.show(Panel::Popup(index));
        if let Some(web) = &self.popup.web {
            web.focus()?;
        }
        Ok(())
    }

    pub(super) fn popup_index(&self, id: u64) -> Option<usize> {
        let Panel::Popup(index) = self.panel else {
            return None;
        };
        let ext = self.extensions.get(index)?;
        (self.popup.id == id
            && self.popup.web.is_some()
            && ext.enabled
            && self.extension_revision == self.desktop.extension_revision.get())
        .then_some(index)
    }

    pub(super) fn popup_request(
        &mut self,
        id: u64,
        index: usize,
        request: PopupRequest,
    ) -> Result<()> {
        use bun_automation::{web_url, Action, Output, Request};
        use serde_json::{json, Value};
        let ext = &self.extensions[index];
        match request {
            PopupRequest::Storage { seq, op } => {
                let result = ext.storage_request(&self.desktop.db, op);
                self.popup.reply(id, seq, result.unwrap_or(Value::Null))
            }
            PopupRequest::Query { seq, active } => {
                let tabs = self
                    .tabs
                    .with_privacy()
                    .filter_map(|(tab, disposable)| (!disposable).then_some(tab))
                    .filter(|t| active.is_none_or(|a| a == t.active))
                    .map(|t| ext.tab_info(t))
                    .collect();
                self.popup.reply(id, seq, Value::Array(tabs))
            }
            PopupRequest::Create { seq, url } => {
                let Ok(location) = url.as_deref().map(web_url).transpose() else {
                    return self.popup.reply(id, seq, Value::Null);
                };
                if self.desktop.automated || self.popup.opened_tab {
                    return self.popup.reply(id, seq, Value::Null);
                }
                self.popup.opened_tab = true;
                let result = self.tabs.apply(Action::NewTab(location));
                let value = result
                    .as_ref()
                    .map_or(Value::Null, |_| ext.tab_info(self.tabs.active()));
                self.popup.reply(id, seq, value)?;
                result?;
                self.save_window()
            }
            PopupRequest::SendMessage { seq, tab, data } => {
                let url = self
                    .tabs
                    .all()
                    .find(|t| {
                        t.id == tab && !t.loading && !t.suspended && !self.tabs.is_disposable(t.id)
                    })
                    .and_then(|t| Url::parse(&t.url).ok());
                let Some(url) =
                    url.filter(|u| ext.has("tabs") && ext.scripts.iter().any(|s| s.applies_to(u)))
                else {
                    return self.popup.reply(id, seq, Value::Null);
                };
                // Recheck the destination in the document as navigation may
                // race evaluation. Only a synchronous JSON reply is accepted.
                let script = format!(
                    r#"(()=>{{
                    if(location.href!=={})return null;
                    const detail={{message:JSON.parse({}),answer:null}};
                    window.dispatchEvent(new CustomEvent({},{{detail}}));
                    return detail.answer;
                }})()"#,
                    json!(url.as_str()),
                    json!(data.to_string()),
                    json!(ext.channel())
                );
                let (reply, rx) = tokio::sync::oneshot::channel();
                self.tabs.handle(Request {
                    tab: Some(tab),
                    action: Action::Evaluate(script),
                    reply,
                });
                let events = self.events.clone();
                spawn(async move {
                    let value =
                        match tokio::time::timeout(std::time::Duration::from_secs(8), rx).await {
                            Ok(Ok(Ok(Output::Json(value)))) => value,
                            _ => Value::Null,
                        };
                    let _ = events.send(Event::PopupReply(id, seq, value));
                });
                Ok(())
            }
        }
    }

    pub fn apply_extensions(&self, id: ViewId, url: &str) {
        let Ok(page) = Url::parse(url) else { return };
        let mut css = String::new();
        let mut code = String::new();
        let allow_extensions = !self.desktop.ephemeral && !self.tabs.is_disposable(id.tab);
        for ext in self.extensions.iter().filter(|e| {
            e.enabled
                && allow_extensions
                && self.extension_revision == self.desktop.extension_revision.get()
        }) {
            for scripts in ext.scripts.iter().filter(|s| s.applies_to(&page)) {
                css.push_str(&scripts.css.join("\n"));
                if scripts.js.is_empty() {
                    continue;
                }
                code.push_str(&format!(
                    r#"try{{(()=>{{
                        const listeners=new Set();
                        const chrome={{runtime:{{onMessage:{{
                            addListener:f=>listeners.add(f),removeListener:f=>listeners.delete(f),hasListener:f=>listeners.has(f)
                        }}}}}};
                        window.addEventListener({},({{detail}})=>{{
                            for(const f of listeners)f(detail.message,{{}},answer=>{{detail.answer=answer}});
                        }});
                        {}
                    }})()}}catch(e){{console.error(e)}}
                    "#,
                    serde_json::json!(ext.channel()),
                    scripts.js.join("\n;\n")
                ));
            }
        }
        if css.is_empty() && code.is_empty() {
            return;
        }
        // The script only runs in the unprivileged external document, never in
        // Dioxus. Check the URL again in case a navigation raced this callback.
        let location = serde_json::json!(page.as_str());
        let css = serde_json::json!(css);
        self.tabs.inject(id,&format!("(()=>{{if(location.href!=={location})return;const style=document.createElement('style');style.textContent={css};document.documentElement.append(style);\n{code}\n}})()"));
    }

    fn install(&mut self, folder: bool) -> Result<()> {
        let dialog = rfd::FileDialog::new();
        let Some(path) = (if folder {
            dialog.pick_folder()
        } else {
            dialog.add_filter("CRX / ZIP", &["crx", "zip"]).pick_file()
        }) else {
            return Ok(());
        };
        self.confirm_extension(Extension::read(&path)?)
    }
    fn confirm_extension(&mut self, mut extension: Extension) -> Result<()> {
        ensure!(
            !self.desktop.ephemeral,
            "extensions are disabled in ephemeral sessions"
        );
        let replace = self
            .extensions
            .iter()
            .position(|e| match &extension.publisher {
                Some(id) => e.publisher.as_ref() == Some(id),
                None => {
                    e.publisher.is_none()
                        && extension.source.is_some()
                        && e.source == extension.source
                }
            });
        ensure!(
            replace.is_some() || self.extensions.len() < 32,
            "extension limit reached"
        );
        if confirm(
            self.lang.t("Install extension"),
            &format!(
                "{} · {}\n{}\n{}\n\n{}: {}\n\nContent scripts can read and modify these pages.",
                extension.name,
                extension.version,
                extension.publisher.as_deref().unwrap_or_default(),
                extension.description,
                self.lang.t("Permissions"),
                extension.hosts()
            ),
        ) {
            if let Some(i) = replace {
                extension.enabled = self.extensions[i].enabled;
                if extension.has("storage") {
                    extension.storage = self.extensions[i].storage.take();
                }
                self.extensions[i] = extension;
            } else {
                self.extensions.push(extension);
            }
            self.save_extensions();
        }
        Ok(())
    }
    pub(super) fn save_extensions(&mut self) {
        let result = if self.extension_revision != self.desktop.extension_revision.get() {
            Err(anyhow::anyhow!(
                "Extensions changed in another window. Try again."
            ))
        } else {
            let keys: Vec<_> = self
                .extensions
                .iter()
                .filter_map(Extension::storage_key)
                .collect();
            self.desktop.db.save_extensions(&self.extensions, &keys)
        };
        if let Err(error) = result {
            self.error = error.to_string();
            let refresh = self.refresh(Change::Extensions);
            self.record(refresh);
        } else {
            self.extension_revision += 1;
            self.desktop.extension_revision.set(self.extension_revision);
            self.notify(Change::Extensions);
        }
    }
}

async fn from_store(mut state: Signal<State>, id: String) -> Result<()> {
    let proxy = state.read().desktop.route.port();
    let url=format!("https://clients2.google.com/service/update2/crx?response=redirect&prodversion=156.0.0.0&acceptformat=crx3&x=id%3D{id}%26uc");
    let data = crate::service::NativeClient::routed(proxy)?
        .fetch(&url, ARCHIVE_LIMIT)
        .await?;
    let extension = tokio::task::spawn_blocking(move || {
        Extension::package(Path::new("package.crx"), &data, Some(&id))
    })
    .await??;
    state.write().confirm_extension(extension)
}

#[component]
pub(super) fn StoreInstall() -> Element {
    let mut state = use_context::<Signal<State>>();
    let mut busy = use_signal(|| false);
    let ui = state.read();
    let l = ui.lang;
    let Some(id) = store_id(&ui.tabs.active().url) else {
        return rsx! {};
    };
    if ui.desktop.ephemeral || ui.desktop.automated || ui.tabs.is_disposable(ui.tabs.active().id) {
        return rsx! {};
    }
    rsx! {
        button {class:"btn",disabled:busy(),onclick:move |_|{
            let id=id.clone();
            async move {
                busy.set(true);
                let result=from_store(state,id).await;
                state.write().record(result);
                busy.set(false);
            }
        },"{l.t(\"Install extension\")}"}
    }
}

#[component]
pub(super) fn Extensions() -> Element {
    let mut state = use_context::<Signal<State>>();
    let ui = state.read();
    let l = ui.lang;
    if ui.desktop.ephemeral {
        return rsx! {div {class:"library-empty","{l.t(\"extensions are disabled in ephemeral sessions\")}"}};
    }
    if ui.tabs.is_disposable(ui.tabs.active().id) {
        return rsx! {div {class:"library-empty","{l.t(\"Extensions are disabled in disposable tabs.\")}"}};
    }
    rsx! {
        div {class:"ext-head-actions",
            button {class:"btn",onclick:move |_|state.read().act(bun_automation::Action::NewTab(Some("https://chromewebstore.google.com/".into()))),"{l.t(\"Chrome Web Store\")}"}
            for (folder,title) in [(true,"Load unpacked…"),(false,"Install from file…")]{
                button {class:"btn",onclick:move |_|{
                    let mut ui=state.write();let result=ui.install(folder);ui.record(result);
                },"{l.t(title)}"}
            }
        }
        p {class:"set-row-hint","Manifest V2 / V3 · CRX / ZIP · JS + CSS content scripts · popup · {l.t(\"Reload page\")}"}
        if ui.extensions.is_empty(){div {class:"library-empty","{l.t(\"No extensions installed.\")}"}}
        for (i,e) in ui.extensions.iter().enumerate(){
            div {class:"ext-row",class:if !e.enabled {"disabled"},
                span {class:"ext-icon",if let Some(icon)=&e.icon{img {src:"{icon}",alt:""}}else{"{e.name.chars().next().unwrap_or('?')}"}}
                div {class:"ext-info",
                    div {class:"ext-top",strong {"{e.name}"}span {class:"ext-version","{e.version}"}}
                    p {class:"ext-desc","{e.description}"}div {class:"ext-meta","{e.hosts()}"}
                }
                div {class:"download-actions",
                    if e.enabled && e.popup.is_some(){
                        button {class:"lib-btn",onclick:move |_|{let _=state.read().events.send(Event::OpenPopup(i));},"{l.t(\"Open\")}"}
                    }
                    if let Some(path)=e.source.clone(){
                        button {class:"lib-btn",onclick:move |_|{
                            let mut ui=state.write();
                            let result=Extension::read(&path).and_then(|ext|ui.confirm_extension(ext));
                            ui.record(result);
                        },"{l.t(\"Reload extension\")}"}
                    }
                    button {class:"toggle",class:if e.enabled {"on"},role:"switch",aria_label:"{e.name}",aria_checked:e.enabled,
                        onclick:move |_|{
                            let mut ui=state.write();
                            if let Some(ext)=ui.extensions.get_mut(i){ext.enabled = !ext.enabled;ui.save_extensions();}
                        },span {class:"toggle-knob"}}
                    button {class:"lib-btn danger",onclick:move |_|{
                        let mut ui=state.write();
                        if let Some(ext)=ui.extensions.get(i){
                            if confirm(l.t("Remove"),&ext.name){ui.extensions.remove(i);ui.save_extensions();}
                        }
                    },"{l.t(\"Remove\")}"}
                }
            }
        }
    }
}

#[cfg(all(test, target_arch = "x86_64", any(windows, target_os = "linux")))]
mod tests {
    use super::*;

    #[test]
    fn storage_changes_from_two_windows_share_the_installed_package() {
        use crate::engine::StorageOp;
        use serde_json::json;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::write(root.join("manifest.json"), r#"{"manifest_version":3,"name":"Panel","version":"1","permissions":["storage"],"action":{"default_popup":"popup.html"}}"#).unwrap();
        fs::write(root.join("popup.html"), "<p>Storage</p>").unwrap();
        let db = crate::profile::Profile::open(root).unwrap();
        let a = Extension::read(root).unwrap();
        let mut b = Extension::read(root).unwrap();
        let set =
            |key: &str, value| StorageOp::Set([(key.to_owned(), value)].into_iter().collect());
        a.storage_request(&db, set("first", json!(1))).unwrap();
        b.storage_request(&db, set("second", json!(2))).unwrap();
        assert_eq!(
            a.storage_request(&db, StorageOp::Get).unwrap(),
            json!({"first":1,"second":2})
        );
        b.storage_request(&db, StorageOp::Remove(vec!["first".into()]))
            .unwrap();
        assert!(a
            .storage_request(&db, set("full", json!("a".repeat(262144))))
            .is_err());
        assert_eq!(
            b.storage_request(&db, StorageOp::Get).unwrap(),
            json!({"second":2})
        );
        b.permissions.clear();
        assert!(b.storage_request(&db, StorageOp::Clear).is_err());
        assert_eq!(
            a.storage_request(&db, StorageOp::Get).unwrap(),
            json!({"second":2})
        );
        db.save_extensions(&[b], &[]).unwrap();
        assert_eq!(a.storage_request(&db, StorageOp::Get).unwrap(), json!({}));
    }

    #[test]
    fn popup_only_packages_are_confined_to_the_selected_folder() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir(root.join("panel")).unwrap();
        fs::write(root.join("manifest.json"), r#"{"manifest_version":3,"name":"Panel","version":"1","action":{"default_popup":"panel/index.html"}}"#).unwrap();
        fs::write(root.join("panel/index.html"),r#"<script src="panel.js"></script><link href='../style.css' rel='stylesheet'><img src="https://example.test/other.png">"#).unwrap();
        fs::write(root.join("panel/panel.js"), "document.title='ready'").unwrap();
        fs::write(root.join("style.css"), "html { color: red }").unwrap();
        fs::write(root.join("unused.js"), "unreachable").unwrap();
        let extension = Extension::read(root).unwrap();
        let popup = extension.popup.unwrap();
        assert_eq!(popup.entry, "panel/index.html");
        assert_eq!(popup.files.len(), 3);
        assert!(popup.files.contains_key("panel/panel.js"));
        assert!(popup.files.contains_key("style.css"));
        assert!(!popup.files.contains_key("unused.js"));
        let background = |file: &str| {
            fs::write(root.join("manifest.json"),serde_json::json!({"manifest_version":2,"name":"Panel","version":"1","browser_action":{"default_popup":"panel/index.html"},"background":{"scripts":[file]}}).to_string()).unwrap();
            Extension::read(root)
        };
        assert!(background("../unused.js").is_err());
        assert!(background("https://example.test/other.js").is_err());
        assert!(background("unused.js")
            .unwrap()
            .popup
            .unwrap()
            .files
            .contains_key("unused.js"));
        for path in [
            "../outside.html",
            "https://example.test/index.html",
            "/etc/passwd",
            "C:/Users/page.html",
        ] {
            fs::write(root.join("manifest.json"), serde_json::json!({"manifest_version":2,"name":"Panel","version":"1","browser_action":{"default_popup":path}}).to_string()).unwrap();
            assert!(Extension::read(root).is_err(), "{path}");
        }
    }

    #[test]
    fn content_scripts_are_limited_to_the_selected_sites_and_folder() {
        let id = "abcdefghijklmnopabcdefghijklmnop";
        assert_eq!(
            store_id(&format!(
                "https://chromewebstore.google.com/detail/name/{id}?hl=en"
            ))
            .as_deref(),
            Some(id)
        );
        assert!(store_id(&format!("https://example.org/detail/name/{id}")).is_none());
        let page = Url::parse("https://a.example.org/sub/page?q=1").unwrap();
        assert!(matches("https://*.example.org/sub/*", &page));
        assert!(!matches("https://*.example.org/private/*", &page));
        assert!(!matches(
            "https://*.example.org/*",
            &Url::parse("https://evilexample.org").unwrap()
        ));
        assert!(!matches("<all_urls>", &Url::parse("bun://newtab").unwrap()));
        let path = tempfile::tempdir().unwrap();
        fs::write(path.path().join("manifest.json"),r#"{"manifest_version":3,"name":"X","version":"1","content_scripts":[{"matches":["<all_urls>"],"js":["../file.js"]}]}"#).unwrap();
        assert!(Extension::read(path.path()).is_err());
    }
}
