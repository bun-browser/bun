//! Ad and tracker blocking powered by `adblock-rust` (the engine behind
//! Brave's shields).
//!
//! * **Network filtering** ([`should_block`]): checked on CEF's IO thread for
//!   every subresource request before it is loaded.
//! * **Cosmetic filtering** ([`cosmetic_injection_script`]): a `<style>`
//!   injection built on the UI thread when a page finishes loading, hiding
//!   elements matched by the lists' selectors.
//!
//! The filter lists (`lists/*.txt` next to the bundle, or the `lists/`
//! directory in the source tree) are parsed on a background thread right
//! after startup; until the engine is ready every request passes through.

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::Instant;

use adblock::lists::ParseOptions;
use adblock::request::Request;
use adblock::{Engine, FilterSet};
use cef::ResourceType;

use super::host::host_log;

pub struct Adblock {
    engine: Engine,
}

static ENGINE: OnceLock<Arc<Adblock>> = OnceLock::new();

/// Starts loading and compiling the filter lists on a background thread.
/// Never blocks startup; errors are logged and the browser runs without
/// blocking.
pub fn init(lists_dir: PathBuf) {
    let started = Instant::now();
    let spawn = std::thread::Builder::new()
        .name("bam-adblock".to_string())
        .spawn(move || match load_engine(&lists_dir) {
            Ok((adblock, lists, bytes)) => {
                let _ = ENGINE.set(Arc::new(adblock));
                host_log(&format!(
                    "adblock ready: {lists} lists, {} KB of rules, {} ms",
                    bytes / 1024,
                    started.elapsed().as_millis()
                ));
            }
            Err(err) => host_log(&format!("adblock disabled: {err}")),
        });
    if let Err(err) = spawn {
        host_log(&format!("adblock thread failed: {err}"));
    }
}

fn load_engine(dir: &Path) -> Result<(Adblock, usize, usize), String> {
    let entries =
        std::fs::read_dir(dir).map_err(|err| format!("cannot read {}: {err}", dir.display()))?;
    let mut files: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| {
            path.extension()
                .map(|ext| ext.eq_ignore_ascii_case("txt"))
                .unwrap_or(false)
        })
        .collect();
    files.sort();
    if files.is_empty() {
        return Err(format!("no *.txt filter lists in {}", dir.display()));
    }

    let mut set = FilterSet::new(false);
    let mut bytes = 0usize;
    let mut lists = 0usize;
    for path in &files {
        match std::fs::read_to_string(path) {
            Ok(text) => {
                bytes += text.len();
                set.add_filter_list(text, ParseOptions::default());
                lists += 1;
            }
            Err(err) => host_log(&format!("skip filter list {}: {err}", path.display())),
        }
    }
    let engine = Engine::new_with_filter_set(set);
    Ok((Adblock { engine }, lists, bytes))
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

/// True when `url` (requested by the document/frame at `page_url`) matches a
/// blocking rule and must be cancelled. Safe to call from any thread; returns
/// `false` while the engine is still loading.
pub fn should_block(url: &str, page_url: &str, resource_type: ResourceType) -> bool {
    let Some(adblock) = ENGINE.get() else {
        return false;
    };
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return false;
    }
    let request_type = request_type_name(resource_type);
    let blocked = match Request::new(url, page_url, request_type, "GET") {
        Ok(request) => adblock.engine.check_network_request(&request).should_block(),
        Err(_) => false,
    };
    // Opt-in diagnostics: `BAM_ADBLOCK_LOG=1` logs every blocked request.
    if blocked && std::env::var_os("BAM_ADBLOCK_LOG").is_some() {
        host_log(&format!("adblock: blocked [{request_type}] {url} (page {page_url})"));
    }
    blocked
}

/// CSS hiding everything the cosmetic filters match on a page: URL-specific
/// selectors plus generic class/id rules (`##.adsbox`, `###ad-banner`, ...)
/// for the classes and ids currently present in the DOM.
///
/// `adblock-rust` keeps generic rules separate from `url_cosmetic_resources`
/// and resolves them from the page's class/id tokens via
/// `hidden_class_id_selectors`, which is why the renderer reports those
/// tokens (see [`cosmetic_bootstrap_script`]).
pub fn cosmetic_css(page_url: &str, classes: &[String], ids: &[String]) -> String {
    let Some(adblock) = ENGINE.get() else {
        return String::new();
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
    if std::env::var_os("BAM_ADBLOCK_LOG").is_some() {
        host_log(&format!(
            "cosmetic_css: page={page_url} generichide={} hide_selectors={} exceptions={} classes={} ids={} generic={generic_count}",
            resources.generichide,
            resources.hide_selectors.len(),
            resources.exceptions.len(),
            classes.len(),
            ids.len()
        ));
    }
    selectors.sort();
    selectors.dedup();
    if selectors.is_empty() {
        return String::new();
    }

    let mut css = String::new();
    for selector in selectors {
        css.push_str(&selector);
        css.push_str("{display:none!important}\n");
    }
    css
}

/// Script injected at the end of loading (when the shield is active for the
/// page). It collects the document's class names and ids, asks the browser
/// process for the matching CSS via `cefQuery` (`CosmeticHandler` in
/// `bridge.rs`) and keeps re-querying when the DOM gains new classes/ids.
pub fn cosmetic_bootstrap_script() -> &'static str {
    r#"(function () {
  if (window.__bamCosmetic) return;
  window.__bamCosmetic = true;
  var style = null;
  var lastKey = '';
  var timer = null;

  function apply(css) {
    if (!css) return;
    if (!style) {
      style = document.createElement('style');
      style.id = 'bam-cosmetic';
      (document.head || document.documentElement).appendChild(style);
    }
    style.textContent = css;
  }

  function query() {
    if (typeof window.cefQuery !== 'function') return;
    var classes = new Set();
    var ids = new Set();
    var nodes = document.querySelectorAll('[class],[id]');
    for (var i = 0; i < nodes.length; i++) {
      var el = nodes[i];
      if (el.id) ids.add(el.id);
      var list = el.classList;
      if (list) for (var j = 0; j < list.length; j++) classes.add(list[j]);
    }
    var classArr = Array.from(classes);
    var idArr = Array.from(ids);
    var key = classArr.join('\u0001') + '\u0002' + idArr.join('\u0001');
    if (key === lastKey) return;
    lastKey = key;
    window.cefQuery({
      request: JSON.stringify({ type: 'cosmetic', classes: classArr, ids: idArr }),
      onSuccess: function (response) { apply(response); },
      onFailure: function () {}
    });
  }

  function schedule() {
    if (timer) return;
    timer = setTimeout(function () { timer = null; query(); }, 350);
  }

  query();
  try {
    new MutationObserver(function (mutations) {
      for (var i = 0; i < mutations.length; i++) {
        var m = mutations[i];
        if (m.type === 'childList' && m.addedNodes && m.addedNodes.length) { schedule(); return; }
        if (m.type === 'attributes') { schedule(); return; }
      }
    }).observe(document.documentElement, {
      childList: true,
      subtree: true,
      attributes: true,
      attributeFilter: ['class', 'id']
    });
  } catch (e) {}
})();"#
}
