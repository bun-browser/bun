//! Ad and tracker blocking powered by `adblock-rust` (the engine behind
//! Brave's shields).
//!
//! * **Network filtering** ([`decide`]): checked on CEF's IO thread for every
//!   subresource request before it is loaded. Applies blocking rules,
//!   `$redirect` resources (noop stubs) and `$removeparam` rewrites.
//! * **Cosmetic filtering** ([`cosmetic_bundle`], [`cosmetic_bootstrap_script`]):
//!   URL-specific CSS, generic class/id rules, procedural/action filters
//!   (`:has-text`, `:upward`, `:style`, `:remove`, ...) and scriptlet
//!   injections (`##+js(...)`), evaluated by a small JS runtime in the page.
//!
//! The filter lists (`lists/*.txt`) and the scriptlet/redirect resource bundle
//! (`lists/resources.json`) are read from the lists directory next to the
//! bundle (or the source-tree `lists/` directory). They are compiled on a
//! background thread; until the engine is ready every request passes through.

use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::Instant;

use adblock::lists::ParseOptions;
use adblock::request::Request;
use adblock::resources::Resource;
use adblock::{Engine, FilterSet};
use cef::ResourceType;
use serde::Serialize;

use super::host::host_log;

pub struct Adblock {
    engine: Engine,
    /// Number of enabled filter lists (including "My filters" and custom).
    lists: usize,
    /// Total size of the loaded rule text in bytes.
    bytes: usize,
    /// Number of scriptlet/redirect resources loaded from `resources.json`.
    resources: usize,
}

static ENGINE: RwLock<Option<Arc<Adblock>>> = RwLock::new(None);
/// Lists directory the engine was initialised with (for later reloads).
static LISTS_DIR: RwLock<Option<PathBuf>> = RwLock::new(None);

fn engine() -> Option<Arc<Adblock>> {
    ENGINE.read().ok().and_then(|guard| guard.clone())
}

/// Directory with the bundled filter lists and `resources.json`.
pub fn lists_dir() -> Option<PathBuf> {
    LISTS_DIR.read().ok().and_then(|guard| guard.clone())
}

/// Rebuilds the engine with new settings using the previously initialised
/// lists directory.
pub fn reload_with(disabled: Vec<String>, custom_filters: String, extra_lists: Vec<String>) {
    let Some(dir) = lists_dir() else {
        return;
    };
    reload(
        dir,
        ShieldLists {
            disabled,
            custom_filters,
            extra_lists,
        },
    );
}

fn debug_logging() -> bool {
    super::dev_hooks_enabled() && std::env::var_os("BAM_ADBLOCK_LOG").is_some()
}

/// Which filter lists are enabled and which extra filter rules to apply.
#[derive(Debug, Clone, Default)]
pub struct ShieldLists {
    /// List file names (e.g. `easylist.txt`) that the user disabled.
    pub disabled: Vec<String>,
    /// The user's own filter rules ("My filters"), one per line.
    pub custom_filters: String,
    /// Extra pre-fetched custom list texts (one entry per list).
    pub extra_lists: Vec<String>,
}

/// Metadata of one bundled filter list, shown in the Shield settings UI.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListInfo {
    /// File name inside the lists directory (stable identifier).
    pub file: String,
    pub title: String,
    pub hint: String,
}

fn list_meta(file: &str) -> (String, String) {
    let stem = file.strip_suffix(".txt").unwrap_or(file);
    let known = [
        ("easylist", "EasyList", "Main ad-blocking rules for most sites"),
        ("easyprivacy", "EasyPrivacy", "Tracking, analytics and spyware"),
        ("ubo-filters", "uBlock Origin filters", "Extra ad rules from uBO"),
        ("ubo-privacy", "uBlock Origin privacy", "Extra privacy rules from uBO"),
        ("ubo-quick-fixes", "uBlock Origin quick fixes", "Temporary fixes for broken sites"),
        ("ubo-unbreak", "uBlock Origin unbreak", "Exceptions that prevent site breakage"),
    ];
    for (key, title, hint) in known {
        if stem == key || file == key {
            return (title.to_string(), hint.to_string());
        }
    }
    (stem.to_string(), "Custom filter list".to_string())
}

