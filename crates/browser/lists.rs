use adblock::{
    lists::{parse_filter, ParseOptions, ParsedLine},
    Engine, FilterSet,
};

pub const LISTS: &[(&str, &str)] = &[
    ("easylist.txt", "EasyList"),
    ("easyprivacy.txt", "EasyPrivacy"),
    ("ubo-filters.txt", "uBlock filters"),
    ("ubo-privacy.txt", "uBlock privacy"),
    ("ubo-quick-fixes.txt", "uBlock quick fixes"),
    ("ubo-unbreak.txt", "uBlock unbreak"),
    ("bun-filters.txt", "Bun filters"),
];

// adblock indexes generic .class/#id rules for lookup by DOM token. Bun keeps
// page IPC off, so compile validated generic CSS once and let the browser
// match it, including elements inserted or renamed after the first paint.
pub fn compile<'a>(lists: impl IntoIterator<Item = &'a str>) -> (Engine, String) {
    let mut filters = FilterSet::new(false);
    let mut generic = String::new();
    for text in lists {
        let mut scoped = String::with_capacity(text.len());
        for line in text.lines().map(str::trim) {
            if let Some((hosts, selector)) = generic_selector(line) {
                generic.push_str(&selector);
                generic.push('\n');
                // ~a,~b##x means ##x plus a,b#@#x. Only put the exception
                // in the engine, or the generic part can bypass $generichide
                // in a different list.
                if !hosts.is_empty() {
                    scoped.push_str(&hosts.replace('~', ""));
                    scoped.push_str("#@#");
                    scoped.push_str(&selector);
                    scoped.push('\n');
                }
                continue;
            }
            // adblock has no popup type. Bun never filters a top-level
            // navigation, so use its document type for new windows only.
            if let Some((pattern, options)) = line.rsplit_once('$').filter(|(pattern, options)| {
                !pattern.contains("##") && options.split(',').any(|opt| opt == "popup")
            }) {
                scoped.push_str(pattern);
                scoped.push('$');
                for (i, opt) in options.split(',').enumerate() {
                    if i != 0 {
                        scoped.push(',');
                    }
                    scoped.push_str(if opt == "popup" { "document" } else { opt });
                }
            } else {
                scoped.push_str(line);
            }
            scoped.push('\n');
        }
        filters.add_filter_list(scoped, ParseOptions::default());
    }
    (Engine::new_with_filter_set(filters), generic)
}

fn generic_selector(line: &str) -> Option<(&str, String)> {
    if !line.starts_with("##") && !line.starts_with('~') {
        return None;
    }
    let (hosts, _) = line.split_once("##")?;
    let ParsedLine::Cosmetic(rule) = parse_filter(line, false, ParseOptions::default()).ok()?
    else {
        return None;
    };
    if rule.has_hostname_constraint() && rule.hidden_generic_rule().is_none() {
        return None;
    }
    Some((hosts, rule.plain_css_selector()?.to_owned()))
}
