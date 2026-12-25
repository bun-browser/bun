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
    active: Vec<usize>,
    generic_css: OnceLock<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn css(policy: &Policy, host: &str) -> String {
        let origin = format!("https://{host}");
        let script = policy.read().cosmetic_script(&format!("{origin}/story"));
        let (_, arg) = script.rsplit_once(&format!(")(\"{origin}\",")).unwrap();
        serde_json::from_str(arg.strip_suffix(')').unwrap()).unwrap()
    }

    #[test]
    fn cosmetic_rules_keep_exceptions_and_follow_list_changes() {
        let mut settings = Settings {
            disabled_lists: LISTS.iter().map(|(file,_)|file.to_string()).collect(),
            custom_filters: "##.banner\n##[title=\"special\"]\nexcept.test#@#.banner\n@@||specific.test^$generichide\nspecific.test##.local".into(),
            ..Default::default()
        };
        let policy = Policy::new(&settings, Vec::new());
        let first = css(&policy, "news.test");
        assert!(first.contains(".banner") && first.contains("special"));
        assert!(!css(&policy, "except.test").contains(".banner"));
        let local = css(&policy, "specific.test");
        assert!(local.contains(".local") && !local.contains(".banner"));
        assert_eq!(first, css(&policy, "news.test"));
        let disabled = settings.disabled_lists.clone();
        settings.disabled_lists.clear();
        assert!(policy.update(&settings, Vec::new(), false));
        assert!(css(&policy, "news.test").len() > first.len());
        settings.disabled_lists = disabled;
        assert!(policy.update(&settings, Vec::new(), false));
        assert_eq!(first, css(&policy, "news.test"));
        settings.custom_filters = "##.other".into();
        assert!(policy.update(&settings, Vec::new(), false));
        assert!(!css(&policy, "news.test").contains(".banner"));
        settings.adblock_enabled = false;
        policy.update(&settings, Vec::new(), false);
        assert!(css(&policy, "news.test").is_empty());
    }

    #[test]
    #[ignore = "local timing, run with --nocapture"]
    fn time_cosmetic_scripts() {
        let shield = Shield::new(&Settings::default(), &[]);
        let page = "https://news.test/article";
        let bytes = shield.cosmetic_script(page).len();
        let start = std::time::Instant::now();
        for _ in 0..200 {
            std::hint::black_box(shield.cosmetic_script(page));
        }
        eprintln!("200 Shield scripts of {bytes} bytes: {:?}", start.elapsed());
    }
}

impl Shield {
    fn active_lists(settings: &Settings) -> Vec<usize> {
        LISTS
            .iter()
            .enumerate()
            .filter(|(_, (file, _))| !settings.disabled_lists.iter().any(|d| d == file))
            .map(|(i, _)| i)
            .collect()
    }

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
            active: Self::active_lists(settings),
            generic_css: OnceLock::new(),
        }
    }

    fn engines(&self) -> impl Iterator<Item = (&Engine, &str)> {
        std::iter::once((&self.custom, self.generic.as_str()))
            .chain(self.active.iter().map(|&i| (bundled(i), PACKED[i].1)))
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
        let (mut hidden, exceptions, skip_generic) = self.site_rules(page);
        if !skip_generic {
            hidden.extend(
                self.generic_rules()
                    .filter(|s| !exceptions.contains(*s))
                    .map(str::to_owned),
            );
        }
        hidden
    }

    fn generic_rules(&self) -> impl Iterator<Item = &str> {
        self.engines().flat_map(|(_, generic)| generic.lines())
    }

    fn site_rules(&self, page: &str) -> (Vec<String>, HashSet<String>, bool) {
        if !self.enabled(page) {
            return (Vec::new(), HashSet::new(), true);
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
        hidden.retain(|rule| !exceptions.contains(rule));
        (hidden, exceptions, skip_generic)
    }

    fn encoded_css<'a>(rules: impl Iterator<Item = &'a str>) -> String {
        const HIDE: &str = "{display:none!important}\n";
        let mut css = String::new();
        let mut group = 0;
        // Group simple selectors, isolating complex ones so a pseudo-class
        // unsupported by a particular WebView cannot invalidate its neighbors.
        for s in rules {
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
        }
        if group > 0 {
            css.push_str(HIDE);
        }
        serde_json::to_string(&css).expect("serializing a CSS string")
    }

    pub(crate) fn cosmetic_script(&self, page: &str) -> String {
        let Ok(url) = url::Url::parse(page) else {
            return String::new();
        };
        let (hidden, exceptions, skip_generic) = self.site_rules(page);
        let site = hidden.iter().map(String::as_str);
        // Cache one escaped stylesheet per policy, never a copy per origin.
        // An exception from any list can affect any other list on this page.
        let specific;
        let css = if skip_generic {
            specific = Self::encoded_css(site);
            specific.as_str()
        } else if !exceptions.is_empty() {
            specific = Self::encoded_css(
                site.chain(self.generic_rules().filter(|s| !exceptions.contains(*s))),
            );
            specific.as_str()
        } else {
            let generic = self
                .generic_css
                .get_or_init(|| Self::encoded_css(self.generic_rules()));
            if hidden.is_empty() {
                generic.as_str()
            } else {
                // Both strings include JSON quotes. Join their escaped contents.
                let mut combined = Self::encoded_css(site);
                combined.pop();
                combined.push_str(&generic[1..]);
                specific = combined;
                specific.as_str()
            }
        };
        // A page can call history.replaceState before this script runs.
        // Match the committed origin even when the path has already changed.
        format!(
            "({INSTALL_CSS})({},{css})",
            serde_json::json!(url.origin().ascii_serialization()),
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
        let active = state.active.clone();
        tokio::task::spawn_blocking(move || {
            for index in active {
                bundled(index);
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
            if state.settings.disabled_lists != s.disabled_lists {
                state.active = Shield::active_lists(s);
                state.generic_css.take();
            }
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
