use adblock::{lists::ParseOptions, request::Request, Engine, FilterSet};
use bun_core::{settings::Settings, url::site_key_of};
use std::{
    collections::HashSet,
    sync::{Arc, OnceLock, RwLock},
};

#[path = "../lists.rs"]
mod lists;
pub use lists::LISTS;

const PACKED: &[&[u8]] = include!(concat!(env!("OUT_DIR"), "/filters.rs"));
static BUNDLED: [OnceLock<Engine>; LISTS.len()] = [const { OnceLock::new() }; LISTS.len()];

fn bundled(index: usize) -> &'static Engine {
    BUNDLED[index].get_or_init(|| {
        // Only deserialize build-time constants from this exact adblock version.
        // Imported lists always go through the ordinary text parser.
        let bytes = miniz_oxide::inflate::decompress_to_vec(PACKED[index])
            .expect("invalid embedded filter compression");
        let mut engine = Engine::default();
        engine.deserialize(&bytes).expect("invalid embedded filter");
        engine
    })
}

pub struct Shield {
    settings: Settings,
    custom: Engine,
}

impl Shield {
    pub fn new(settings: &Settings, extra: &[&str]) -> Self {
        let mut filters = FilterSet::new(false);
        for &text in extra
            .iter()
            .chain(std::iter::once(&settings.custom_filters.as_str()))
        {
            if !text.is_empty() {
                filters.add_filter_list(text.to_owned(), ParseOptions::default());
            }
        }
        Self {
            settings: settings.clone(),
            custom: Engine::new_with_filter_set(filters),
        }
    }

    fn engines(&self) -> impl Iterator<Item = &Engine> {
        std::iter::once(&self.custom).chain(
            LISTS
                .iter()
                .enumerate()
                .filter(|(_, (file, _))| !self.settings.disabled_lists.iter().any(|d| d == file))
                .map(|(i, _)| bundled(i)),
        )
    }

    fn enabled(&self, page: &str) -> bool {
        site_key_of(page).is_some_and(|site| self.settings.shield_enabled_for_site(&site))
    }

    pub fn blocks(&self, url: &str, page: &str, kind: &str) -> bool {
        if !self.enabled(page) || url == page {
            return false;
        }
        Request::new(url, page, kind, "GET").is_ok_and(|r| {
            let mut denied = false;
            let mut allowed = false;
            for engine in self.engines() {
                // An exception can live in a different list than its rule.
                let result = engine.check_network_request_subset(&r, false, true);
                if result.important {
                    return true;
                }
                denied |= result.should_block();
                allowed |= result.exception.is_some();
            }
            denied && !allowed
        })
    }

    pub fn selectors(&self, page: &str) -> Vec<String> {
        if !self.enabled(page) {
            return vec![];
        }
        let mut hidden = HashSet::new();
        let mut exceptions = HashSet::new();
        for engine in self.engines() {
            let rules = engine.url_cosmetic_resources(page);
            hidden.extend(rules.hide_selectors);
            exceptions.extend(rules.exceptions);
        }
        hidden.retain(|rule| !exceptions.contains(rule));
        hidden.into_iter().collect()
    }

    pub fn dnt(&self) -> bool {
        self.settings.send_dnt
    }
    pub fn restrict_cookies(&self) -> bool {
        self.settings.block_third_party_cookies
    }
}

#[derive(Clone)]
pub(crate) struct Policy(Arc<RwLock<Shield>>);

impl Policy {
    pub fn new(settings: &Settings, extra: Vec<String>) -> Self {
        let lists = extra.iter().map(String::as_str).collect::<Vec<_>>();
        Self(Arc::new(RwLock::new(Shield::new(settings, &lists))))
    }

    /// Begin unpacking active lists alongside creation of the first content
    /// WebView. A request still waits for the same OnceLocks on a cold start.
    pub fn prepare(&self) {
        let state = self.read();
        if !state.settings.adblock_enabled {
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

    pub fn update(&self, s: &Settings, extra: Vec<String>, force: bool) {
        let mut state = self.0.write().unwrap_or_else(|e| e.into_inner());
        if force
            || state.settings.custom_filters != s.custom_filters
            || state.settings.custom_lists != s.custom_lists
        {
            let lists = extra.iter().map(String::as_str).collect::<Vec<_>>();
            *state = Shield::new(s, &lists);
        } else {
            state.settings = s.clone();
        }
    }

    pub fn read(&self) -> std::sync::RwLockReadGuard<'_, Shield> {
        self.0.read().unwrap_or_else(|e| e.into_inner())
    }
}
