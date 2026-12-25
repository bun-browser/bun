use adblock::{request::Request, Engine};
use bun_core::{settings::Settings, url::site_key_of};
use std::{
    collections::HashSet,
    sync::{Arc, OnceLock, RwLock},
};

#[path = "../lists.rs"]
mod lists;
pub use lists::LISTS;

const PACKED: &[(&[u8], &str)] = include!(concat!(env!("OUT_DIR"), "/filters.rs"));
static BUNDLED: [OnceLock<Engine>; LISTS.len()] = [const { OnceLock::new() }; LISTS.len()];

fn bundled(index: usize) -> &'static Engine {
    BUNDLED[index].get_or_init(|| {
        // Only deserialize build-time constants from this exact adblock version.
        // Imported lists always go through the ordinary text parser.
        let bytes = miniz_oxide::inflate::decompress_to_vec(PACKED[index].0)
            .expect("invalid embedded filter compression");
        let mut engine = Engine::default();
        engine.deserialize(&bytes).expect("invalid embedded filter");
        engine
    })
}

pub struct Shield {
    settings: Settings,
    custom: Engine,
    generic: String,
}

impl Shield {
    pub fn new(settings: &Settings, extra: &[&str]) -> Self {
        let (custom, generic) = lists::compile(
            extra
                .iter()
                .copied()
                .chain([settings.custom_filters.as_str()])
                .filter(|text| !text.is_empty()),
        );
        Self {
            settings: settings.clone(),
            custom,
            generic,
        }
    }

    fn engines(&self) -> impl Iterator<Item = (&Engine, &str)> {
        std::iter::once((&self.custom, self.generic.as_str())).chain(
            LISTS
                .iter()
                .enumerate()
                .filter(|(_, (file, _))| !self.settings.disabled_lists.iter().any(|d| d == file))
                .map(|(i, _)| (bundled(i), PACKED[i].1)),
        )
    }

    fn enabled(&self, page: &str) -> bool {
        site_key_of(page).is_some_and(|site| self.settings.shield_enabled_for_site(&site))
    }

    pub fn blocks(&self, url: &str, page: &str, kind: &str) -> bool {
        if kind == "popup" {
            return self.blocks_popup(url, page, true);
        }
        self.blocks_request(url, page, kind, "GET")
    }

    pub(crate) fn blocks_request(&self, url: &str, page: &str, kind: &str, method: &str) -> bool {
        if kind == "document" || !self.enabled(page) || url == page {
            return false;
        }
        Request::new(url, page, kind, method).is_ok_and(|r| self.denied(&r, false))
    }

    pub(crate) fn blocks_popup(&self, url: &str, page: &str, user_initiated: bool) -> bool {
        // An explicit popup exception can also allow an automatic window.
        self.enabled(page)
            && Request::new(url, page, "document", "GET")
                .is_ok_and(|r| self.denied(&r, !user_initiated))
    }

    fn denied(&self, request: &Request, mut denied: bool) -> bool {
        let mut allowed = false;
        for (engine, _) in self.engines() {
            // An exception can live in a different list than its rule.
            let result = engine.check_network_request_subset(request, false, true);
            if result.important {
                return true;
            }
            denied |= result.should_block();
            allowed |= result.exception.is_some();
        }
        denied && !allowed
    }

    pub fn selectors(&self, page: &str) -> Vec<String> {
        let mut selectors = Vec::new();
        self.each_selector(page, |s| selectors.push(s.to_owned()));
        selectors
    }

    fn each_selector(&self, page: &str, mut emit: impl FnMut(&str)) {
        if !self.enabled(page) {
            return;
        }
        let mut hidden = Vec::new();
        let mut exceptions = HashSet::new();
        let mut skip_generic = false;
        for (engine, _) in self.engines() {
            let rules = engine.url_cosmetic_resources(page);
            skip_generic |= rules.generichide;
            hidden.extend(rules.hide_selectors);
            exceptions.extend(rules.exceptions);
        }
        for rule in hidden {
            if !exceptions.contains(&rule) {
                emit(&rule);
            }
        }
        if !skip_generic {
            for (_, generic) in self.engines() {
                for rule in generic.lines() {
                    if !exceptions.contains(rule) {
                        emit(rule);
                    }
                }
            }
        }
    }