/// All `*.txt` filter lists found in `dir`, sorted by file name.
pub fn list_files(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| {
            path.extension()
                .map(|ext| ext.eq_ignore_ascii_case("txt"))
                .unwrap_or(false)
        })
        .collect();
    files.sort();
    files
}

/// Catalogue of the bundled filter lists for the settings UI.
pub fn list_catalog(dir: &Path) -> Vec<ListInfo> {
    list_files(dir)
        .into_iter()
        .filter_map(|path| {
            let file = path.file_name()?.to_string_lossy().to_string();
            let (title, hint) = list_meta(&file);
            Some(ListInfo { file, title, hint })
        })
        .collect()
}

/// Starts loading and compiling the filter lists on a background thread.
/// Never blocks startup; errors are logged and the browser runs without
/// blocking.
pub fn init(lists_dir: PathBuf, config: ShieldLists) {
    let started = Instant::now();
    if let Ok(mut guard) = LISTS_DIR.write() {
        *guard = Some(lists_dir.clone());
    }
    let spawn = std::thread::Builder::new()
        .name("bam-adblock".to_string())
        .spawn(move || match build_engine(&lists_dir, &config) {
            Ok(adblock) => {
                let summary = format!(
                    "{} lists, {} KB of rules, {} resources",
                    adblock.lists,
                    adblock.bytes / 1024,
                    adblock.resources
                );
                if let Ok(mut guard) = ENGINE.write() {
                    *guard = Some(Arc::new(adblock));
                }
                host_log(&format!(
                    "adblock ready: {summary} ({} ms)",
                    started.elapsed().as_millis()
                ));
            }
            Err(err) => host_log(&format!("adblock disabled: {err}")),
        });
    if let Err(err) = spawn {
        host_log(&format!("adblock thread failed: {err}"));
    }
}

/// Rebuilds the engine with a new list configuration (toggled lists, edited
/// "My filters", refreshed custom lists) and atomically swaps it in.
pub fn reload(lists_dir: PathBuf, config: ShieldLists) {
    let started = Instant::now();
    let spawn = std::thread::Builder::new()
        .name("bam-adblock-reload".to_string())
        .spawn(move || match build_engine(&lists_dir, &config) {
            Ok(adblock) => {
                let summary = format!(
                    "{} lists, {} KB of rules, {} resources",
                    adblock.lists,
                    adblock.bytes / 1024,
                    adblock.resources
                );
                if let Ok(mut guard) = ENGINE.write() {
                    *guard = Some(Arc::new(adblock));
                }
                host_log(&format!(
                    "adblock reloaded: {summary} ({} ms)",
                    started.elapsed().as_millis()
                ));
            }
            Err(err) => host_log(&format!("adblock reload failed: {err}")),
        });
    if let Err(err) = spawn {
        host_log(&format!("adblock reload thread failed: {err}"));
    }
}

fn build_engine(dir: &Path, config: &ShieldLists) -> Result<Adblock, String> {
    let files = list_files(dir);
    if files.is_empty() && config.extra_lists.is_empty() && config.custom_filters.trim().is_empty()
    {
        return Err(format!("no *.txt filter lists in {}", dir.display()));
    }

    let mut set = FilterSet::new(false);
    let mut bytes = 0usize;
    let mut lists = 0usize;
    for path in &files {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        if config.disabled.iter().any(|disabled| disabled == &name) {
            continue;
        }
        match std::fs::read_to_string(path) {
            Ok(text) => {
                bytes += text.len();
                set.add_filter_list(text, ParseOptions::default());
                lists += 1;
            }
            Err(err) => host_log(&format!("skip filter list {}: {err}", path.display())),
        }
    }
    for extra in &config.extra_lists {
        if !extra.trim().is_empty() {
            bytes += extra.len();
            set.add_filter_list(extra.clone(), ParseOptions::default());
            lists += 1;
        }
    }
    if !config.custom_filters.trim().is_empty() {
        bytes += config.custom_filters.len();
        set.add_filter_list(config.custom_filters.clone(), ParseOptions::default());
        lists += 1;
    }

    let mut engine = Engine::new_with_filter_set(set);
    let resources = load_resources(dir);
    let resource_count = resources.len();
    engine.use_resources(resources);
    Ok(Adblock {
        engine,
        lists,
        bytes,
        resources: resource_count,
    })
}