    pub(crate) fn cosmetic_script(&self, page: &str) -> String {
        let Ok(url) = url::Url::parse(page) else {
            return String::new();
        };
        const HIDE: &str = "{display:none!important}\n";
        let mut css = String::new();
        let mut group = 0;
        // Group simple selectors, isolating complex ones so a pseudo-class
        // unsupported by a particular WebView cannot invalidate its neighbors.
        self.each_selector(page, |s| {
            let simple = s.starts_with(['.', '#'])
                && s[1..]
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'));
            if group > 0 {
                if simple && group < 256 {
                    css.push(',');
                } else {
                    css.push_str(HIDE);
                    group = 0;
                }
            }
            css.push_str(s);
            if simple {
                group += 1;
            } else {
                css.push_str(HIDE);
            }
        });
        if group > 0 {
            css.push_str(HIDE);
        }
        // A page can call history.replaceState before this script runs.
        // Match the committed origin even when the path has already changed.
        format!(
            "({INSTALL_CSS})({},{})",
            serde_json::json!(url.origin().ascii_serialization()),
            serde_json::json!(css)
        )
    }

    pub fn dnt(&self) -> bool {
        self.settings.send_dnt
    }
    pub fn restrict_cookies(&self) -> bool {
        self.settings.block_third_party_cookies
    }
}

// Only run in an external document. Constructed sheets also work on pages
// that prohibit inline styles. A frame's contentDocument is null across origins.
const INSTALL_CSS: &str = r#"(origin,css)=>{
    if(location.origin!==origin)return;
    const key=Symbol.for('bun.shield');
    const seen=new WeakSet();
    function install(doc){
        if(!doc || !doc.defaultView || seen.has(doc))return;
        seen.add(doc);
        doc[key]?.();
        if(css){
            const frame=e=>{
                if(e.target.localName==='iframe'||e.target.localName==='frame')
                    install(e.target.contentDocument);
            };
            const win=doc.defaultView;
            let remove;
            if('adoptedStyleSheets' in doc && win.CSSStyleSheet?.prototype.replaceSync){
                const sheet=new win.CSSStyleSheet();
                sheet.replaceSync(css);
                doc.adoptedStyleSheets=[...doc.adoptedStyleSheets,sheet];
                remove=()=>{doc.adoptedStyleSheets=doc.adoptedStyleSheets.filter(s=>s!==sheet)};
            }else{
                const style=doc.createElement('style');
                style.textContent=css;
                const attach=()=>doc.documentElement?.append(style);
                if(doc.documentElement)attach();
                else doc.addEventListener('DOMContentLoaded',attach,{once:true});
                remove=()=>{doc.removeEventListener('DOMContentLoaded',attach);style.remove()};
            }
            doc.addEventListener('load',frame,true);
            doc[key]=()=>{
                doc.removeEventListener('load',frame,true);
                remove();
                delete doc[key];
            };
        }
        for(const frame of doc.querySelectorAll('iframe,frame'))install(frame.contentDocument);
    }
    install(document);
}"#;

#[derive(Clone)]
pub(crate) struct Policy(
    Arc<RwLock<Shield>>,
    crate::phishing::Database,
    Arc<OnceLock<()>>,
);

impl Policy {
    pub fn new(settings: &Settings, extra: Vec<String>) -> Self {
        let lists = extra.iter().map(String::as_str).collect::<Vec<_>>();
        Self(
            Arc::new(RwLock::new(Shield::new(settings, &lists))),
            Default::default(),
            Default::default(),
        )
    }

    /// Begin unpacking active lists alongside creation of the first content
    /// WebView. A request still waits for the same OnceLocks on a cold start.
    pub fn prepare(&self) {
        let state = self.read();
        if !state.settings.adblock_enabled || self.2.set(()).is_err() {
            return;
        }
        let disabled = state.settings.disabled_lists.clone();
        tokio::task::spawn_blocking(move || {
            for (index, (file, _)) in LISTS.iter().enumerate() {
                if !disabled.iter().any(|name| name == file) {
                    bundled(index);
                }
            }
        });
    }

    /// Returns whether already open documents need new hiding rules.
    pub fn update(&self, s: &Settings, extra: Vec<String>, force: bool) -> bool {
        let mut state = self.0.write().unwrap_or_else(|e| e.into_inner());
        if force
            || state.settings.custom_filters != s.custom_filters
            || state.settings.custom_lists != s.custom_lists
        {
            let lists = extra.iter().map(String::as_str).collect::<Vec<_>>();
            *state = Shield::new(s, &lists);
            true
        } else {
            let changed = state.settings.adblock_enabled != s.adblock_enabled
                || state.settings.disabled_sites != s.disabled_sites
                || state.settings.disabled_lists != s.disabled_lists;
            state.settings = s.clone();
            changed
        }
    }

    pub fn read(&self) -> std::sync::RwLockReadGuard<'_, Shield> {
        self.0.read().unwrap_or_else(|e| e.into_inner())
    }

    pub fn phishing(&self) -> &crate::phishing::Database {
        &self.1
    }
}