fn load_resources(dir: &Path) -> Vec<Resource> {
    let path = dir.join("resources.json");
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Vec::new();
    };
    match serde_json::from_str::<Vec<Resource>>(&text) {
        Ok(resources) => resources,
        Err(err) => {
            host_log(&format!("adblock resources invalid: {err}"));
            Vec::new()
        }
    }
}

/// CEF resource type -> adblock-rust request type name.
fn request_type_name(resource_type: ResourceType) -> &'static str {
    if resource_type == ResourceType::MAIN_FRAME {
        "document"
    } else if resource_type == ResourceType::SUB_FRAME {
        "subdocument"
    } else if resource_type == ResourceType::STYLESHEET {
        "stylesheet"
    } else if resource_type == ResourceType::SCRIPT {
        "script"
    } else if resource_type == ResourceType::IMAGE || resource_type == ResourceType::FAVICON {
        "image"
    } else if resource_type == ResourceType::FONT_RESOURCE {
        "font"
    } else if resource_type == ResourceType::MEDIA {
        "media"
    } else if resource_type == ResourceType::XHR {
        "xhr"
    } else if resource_type == ResourceType::PING {
        "ping"
    } else if resource_type == ResourceType::OBJECT {
        "object"
    } else {
        "other"
    }
}

/// What to do with a network request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    Allow,
    /// Cancel the request.
    Block,
    /// Load this URL instead (`$redirect=noopjs` etc. — a `data:` URL).
    Redirect(String),
    /// Replace the request URL (`$removeparam`).
    Rewrite(String),
}

/// Decides what to do with `url` (requested by the document/frame at
/// `page_url`). Safe to call from any thread; allows everything while the
/// engine is loading.
pub fn decide(url: &str, page_url: &str, resource_type: ResourceType) -> Decision {
    let Some(adblock) = engine() else {
        return Decision::Allow;
    };
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Decision::Allow;
    }
    let request_type = request_type_name(resource_type);
    let Ok(request) = Request::new(url, page_url, request_type, "GET") else {
        return Decision::Allow;
    };
    let result = adblock.engine.check_network_request(&request);
    let decision = if let Some(redirect) = result.redirect {
        Decision::Redirect(redirect)
    } else if result.should_block() {
        Decision::Block
    } else if let Some(rewritten) = result.rewritten_url {
        Decision::Rewrite(rewritten)
    } else {
        Decision::Allow
    };
    if !matches!(decision, Decision::Allow) && debug_logging() {
        let kind = match &decision {
            Decision::Allow => "allow",
            Decision::Block => "block",
            Decision::Redirect(_) => "redirect",
            Decision::Rewrite(_) => "rewrite",
        };
        host_log(&format!(
            "adblock: {kind} [{request_type}] {url} (page {page_url})"
        ));
    }
    decision
}

/// Cosmetic filtering data for one page snapshot, sent to the page bootstrap
/// script as JSON.
#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CosmeticBundle {
    /// CSS rules hiding plain selectors.
    pub css: String,
    /// JSON-encoded procedural/action filters (`ProceduralOrActionFilter`).
    pub procedural: Vec<String>,
    /// True when generic class/id rules are disabled for this page.
    pub generichide: bool,
}

/// Builds the cosmetic bundle for `page_url`: URL-specific selectors, generic
/// class/id selectors for the tokens present in the DOM, and procedural
/// filters.
pub fn cosmetic_bundle(page_url: &str, classes: &[String], ids: &[String]) -> CosmeticBundle {
    let Some(adblock) = engine() else {
        return CosmeticBundle::default();
    };
    let resources = adblock.engine.url_cosmetic_resources(page_url);

    let mut selectors: Vec<String> = resources.hide_selectors.iter().cloned().collect();
    let mut generic_count = 0usize;
    if !resources.generichide && !(classes.is_empty() && ids.is_empty()) {
        let generic = adblock.engine.hidden_class_id_selectors(
            classes.iter().map(|class| class.as_str()),
            ids.iter().map(|id| id.as_str()),
            &resources.exceptions,
        );
        generic_count = generic.len();
        selectors.extend(generic);
    }
    if debug_logging() {
        host_log(&format!(
            "cosmetic: page={page_url} generichide={} hide={} exceptions={} procedural={} scriptlets={} classes={} ids={} generic={generic_count}",
            resources.generichide,
            resources.hide_selectors.len(),
            resources.exceptions.len(),
            resources.procedural_actions.len(),
            if resources.injected_script.is_empty() { 0 } else { 1 },
            classes.len(),
            ids.len()
        ));
    }
    selectors.sort();
    selectors.dedup();
    let mut css = String::new();
    for selector in selectors {
        css.push_str(&selector);
        css.push_str("{display:none!important}\n");
    }
    let mut procedural: Vec<String> = resources.procedural_actions.into_iter().collect();
    procedural.sort();
    CosmeticBundle {
        css,
        procedural,
        generichide: resources.generichide,
    }
}

/// Scriptlet code (`##+js(...)` rules) for `page_url`, evaluated once per
/// document before the cosmetic bootstrap runs. Empty when the shield is not
/// available or no scriptlets match.
pub fn page_scriptlets(page_url: &str) -> String {
    let Some(adblock) = engine() else {
        return String::new();
    };
    let resources = adblock.engine.url_cosmetic_resources(page_url);
    resources.injected_script
}

/// Interactive element picker ("Block element..."): highlights the element
/// under the cursor, on click hides it and sends a `host##selector` cosmetic
/// rule to the browser process (validated against `token`).
pub fn element_picker_script(token: &str, hostname: &str) -> String {
    let token_js = serde_json::to_string(token).unwrap_or_else(|_| "\"\"".to_string());
    let host_js = serde_json::to_string(hostname).unwrap_or_else(|_| "\"\"".to_string());
    format!(
        r#"(function () {{
  if (window.__bamPicker && window.__bamPicker.cancel) {{ try {{ window.__bamPicker.cancel(); }} catch (e) {{}} }}
  var TOKEN = {token_js};
  var HOST = {host_js};
  var box = document.createElement('div');
  box.style.cssText = 'position:fixed;z-index:2147483646;pointer-events:none;border:2px solid #4c9aff;background:rgba(76,154,255,0.18);border-radius:8px;display:none;';
  var tip = document.createElement('div');
  tip.style.cssText = 'position:fixed;z-index:2147483647;pointer-events:none;background:#111827;color:#fff;font:12px/1.4 system-ui,sans-serif;padding:4px 8px;border-radius:10px;box-shadow:0 4px 14px rgba(0,0,0,.4);max-width:70vw;white-space:nowrap;overflow:hidden;text-overflow:ellipsis;display:none;';
  (document.documentElement || document.body).appendChild(box);
  (document.documentElement || document.body).appendChild(tip);
  var current = null;
  function cleanup() {{
    document.removeEventListener('mousemove', onMove, true);
    document.removeEventListener('click', onClick, true);
    document.removeEventListener('keydown', onKey, true);
    document.removeEventListener('contextmenu', onCtx, true);
    document.removeEventListener('mousedown', onBlock, true);
    document.removeEventListener('mouseup', onBlock, true);
    document.removeEventListener('pointerdown', onBlock, true);
    document.removeEventListener('pointerup', onBlock, true);
    try {{ box.remove(); tip.remove(); }} catch (e) {{}}
    window.__bamPicker = null;
  }}
  function esc(v) {{ try {{ return CSS.escape(v); }} catch (e) {{ return String(v).replace(/[^A-Za-z0-9_-]/g, '\\$&'); }} }}
  function cssPath(el) {{
    if (!el || el.nodeType !== 1) return '';
    if (el.id && /^[A-Za-z][\w-]*$/.test(el.id)) {{
      var idSel = '#' + esc(el.id);
      try {{ if (document.querySelectorAll(idSel).length === 1) return idSel; }} catch (e) {{}}
    }}
    var parts = [];
    var cur = el;
    for (var depth = 0; depth < 6 && cur && cur.nodeType === 1 && cur !== document.documentElement; depth++) {{
      if (cur.id && /^[A-Za-z][\w-]*$/.test(cur.id)) {{
        var s = '#' + esc(cur.id);
        try {{ if (document.querySelectorAll(s).length === 1) {{ parts.unshift(s); break; }} }} catch (e) {{}}
      }}
      var seg = cur.tagName.toLowerCase();
      var cls = [];
      if (cur.classList) {{
        for (var i = 0; i < cur.classList.length && cls.length < 2; i++) {{
          var c = cur.classList[i];
          if (/^[A-Za-z_-][\w-]*$/.test(c) && c.length <= 32) cls.push(esc(c));
        }}
      }}
      if (cls.length) seg += '.' + cls.join('.');
      var parent = cur.parentElement;
      if (parent) {{
        var same = [];
        for (var j = 0; j < parent.children.length; j++) {{
          if (parent.children[j].tagName === cur.tagName) same.push(parent.children[j]);
        }}
        if (same.length > 1) seg += ':nth-of-type(' + (same.indexOf(cur) + 1) + ')';
      }}
      parts.unshift(seg);
      if (!parent || parent === document.body || parent === document.documentElement) break;
      cur = parent;
    }}
    var path = parts.join(' > ');
    try {{
      var found = document.querySelectorAll(path);
      for (var k = 0; k < found.length; k++) if (found[k] === el) return path;
    }} catch (e) {{}}
    return path;
  }}
  function onMove(e) {{
    var el = document.elementFromPoint(e.clientX, e.clientY);
    if (!el || el === box || el === tip) return;
    current = el;
    var r = el.getBoundingClientRect();
    box.style.display = 'block';
    box.style.left = r.left + 'px';
    box.style.top = r.top + 'px';
    box.style.width = r.width + 'px';
    box.style.height = r.height + 'px';
    tip.textContent = HOST + '##' + cssPath(el);
    tip.style.display = 'block';
    var ty = r.bottom + 8;
    if (ty + 24 > window.innerHeight) ty = Math.max(4, r.top - 28);
    tip.style.left = Math.max(4, Math.min(r.left, window.innerWidth - 280)) + 'px';
    tip.style.top = ty + 'px';
  }}
  function onBlock(e) {{
    if (e.type === 'mousedown' || e.type === 'pointerdown') {{
      // Let the click handler finish the pick, but keep page handlers out.
      e.preventDefault();
      e.stopPropagation();
      e.stopImmediatePropagation();
    }} else {{
      e.preventDefault();
    }}
  }}
  function onClick(e) {{
    e.preventDefault();
    e.stopPropagation();
    e.stopImmediatePropagation();
    if (!current) return;
    var el = current;
    var selector = cssPath(el);
    var rule = HOST + '##' + selector;
    try {{ el.style.setProperty('display', 'none', 'important'); }} catch (err) {{}}
    if (typeof window.cefQuery === 'function') {{
      window.cefQuery({{
        request: JSON.stringify({{ type: 'addFilter', token: TOKEN, rule: rule }}),
        onSuccess: function () {{}},
        onFailure: function () {{}}
      }});
    }}
    tip.textContent = 'Blocked: ' + rule;
    box.style.borderColor = '#22c55e';
    box.style.background = 'rgba(34,197,94,0.2)';
    document.removeEventListener('mousemove', onMove, true);
    document.removeEventListener('click', onClick, true);
    setTimeout(cleanup, 900);
  }}
  function onKey(e) {{
    if (e.key === 'Escape') {{
      e.preventDefault();
      e.stopPropagation();
      e.stopImmediatePropagation();
      cleanup();
    }}
  }}
  function onCtx(e) {{
    e.preventDefault();
    e.stopPropagation();
    e.stopImmediatePropagation();
  }}
  document.addEventListener('mousemove', onMove, true);
  document.addEventListener('click', onClick, true);
  document.addEventListener('keydown', onKey, true);
  document.addEventListener('contextmenu', onCtx, true);
  document.addEventListener('mousedown', onBlock, true);
  document.addEventListener('mouseup', onBlock, true);
  document.addEventListener('pointerdown', onBlock, true);
  document.addEventListener('pointerup', onBlock, true);
  box.style.display = 'block';
  box.style.left = '8px';
  box.style.top = '8px';
  box.style.width = '0px';
  box.style.height = '0px';
  box.style.display = 'none';
  tip.textContent = 'Click an element to block it · Esc to cancel';
  tip.style.display = 'block';
  tip.style.left = '12px';
  tip.style.top = '12px';
  window.__bamPicker = {{ cancel: cleanup }};
}})();"#
    )
}

/// Script injected at the end of loading (when the shield is active for the
/// page). It collects the document's class names and ids, asks the browser
/// process for the cosmetic bundle via `cefQuery` (`CosmeticHandler` in
/// `bridge.rs`), applies the CSS, evaluates procedural filters
/// (`:has-text`, `:upward`, `:xpath`, `:style`, `:remove`, ...) and keeps
/// re-querying when the DOM changes.
pub fn cosmetic_bootstrap_script() -> &'static str {
    r#"(function () {
  if (window.__bamCosmetic) return;
  window.__bamCosmetic = true;
  var style = null;
  var seenClasses = Object.create(null);
  var seenIds = Object.create(null);
  var lastKey = '';
  var timer = null;
  var procKeys = Object.create(null);
  var procTimer = null;
  var MAX_TOKENS = 6000;

  function ensureStyle() {
    if (style && style.isConnected) return style;
    style = document.getElementById('bam-cosmetic');
    if (!style) {
      style = document.createElement('style');
      style.id = 'bam-cosmetic';
      (document.head || document.documentElement).appendChild(style);
    }
    return style;
  }

  function scan(root) {
    try {
      var nodes = root.querySelectorAll ? root.querySelectorAll('*') : [];
      var count = 0;
      for (var i = 0; i < nodes.length; i++) {
        var el = nodes[i];
        if (el.classList) {
          for (var j = 0; j < el.classList.length; j++) {
            if (count++ > MAX_TOKENS) return;
            seenClasses[el.classList[j]] = 1;
          }
        }
        if (el.id) {
          if (count++ > MAX_TOKENS) return;
          seenIds[el.id] = 1;
        }
      }
    } catch (e) {}
  }

  function schedule() {
    if (timer) return;
    timer = setTimeout(function () {
      timer = null;
      query();
    }, 120);
  }

  function query() {
    var classes = Object.keys(seenClasses);
    var ids = Object.keys(seenIds);
    var key = classes.length + ':' + ids.length;
    if (key === lastKey) return;
    lastKey = key;
    if (typeof window.cefQuery !== 'function') return;
    window.cefQuery({
      request: JSON.stringify({ type: 'cosmetic', classes: classes, ids: ids }),
      onSuccess: function (response) {
        try { apply(JSON.parse(response)); } catch (e) {}
      },
      onFailure: function () {}
    });
  }

  function apply(bundle) {
    if (typeof bundle.css === 'string') {
      ensureStyle().textContent = bundle.css;
    }
    if (bundle.procedural && bundle.procedural.length) {
      for (var i = 0; i < bundle.procedural.length; i++) {
        var raw = bundle.procedural[i];
        if (procKeys[raw]) continue;
        try {
          var parsed = JSON.parse(raw);
          if (parsed && parsed.selector && parsed.selector.length) {
            procKeys[raw] = parsed;
          }
        } catch (e) {}
      }
      scheduleProcedural();
    }
  }

  function regexFrom(arg) {
    var m = /^\/([\s\S]*)\/([a-z]*)$/.exec(arg);
    if (!m) return null;
    try {
      var flags = m[2];
      if (flags.indexOf('i') === -1) flags += 'i';
      return new RegExp(m[1], flags);
    } catch (e) {
      return null;
    }
  }

  function textMatch(el, arg) {
    var text = el.textContent || '';
    var re = regexFrom(arg);
    if (re) return re.test(text);
    return text.toLowerCase().indexOf(String(arg).toLowerCase()) !== -1;
  }

  function matchesAttr(el, arg) {
    var eq = arg.indexOf('=');
    var name = (eq === -1 ? arg : arg.slice(0, eq)).trim();
    if (name.charAt(0) === '[' && name.charAt(name.length - 1) === ']') {
      name = name.slice(1, -1).trim();
    }
    if (!el.hasAttribute(name)) return false;
    if (eq === -1) return true;
    var want = arg.slice(eq + 1).trim().replace(/^['"]|['"]$/g, '');
    var val = el.getAttribute(name) || '';
    var re = regexFrom(want);
    if (re) return re.test(val);
    return val === want;
  }

  function cssMatch(el, arg, pseudo) {
    var idx = arg.indexOf(':');
    if (idx === -1) return false;
    var prop = arg.slice(0, idx).trim();
    var want = arg.slice(idx + 1).trim();
    var cs;
    try { cs = getComputedStyle(el, pseudo); } catch (e) { return false; }
    var val = cs.getPropertyValue(prop);
    if (!val && cs[prop]) val = String(cs[prop]);
    if (want === '') return val !== '' && val !== 'none' && val !== 'auto';
    var re = regexFrom(want);
    if (re) { re.lastIndex = 0; return re.test(val); }
    var plain = want.replace(/^['"]|['"]$/g, '');
    if (plain === val) return true;
    if (/^-?[\d.]+(px|em|rem|%)?$/.test(plain) && parseFloat(plain) === parseFloat(val)) return true;
    return false;
  }

  function all(selector, root) {
    try { return Array.prototype.slice.call((root || document).querySelectorAll(selector)); }
    catch (e) { return []; }
  }

  function relAll(selector, root) {
    var sel = String(selector).trim();
    if (sel.charAt(0) === '>') sel = ':scope ' + sel;
    return all(sel, root);
  }

  function xpath(expr, context) {
    var out = [];
    try {
      var doc = (context && context.ownerDocument) || document;
      var res = doc.evaluate(expr, context || doc, null, XPathResult.ORDERED_NODE_SNAPSHOT_TYPE, null);
      for (var i = 0; i < res.snapshotLength; i++) {
        var node = res.snapshotItem(i);
        if (node && node.nodeType === 1) out.push(node);
      }
    } catch (e) {}
    return out;
  }

  function evalFilter(filter) {
    var ops = filter.selector || [];
    if (!ops.length) return [];
    var elems = [];
    var i = 0;
    var first = ops[0];
    if (first.type === 'css-selector') {
      elems = all(first.arg);
      i = 1;
    } else if (first.type === 'xpath') {
      elems = xpath(first.arg, document);
      i = 1;
    } else {
      return [];
    }
    for (; i < ops.length; i++) {
      var op = ops[i];
      var arg = op.arg === undefined || op.arg === null ? '' : String(op.arg);
      var next = [];
      var k;
      if (op.type === 'css-selector') {
        for (k = 0; k < elems.length; k++) next = next.concat(relAll(arg, elems[k]));
        elems = next;
      } else if (op.type === 'has-text') {
        elems = elems.filter(function (el) { return textMatch(el, arg); });
      } else if (op.type === 'min-text-length') {
        var min = parseInt(arg, 10) || 0;
        elems = elems.filter(function (el) { return (el.textContent || '').trim().length >= min; });
      } else if (op.type === 'upward') {
        var trimmed = arg.trim();
        for (k = 0; k < elems.length; k++) {
          var el = elems[k];
          if (/^\d+$/.test(trimmed)) {
            var cur = el;
            var n = parseInt(trimmed, 10);
            for (var u = 0; u < n && cur; u++) cur = cur.parentElement;
            if (cur) next.push(cur);
          } else {
            var p = el.parentElement;
            while (p) {
              var hit = false;
              try { hit = p.matches(arg); } catch (e) {}
              if (hit) { next.push(p); break; }
              p = p.parentElement;
            }
          }
        }
        elems = next;
      } else if (op.type === 'matches-attr') {
        elems = elems.filter(function (el) { return matchesAttr(el, arg); });
      } else if (op.type === 'matches-css') {
        elems = elems.filter(function (el) { return cssMatch(el, arg, null); });
      } else if (op.type === 'matches-css-before') {
        elems = elems.filter(function (el) { return cssMatch(el, arg, '::before'); });
      } else if (op.type === 'matches-css-after') {
        elems = elems.filter(function (el) { return cssMatch(el, arg, '::after'); });
      } else if (op.type === 'matches-path') {
        var re = regexFrom(arg) || new RegExp(arg);
        if (!re.test(location.pathname + location.search)) elems = [];
      } else if (op.type === 'xpath') {
        for (k = 0; k < elems.length; k++) next = next.concat(xpath(arg, elems[k]));
        elems = next;
      }
    }
    return elems;
  }

  function applyAction(el, action) {
    if (!el || el.nodeType !== 1) return;
    if (!action) {
      try { el.style.setProperty('display', 'none', 'important'); } catch (e) {}
      return;
    }
    if (action.type === 'remove') {
      try { if (el.parentNode) el.parentNode.removeChild(el); } catch (e) {}
    } else if (action.type === 'style') {
      try { el.style.cssText += ';' + action.arg; } catch (e) {}
    } else if (action.type === 'remove-attr') {
      try { el.removeAttribute(action.arg); } catch (e) {}
    } else if (action.type === 'remove-class') {
      try { el.classList.remove(action.arg); } catch (e) {}
    }
  }

  function runProcedural() {
    procTimer = null;
    var keys = Object.keys(procKeys);
    if (!keys.length) return;
    for (var i = 0; i < keys.length; i++) {
      var key = keys[i];
      var filter = procKeys[key];
      var matched;
      try { matched = evalFilter(filter); } catch (e) { matched = []; }
      for (var j = 0; j < matched.length; j++) {
        var el = matched[j];
        try {
          el.__bamProc = el.__bamProc || {};
          if (el.__bamProc[key]) continue;
          el.__bamProc[key] = 1;
          applyAction(el, filter.action);
        } catch (e) {}
      }
    }
  }

  function scheduleProcedural() {
    if (procTimer) return;
    procTimer = setTimeout(runProcedural, 80);
  }

  function start() {
    scan(document);
    query();
    try {
      var observer = new MutationObserver(function (mutations) {
        var needScan = false;
        for (var i = 0; i < mutations.length; i++) {
          var m = mutations[i];
          if (m.type === 'childList') { needScan = true; break; }
          if (m.type === 'attributes' && (m.attributeName === 'class' || m.attributeName === 'id')) {
            needScan = true; break;
          }
        }
        if (needScan) {
          scan(document);
          schedule();
          scheduleProcedural();
        }
      });
      var root = document.documentElement || document;
      observer.observe(root, {
        subtree: true,
        childList: true,
        attributes: true,
        attributeFilter: ['class', 'id']
      });
    } catch (e) {}
  }

  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', start, { once: true });
  } else {
    start();
  }
  if (document.readyState === 'loading') {
    setTimeout(function () { scan(document); schedule(); scheduleProcedural(); }, 0);
  }
})();"#
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_engine(rules: &str) -> Engine {
        let mut set = FilterSet::new(false);
        set.add_filter_list(rules.to_string(), ParseOptions::default());
        let mut engine = Engine::new_with_filter_set(set);
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../lists");
        engine.use_resources(load_resources(&dir));
        engine
    }

    #[test]
    fn network_rules_block_redirect_and_removeparam() {
        let engine = test_engine(
            "||example.com^\n\
             /ads/data.json\n\
             /ads/banner.js$script,redirect=noopjs\n\
             /track.js$removeparam=utm_source\n",
        );
        let page = "http://127.0.0.1:8765/shield.html";
        let blocked = engine.check_network_request(
            &Request::new("http://127.0.0.1:8765/ads/data.json", page, "xhr", "GET").unwrap(),
        );
        assert!(blocked.should_block(), "{blocked:?}");
        let host_block = engine.check_network_request(
            &Request::new("https://example.com/a.js", page, "script", "GET").unwrap(),
        );
        assert!(host_block.should_block(), "{host_block:?}");
        let redirect = engine.check_network_request(
            &Request::new("http://127.0.0.1:8765/ads/banner.js", page, "script", "GET").unwrap(),
        );
        assert!(
            redirect.redirect.as_deref().map(|r| r.starts_with("data:")).unwrap_or(false),
            "{redirect:?}"
        );
        // `$removeparam` applies to document/subdocument/xhr requests.
        let req = Request::new(
            "http://127.0.0.1:8765/track.js?utm_source=bamtest",
            page,
            "xhr",
            "GET",
        )
        .unwrap();
        let rewrite = engine.check_network_request(&req);
        assert_eq!(
            rewrite.rewritten_url.as_deref(),
            Some("http://127.0.0.1:8765/track.js")
        );
    }

    #[test]
    fn scriptlets_and_procedural_filters_resolve() {
        let engine = test_engine(
            "127.0.0.1##.ad-banner\n\
             127.0.0.1##div.promo:has-text(Sponsored)\n\
             127.0.0.1##.styled:style(background-color: rgb(255, 0, 0))\n\
             127.0.0.1##+js(set-constant, adsEnabled, false)\n",
        );
        let resources = engine.url_cosmetic_resources("http://127.0.0.1:8765/shield.html");
        assert!(resources.hide_selectors.contains(".ad-banner"), "{resources:?}");
        assert!(!resources.hide_selectors.iter().any(|s| s.contains("has-text")), "{resources:?}");
        assert_eq!(resources.procedural_actions.len(), 2, "{resources:?}");
        assert!(
            resources.procedural_actions.iter().any(|p| p.contains("has-text")),
            "{resources:?}"
        );
        assert!(
            resources.injected_script.contains("bamSetConstant("),
            "{}",
            resources.injected_script
        );
    }
}
