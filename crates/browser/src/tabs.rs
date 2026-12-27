//! A single window owns the tab order, native pages, split and navigation waiters.
//! All changes, including commands from MCP, run on the GUI thread.
use crate::engine::{Page, Renderer, ViewId, Viewport};
use anyhow::{anyhow, bail, ensure, Context, Result};
use bun_automation::{web_url, Action, Navigation, Output, Reply, Request, Tab, TabId};
use bun_core::{
    session::{SessionTab, SessionWindow},
    url::{DONATE_URL, NEWTAB_URL},
};
use bun_shell::Rect;
use serde_json::{json, Value};
use std::time::{Duration, Instant};

type FormResponse = tokio::sync::oneshot::Receiver<Result<Output>>;

// Inspect live DOM state only when a page is eligible for discard. No form
// values cross the WebView boundary. Unknown frame state must veto discard.
const CHECK_FORMS: &str = r##"(() => {
    function empty(root) {
        if (root.nodeType === Node.DOCUMENT_NODE) {
            const view = root.defaultView;
            if (!view || view.dispatchEvent(new view.Event("bun:unedited", {cancelable:true}))) return false;
        }
        for (const field of root.querySelectorAll("input,textarea,select,[contenteditable],iframe,frame")) {
            if (field.matches("iframe,frame")) {
                if (!field.contentDocument || !empty(field.contentDocument)) return false;
            } else if (field.isContentEditable && field.textContent) {
                return false;
            } else if (field.matches("select")) {
                const options = Array.from(field.options);
                const implicit = !field.multiple && field.size <= 1 && !options.some(o => o.defaultSelected);
                const first = implicit ? options.find(o => !o.matches(":disabled")) : null;
                if (options.some(o => o.selected !== (o.defaultSelected || o === first))) return false;
            } else if (field.matches("input[type=radio],input[type=checkbox]")) {
                if (field.checked !== field.defaultChecked) return false;
            } else if (field.matches("input[type=range],input[type=color]")) {
                if (field.value !== (field.defaultValue || (field.type === "range" ? "50" : "#000000"))) return false;
            } else if (!field.matches("input[type=hidden],input[type=submit],input[type=button],input[type=reset]") && field.value) {
                return false;
            }
        }
        for (const node of root.querySelectorAll("*")) {
            if (node.shadowRoot && !empty(node.shadowRoot)) return false;
        }
        return true;
    }
    try { return empty(document); } catch { return false; }
})()"##;

#[cfg(test)]
mod layout_tests {
    use super::*;
    use std::{cell::RefCell, rc::Rc};

    #[derive(Default)]
    struct Mock(RefCell<Vec<Option<Viewport>>>);
    impl Page for Mock {
        fn place(&self, viewport: Option<Viewport>) -> Result<()> {
            self.0.borrow_mut().push(viewport);
            Ok(())
        }
        fn load(&self, _: &str) -> Result<()> {
            unreachable!()
        }
        fn navigate(&self, _: Navigation) -> Result<()> {
            unreachable!()
        }
        fn focus(&self) -> Result<()> {
            unreachable!()
        }
        fn zoom(&self, _: f64) -> Result<()> {
            unreachable!()
        }
        fn print(&self) -> Result<()> {
            unreachable!()
        }
        fn playing_audio(&self) -> bool {
            false
        }
        fn blocked(&self) -> usize {
            0
        }
        fn cookies(&self) -> Result<Vec<bun_transfer::StoredCookie>> {
            unreachable!()
        }
        #[cfg(target_os = "linux")]
        fn restrict_cookies(&self, _: bool) {
            unreachable!()
        }
        fn evaluate(&self, _: &str, _: Reply) {
            unreachable!()
        }
        fn screenshot(&self, _: Reply) {
            unreachable!()
        }
    }
    struct Pages(Rc<Mock>);
    impl Renderer for Pages {
        fn create(&mut self, _: ViewId, _: &str, _: Viewport) -> Result<Rc<dyn Page>> {
            Ok(self.0.clone())
        }
    }

    #[test]
    fn link_opens_beside_its_source_without_focusing_or_loading() {
        let viewport = Viewport {
            bounds: Rect::new(0, 0, 960, 600),
            clip: None,
        };
        let mut tabs = Tabs::new(Box::new(Pages(Rc::default())), viewport);
        tabs.apply(Action::Open("https://left.test/".into()))
            .unwrap();
        let left = tabs.active_view().unwrap();
        tabs.apply(Action::NewTab(Some("https://right.test/".into())))
            .unwrap();
        let right = tabs.active_view().unwrap();
        tabs.apply(Action::NewTab(None)).unwrap();
        tabs.split_with(left.tab, right.tab).unwrap();
        tabs.open_background(right, "https://link.test/").unwrap();
        assert_eq!(tabs.active_view(), Some(left));
        assert_eq!(tabs.split, Some(right.tab));
        let added = &tabs.entries[2];
        assert!(added.live.is_none() && added.info.suspended && !added.info.active);
        assert_eq!(tabs.session().tabs[2].url, "https://link.test/");
        let id = added.info.id;
        assert!(tabs.open_background(right, "javascript:alert(1)").is_err());
        tabs.apply(Action::Activate(id)).unwrap();
        assert_eq!(tabs.active_view().unwrap().tab, id);
        assert!(tabs.open_background(right, "https://stale.test/").is_err());
        assert_eq!(tabs.all().count(), 4);
    }

    #[test]
    fn new_page_stays_visible_until_it_really_moves_to_the_background() {
        let page = Rc::new(Mock::default());
        let viewport = Viewport {
            bounds: Rect::new(0, 0, 500, 500),
            clip: None,
        };
        let mut tabs = Tabs::new(Box::new(Pages(page.clone())), viewport);
        tabs.apply(Action::NewTab(Some("https://news.test/".into())))
            .unwrap();
        assert!(
            page.0.borrow().is_empty(),
            "a new foreground page was hidden during creation"
        );
        let id = tabs.active;
        tabs.apply(Action::Activate(1)).unwrap();
        tabs.apply(Action::Activate(id)).unwrap();
        assert_eq!(&*page.0.borrow(), &[None, Some(viewport)]);
        tabs.set_viewport(viewport, 1., true).unwrap();
        tabs.apply(Action::NewTab(Some("https://hidden.test/".into())))
            .unwrap();
        assert_eq!(tabs.visible_pages().count(), 0);
    }

    #[test]
    fn alert_widgets_survive_background_discard_until_the_user_allows_sleep() {
        let mut tabs = Tabs::new(
            Box::new(Pages(Rc::default())),
            Viewport {
                bounds: Rect::new(0, 0, 800, 600),
                clip: None,
            },
        );
        let url = "https://www.donationalerts.com/widget/alerts?token=fixture";
        tabs.apply(Action::Open(url.into())).unwrap();
        let view = tabs.active_view().unwrap();
        tabs.loaded(view, url.into()).unwrap();
        tabs.apply(Action::NewTab(None)).unwrap();
        let stamp = Instant::now() - Duration::from_secs(130);
        tabs.entries[0].last_used = stamp;
        assert!(tabs.keep_awake(view.tab));
        assert!(tabs.check_inactive(Duration::from_secs(120)).is_empty());
        tabs.suspend_checked(view, stamp);
        assert!(tabs.page_for(view).is_some());
        tabs.location(view, "https://www.donationalerts.com/".into());
        assert!(!tabs.keep_awake(view.tab));
        tabs.location(
            view,
            "https://www.donationalerts.com.example/widget/alerts".into(),
        );
        assert!(!tabs.keep_awake(view.tab));
        tabs.location(view, "https://www.donationalerts.com/dashboard".into());
        assert!(tabs.keep_awake(view.tab));
        tabs.toggle_awake(view.tab);
        tabs.suspend_checked(view, stamp);
        assert!(tabs.page_for(view).is_none());
    }

    #[test]
    fn idle_deadline_tracks_each_tab_and_downloads_veto_discard() {
        let page = Rc::new(Mock::default());
        let mut tabs = Tabs::new(
            Box::new(Pages(page)),
            Viewport {
                bounds: Rect::new(0, 0, 500, 500),
                clip: None,
            },
        );
        let idle = Duration::from_secs(120);
        assert_eq!(tabs.idle_delay(idle), idle);
        let url = "https://news.test/";
        tabs.apply(Action::Open(url.into())).unwrap();
        let view = tabs.active_view().unwrap();
        tabs.loaded(view, url.into()).unwrap();
        tabs.apply(Action::NewTab(None)).unwrap();
        let stamp = Instant::now() - Duration::from_secs(110);
        tabs.entries[0].last_used = stamp;
        assert!((9..=10).contains(&tabs.idle_delay(idle).as_secs()));
        let download = tabs.download_guard(view).unwrap();
        assert_eq!(tabs.idle_delay(idle), idle);
        assert!(tabs.check_inactive(Duration::ZERO).is_empty());
        tabs.suspend_checked(view, stamp);
        assert!(tabs.page_for(view).is_some());
        drop(download);
        tabs.suspend_checked(view, stamp);
        assert!(tabs.page_for(view).is_none());
    }

    type Created = Rc<RefCell<Vec<(ViewId, Rc<Mock>)>>>;
    struct Panes(Created);
    impl Renderer for Panes {
        fn create(&mut self, view: ViewId, _: &str, _: Viewport) -> Result<Rc<dyn Page>> {
            let page = Rc::new(Mock::default());
            self.0.borrow_mut().push((view, page.clone()));
            Ok(page)
        }
    }

    // `Mock::load` and `Mock::navigate` panic, so any reload fails the test.
    #[test]
    fn rapid_split_resizing_keeps_both_pages_placed_at_every_dpi() {
        let created = Created::default();
        let area = Rect::new(37, 91, 1283, 701);
        let viewport = Viewport {
            bounds: area,
            clip: None,
        };
        let mut tabs = Tabs::new(Box::new(Panes(created.clone())), viewport);
        tabs.apply(Action::Open("https://left.test/".into()))
            .unwrap();
        let left = tabs.active;
        tabs.apply(Action::NewTab(Some("https://right.test/".into())))
            .unwrap();
        let right = tabs.active;
        tabs.split_with(left, right).unwrap();
        assert_eq!(tabs.ratio, 50);
        let views: Vec<_> = created.borrow().iter().map(|(view, _)| *view).collect();
        let before: Vec<_> = created
            .borrow()
            .iter()
            .map(|(_, page)| page.0.borrow().len())
            .collect();
        let panes = |tabs: &Tabs| {
            let shown: Vec<_> = tabs.visible_pages().map(|(id, _)| id).collect();
            assert_eq!(shown, [left, right], "a pane was hidden while resizing");
            [left, right].map(|id| {
                let live = tabs.entries[tabs.index(id).unwrap()].live.as_ref().unwrap();
                live.last_viewport.unwrap().bounds
            })
        };
        for scale in [1_f64, 1.25, 1.5, 1.75, 2., 2.25, 3.] {
            let gap = (6. * scale).round() as i32;
            let available = area.w - gap;
            // Includes 0 and 100, the closing preview of a drag to either edge.
            for step in 0..300u32 {
                let ratio = (step * 37 % 101) as u8;
                tabs.ratio = ratio;
                tabs.set_viewport(viewport, scale, false).unwrap();
                let [l, r] = panes(&tabs);
                assert_eq!((l.x, l.y, l.h), (area.x, area.y, area.h));
                assert_eq!((r.x, r.y, r.h), (l.x + l.w + gap, area.y, area.h));
                assert_eq!(r.x + r.w, area.x + area.w, "scale {scale} ratio {ratio}");
                let wanted = available * i32::from(ratio.clamp(15, 85));
                assert!(
                    (l.w * 100 - wanted).abs() <= 50,
                    "scale {scale} ratio {ratio}"
                );
                assert!(l.w.min(r.w) >= available * 15 / 100);
            }
            // A double click on the divider.
            tabs.ratio = 50;
            tabs.set_viewport(viewport, scale, false).unwrap();
            let [l, r] = panes(&tabs);
            assert!((l.w - r.w).abs() <= 1, "scale {scale}: {l:?} {r:?}");
        }
        let created = created.borrow();
        assert_eq!(created.len(), 2, "resizing created a WebView");
        for (((view, page), old), id) in created.iter().zip(before).zip([left, right]) {
            assert_eq!(view.tab, id);
            assert!(tabs.page_for(*view).is_some(), "a view was replaced");
            let log = page.0.borrow();
            assert!(log.len() > old, "the pane never followed the divider");
            assert!(log[old..].iter().all(Option::is_some));
            let entry = &tabs.entries[tabs.index(id).unwrap()];
            assert_eq!(
                log.last(),
                Some(&entry.live.as_ref().unwrap().last_viewport)
            );
        }
        assert_eq!(
            views,
            created.iter().map(|(view, _)| *view).collect::<Vec<_>>()
        );
        drop(created);
        // Releasing at an edge closes the split and keeps the left page.
        tabs.unsplit(None);
        tabs.set_viewport(viewport, 1., false).unwrap();
        assert_eq!((tabs.split, tabs.ratio, tabs.active), (None, 50, left));
        let shown: Vec<_> = tabs.visible_pages().map(|(id, _)| id).collect();
        assert_eq!(shown, [left]);
    }
}

pub(crate) async fn form_allows_discard(response: FormResponse, limit: Duration) -> bool {
    matches!(
        tokio::time::timeout(limit, response).await,
        Ok(Ok(Ok(Output::Json(Value::Bool(true)))))
    )
}

#[tokio::test]
async fn missing_or_late_form_response_keeps_the_page() {
    let (send, recv) = tokio::sync::oneshot::channel();
    assert!(!form_allows_discard(recv, Duration::ZERO).await);
    assert!(send.send(Ok(Output::Json(json!(true)))).is_err());
    for reply in [Err(anyhow!("unavailable")), Ok(Output::Json(json!("true")))] {
        let (send, recv) = tokio::sync::oneshot::channel();
        send.send(reply).unwrap();
        assert!(!form_allows_discard(recv, Duration::from_secs(3)).await);
    }
}

#[test]
fn disposable_never_serializes_or_falls_back_to_the_default_renderer() {
    struct Ordinary;
    impl Renderer for Ordinary {
        fn create(&mut self, _: ViewId, _: &str, _: Viewport) -> Result<std::rc::Rc<dyn Page>> {
            panic!("used shared renderer")
        }
    }
    let mut tabs = Tabs::new(
        Box::new(Ordinary),
        Viewport {
            bounds: Rect::new(0, 0, 10, 10),
            clip: None,
        },
    );
    let before = tabs.session();
    tabs.disposable().unwrap();
    let id = tabs.active().id;
    assert!(tabs
        .apply(Action::Open("https://secret.test/".into()))
        .is_err());
    let i = tabs.index(id).unwrap();
    tabs.entries[i].info.url = "https://secret.test/".into();
    assert_eq!(tabs.session(), before);
    tabs.apply(Action::NewTab(None)).unwrap();
    assert_eq!(tabs.session().active, 1);
    // Opening or switching between disposable tabs must not change the
    // ordinary session, including the tab selected on the next launch.
    let saved = tabs.session();
    tabs.disposable().unwrap();
    let another = tabs.active().id;
    assert_eq!(tabs.session(), saved);
    tabs.apply(Action::Activate(id)).unwrap();
    assert_eq!(tabs.session(), saved);
    let (reply, mut response) = tokio::sync::oneshot::channel();
    tabs.handle(Request {
        tab: None,
        action: Action::List,
        reply,
    });
    let Output::Json(list) = response.try_recv().unwrap().unwrap() else {
        panic!("expected tab list")
    };
    assert_eq!(list.as_array().unwrap().len(), saved.tabs.len());
    assert!(!list.to_string().contains("secret.test"));
    let (reply, mut response) = tokio::sync::oneshot::channel();
    tabs.handle(Request {
        tab: None,
        action: Action::Close(id),
        reply,
    });
    assert!(response.try_recv().unwrap().is_err());
    assert_eq!(tabs.active().id, id);
    tabs.apply(Action::Close(id)).unwrap();
    tabs.apply(Action::Close(another)).unwrap();
    assert!(!serde_json::to_string(&tabs.session())
        .unwrap()
        .contains("secret.test"));
    // The selected ordinary tab need not be the last one in the strip.
    tabs.apply(Action::Activate(1)).unwrap();
    tabs.disposable().unwrap();
    tabs.apply(Action::Close(tabs.active().id)).unwrap();
    assert_eq!(tabs.active().id, 1);
}

struct Live {
    view: ViewId,
    page: std::rc::Rc<dyn Page>,
    last_viewport: Option<Viewport>,
    downloads: std::rc::Rc<()>,
    last_probe: std::cell::Cell<Option<Instant>>,
}

struct Entry {
    info: Tab,
    disposable: bool,
    keep_awake: Option<bool>,
    icon: Option<String>,
    previous: Option<(String, String, Option<String>)>,
    traversing_history: bool,
    live: Option<Live>,
    pending: Option<Reply>,
    last_used: Instant,
}

impl Entry {
    fn new(id: TabId, url: String, title: String) -> Self {
        Self {
            disposable: false,
            keep_awake: None,
            info: Tab {
                id,
                active: false,
                suspended: !internal(&url),
                url,
                title,
                loading: false,
            },
            live: None,
            icon: None,
            previous: None,
            traversing_history: false,
            pending: None,
            last_used: Instant::now(),
        }
    }

    fn stays_awake(&self) -> bool {
        // Discarding an alert widget also destroys its live connection.
        // The tab menu can override this default. Never wake a restored tab.
        self.keep_awake.unwrap_or_else(|| {
            self.info
                .url
                .strip_prefix("https://www.donationalerts.com/")
                .is_some_and(|rest| {
                    let path = rest.split(['?', '#']).next().unwrap_or_default();
                    matches!(
                        path,
                        "dashboard" | "dashboard/" | "widget/alerts" | "widget/alerts/"
                    )
                })
        })
    }

    fn page(&self) -> Result<&dyn Page> {
        self.live
            .as_ref()
            .map(|live| live.page.as_ref())
            .context("no loaded web page in this tab; select the tab or open an HTTP(S) URL")
    }

    fn complete(&mut self, result: Result<()>) {
        self.previous = None;
        self.traversing_history = false;
        self.info.loading = false;
        if let Some(reply) = self.pending.take() {
            let _ = reply.send(result.map(|()| Output::Json(json!(self.info))));
        }
    }

    fn restore_previous(&mut self) {
        if let Some((url, title, icon)) = self.previous.take() {
            self.info.url = url;
            self.info.title = title;
            self.icon = icon;
        }
    }

    fn interrupted(&mut self) {
        self.restore_previous();
        self.complete(Err(anyhow!(
            "navigation was interrupted before a document loaded"
        )));
    }
}

pub fn internal(url: &str) -> bool {
    matches!(url, NEWTAB_URL | DONATE_URL)
}

enum Response {
    Now(Value),
    AfterLoad(TabId),
}

pub struct Tabs {
    // Drop pages before the renderer and its shared browser context.
    entries: Vec<Entry>,
    renderer: Box<dyn Renderer>,
    active: TabId,
    // Keep the selected ordinary tab stable while disposable tabs are active.
    session_active: TabId,
    next: TabId,
    generation: u64,
    viewport: Viewport,
    divider_width: i32,
    hidden: bool,
    pub fullscreen_page: Option<ViewId>,
    pub split: Option<TabId>,
    pub ratio: u8,
}

impl Tabs {
    pub fn new(renderer: Box<dyn Renderer>, viewport: Viewport) -> Self {
        let mut first = Entry::new(1, NEWTAB_URL.into(), "New tab".into());
        first.info.active = true;
        Self {
            entries: vec![first],
            renderer,
            active: 1,
            session_active: 1,
            next: 2,
            generation: 1,
            viewport,
            hidden: false,
            fullscreen_page: None,
            divider_width: 6,
            split: None,
            ratio: 50,
        }
    }

    pub fn all(&self) -> impl Iterator<Item = &Tab> {
        self.entries.iter().map(|entry| &entry.info)
    }

    pub(crate) fn with_privacy(&self) -> impl Iterator<Item = (&Tab, bool)> {
        self.entries
            .iter()
            .map(|entry| (&entry.info, entry.disposable))
    }

    pub(crate) fn is_disposable(&self, id: TabId) -> bool {
        self.entries.iter().any(|e| e.info.id == id && e.disposable)
    }

    pub(crate) fn disposable(&mut self) -> Result<()> {
        self.new_tab(None, true).map(|_| ())
    }

    pub(crate) fn keep_awake(&self, id: TabId) -> bool {
        self.entries
            .iter()
            .any(|e| e.info.id == id && e.stays_awake())
    }

    pub(crate) fn toggle_awake(&mut self, id: TabId) {
        if let Some(entry) = self.entries.iter_mut().find(|e| e.info.id == id) {
            entry.keep_awake = Some(!entry.stays_awake());
        }
    }

    pub fn active(&self) -> &Tab {
        &self
            .entries
            .iter()
            .find(|e| e.info.id == self.active)
            .expect("one active tab")
            .info
    }

    pub fn active_page(&self) -> Result<&dyn Page> {
        self.entries[self.index(self.active)?].page()
    }

    pub(crate) fn visible_pages(&self) -> impl Iterator<Item = (TabId, &dyn Page)> {
        self.entries.iter().filter_map(|entry| {
            let live = entry.live.as_ref()?;
            live.last_viewport?;
            Some((entry.info.id, live.page.as_ref()))
        })
    }

    pub fn icon(&self, id: TabId) -> Option<&str> {
        self.entries.get(self.index(id).ok()?)?.icon.as_deref()
    }

    pub fn favicon(&mut self, view: ViewId, url: &str, png: &[u8]) -> Option<String> {
        use base64::{engine::general_purpose::STANDARD, Engine};
        let entry = self.source(view)?;
        if url != entry.info.url || png.len() > 96_000 || !png.starts_with(b"\x89PNG\r\n\x1a\n") {
            return None;
        }
        let data = format!("data:image/png;base64,{}", STANDARD.encode(png));
        entry.icon = Some(data.clone());
        Some(data)
    }

    #[cfg(target_os = "linux")]
    pub fn restrict_cookies(&self, enabled: bool) {
        for live in self.entries.iter().filter_map(|entry| entry.live.as_ref()) {
            live.page.restrict_cookies(enabled);
        }
    }

    pub(crate) fn page_for(&self, view: ViewId) -> Option<&dyn Page> {
        self.entries
            .iter()
            .filter_map(|e| e.live.as_ref())
            .find(|l| l.view == view)
            .map(|live| live.page.as_ref())
    }

    // A transfer can outlive its originating tab. Hold only a token, never
    // the WebView, and distinguish pages even when windows reuse tab IDs.
    pub(crate) fn download_guard(&self, view: ViewId) -> Option<std::rc::Rc<()>> {
        self.entries
            .iter()
            .filter_map(|e| e.live.as_ref())
            .find(|live| live.view == view)
            .map(|live| live.downloads.clone())
    }

    pub fn inject(&self, view: ViewId, script: &str) {
        if let Some(page) = self.page_for(view) {
            page.inject(script);
        }
    }

    pub fn active_view(&self) -> Option<ViewId> {
        self.entries
            .iter()
            .find(|e| e.info.active)?
            .live
            .as_ref()
            .map(|l| l.view)
    }

    pub fn visible(&self, view: ViewId) -> bool {
        self.fullscreen_page.is_none_or(|owner| owner == view)
            && (self.active == view.tab || self.split == Some(view.tab))
            && self
                .entries
                .iter()
                .any(|e| e.live.as_ref().is_some_and(|p| p.view == view))
    }

    fn index(&self, id: TabId) -> Result<usize> {
        self.entries
            .iter()
            .position(|e| e.info.id == id)
            .context("unknown tab ID")
    }

    pub fn session(&self) -> SessionWindow {
        let saved = self.entries.iter().filter(|e| !e.disposable);
        SessionWindow {
            window: None,
            active: saved
                .clone()
                .position(|e| e.info.id == self.session_active)
                .unwrap_or_default(),
            tabs: saved
                .map(|e| &e.info)
                .map(|t| SessionTab {
                    title: t.title.clone(),
                    url: t.url.clone(),
                })
                .collect(),
        }
    }

    pub fn restore(
        &mut self,
        session: &SessionWindow,
        replace: bool,
        load_active: bool,
    ) -> Result<()> {
        let mut restored = Vec::new();
        let available = if replace {
            500
        } else {
            500 - self.entries.len()
        };
        for saved in session.tabs.iter().take(available) {
            if internal(&saved.url) || web_url(&saved.url).is_ok() {
                restored.push(Entry::new(
                    self.next,
                    saved.url.clone(),
                    saved.title.clone(),
                ));
                self.next += 1;
            }
        }
        if restored.is_empty() {
            return Ok(());
        }
        let id = restored[session.active.min(restored.len() - 1)].info.id;
        if replace {
            self.entries.clear();
            self.split = None;
        }
        self.entries.extend(restored);
        self.mark_active(id);
        if load_active {
            self.wake(id)?;
        }
        self.layout()
    }

    fn mark_active(&mut self, id: TabId) {
        self.active = id;
        for entry in &mut self.entries {
            if entry.info.active && entry.info.id != id {
                entry.last_used = Instant::now();
            }
            entry.info.active = entry.info.id == id;
            if entry.info.active {
                if !entry.disposable {
                    self.session_active = id;
                }
                entry.last_used = Instant::now();
            }
        }
    }

    fn wake(&mut self, id: TabId) -> Result<()> {
        let index = self.index(id)?;
        if self.entries[index].info.suspended {
            self.load(id, self.entries[index].info.url.clone())?;
        }
        Ok(())
    }

    fn load(&mut self, id: TabId, url: String) -> Result<()> {
        let index = self.index(id)?;
        let entry = &mut self.entries[index];
        ensure!(
            entry.pending.as_ref().is_none_or(Reply::is_closed),
            "a navigation is pending on this tab; stop it first"
        );
        entry.traversing_history = false;
        if internal(&url) {
            entry.live = None;
            entry.previous = None;
            entry.info.title = if url == NEWTAB_URL {
                "New tab"
            } else {
                "Support Bun"
            }
            .into();
            entry.info.loading = false;
        } else {
            let url = web_url(&url)?;
            if let Some(live) = &entry.live {
                live.page.load(&url)?;
                // The address bar shows the requested URL immediately. A
                // download can end the request before the document changes.
                if !entry.info.loading {
                    entry.previous = Some((
                        std::mem::take(&mut entry.info.url),
                        std::mem::take(&mut entry.info.title),
                        entry.icon.take(),
                    ));
                }
            } else {
                let view = ViewId {
                    tab: id,
                    generation: self.generation,
                };
                self.generation += 1;
                let page = if entry.disposable {
                    self.renderer.create_disposable(view, &url, self.viewport)?
                } else {
                    self.renderer.create(view, &url, self.viewport)?
                };
                entry.live = Some(Live {
                    view,
                    page,
                    last_viewport: Some(self.viewport),
                    downloads: Default::default(),
                    last_probe: Default::default(),
                });
            }
            entry.info.title.clone_from(&url);
            entry.info.loading = true;
        }
        entry.icon = None;
        entry.info.url = url;
        entry.info.suspended = false;
        entry.last_used = Instant::now();
        if internal(&entry.info.url) && (id == self.active || self.split == Some(id)) {
            self.split = None;
        }
        // The caller commits the final active/split state before laying out.
        // A newly created foreground view must never briefly enter low memory.
        Ok(())
    }

    pub fn set_viewport(&mut self, viewport: Viewport, scale: f64, hidden: bool) -> Result<()> {
        self.viewport = viewport;
        self.divider_width = (6. * scale).round() as i32;
        self.hidden = hidden;
        self.layout()
    }

    fn layout(&mut self) -> Result<()> {
        let area = self.viewport.bounds;
        let split = self.split;
        // The Dioxus separator is six CSS pixels wide. Leave the entire
        // hit area uncovered by either native child even on HiDPI screens.
        let available = (area.w - self.divider_width).max(0);
        let divider = (available * i32::from(self.ratio.clamp(15, 85)) + 50) / 100;
        for entry in &mut self.entries {
            let Some(live) = &mut entry.live else {
                continue;
            };
            let bounds = if self.hidden || area.is_empty() {
                None
            } else if let Some(owner) = self.fullscreen_page {
                // Preserve both panes and their ratio while the player is open.
                (owner == live.view).then_some(area)
            } else if split == Some(entry.info.id) {
                Some(Rect::new(
                    area.x + divider + self.divider_width,
                    area.y,
                    available - divider,
                    area.h,
                ))
            } else if entry.info.active {
                Some(Rect {
                    w: if split.is_some() { divider } else { area.w },
                    ..area
                })
            } else {
                None
            };
            let viewport = bounds.map(|bounds| Viewport {
                bounds,
                ..self.viewport
            });
            if live.last_viewport != viewport {
                live.page.place(viewport)?;
                live.last_viewport = viewport;
            }
        }
        Ok(())
    }

    pub fn split_with(&mut self, left: TabId, right: TabId) -> Result<()> {
        ensure!(left != right, "cannot split a tab with itself");
        self.wake(left)?;
        if let Err(error) = self.wake(right) {
            // The left page may have been created before the right one failed.
            self.layout()?;
            return Err(error);
        }
        self.mark_active(left);
        self.split = Some(right);
        self.ratio = 50;
        self.layout()
    }

    pub fn unsplit(&mut self, remove: Option<TabId>) {
        if let Some(right) = self.split.take() {
            if remove == Some(self.active) {
                self.mark_active(right);
            }
        }
        self.ratio = 50;
    }

    pub fn move_tab(&mut self, id: TabId, destination: usize) -> Result<()> {
        let index = self.index(id)?;
        let entry = self.entries.remove(index);
        self.entries
            .insert(destination.min(self.entries.len()), entry);
        Ok(())
    }

    fn candidates(&self, idle: Duration) -> impl Iterator<Item = (&Live, Instant, Duration)> {
        self.entries.iter().filter_map(move |entry| {
            let live = entry.live.as_ref()?;
            if entry.info.active
                || self.split == Some(entry.info.id)
                || entry.stays_awake()
                || entry.disposable
                || entry.info.loading
                || std::rc::Rc::strong_count(&live.downloads) > 1
            {
                return None;
            }
            let mut delay = idle.saturating_sub(entry.last_used.elapsed());
            if let Some(checked) = live.last_probe.get().filter(|t| *t >= entry.last_used) {
                delay = delay.max(Duration::from_secs(60).saturating_sub(checked.elapsed()));
            }
            Some((live, entry.last_used, delay))
        })
    }

    pub(crate) fn idle_delay(&self, idle: Duration) -> Duration {
        // A newly hidden tab cannot be due earlier than `idle` from now.
        // Batch near-simultaneous expirations and avoid polling active views.
        self.candidates(idle)
            .map(|(_, _, delay)| delay)
            .min()
            .unwrap_or(idle)
            .max(Duration::from_secs(5))
    }

    pub(crate) fn check_inactive(&self, idle: Duration) -> Vec<(ViewId, Instant, FormResponse)> {
        self.candidates(idle)
            .filter_map(|(live, stamp, delay)| {
                if !delay.is_zero() {
                    return None;
                }
                live.last_probe.set(Some(Instant::now()));
                if live.page.playing_audio() {
                    return None;
                }
                // Only a boolean leaves the document. An inaccessible frame,
                // missing script, exception or timeout vetoes the discard.
                let (send, receive) = tokio::sync::oneshot::channel();
                live.page.evaluate(CHECK_FORMS, send);
                Some((live.view, stamp, receive))
            })
            .collect()
    }

    pub(crate) fn suspend_checked(&mut self, view: ViewId, stamp: Instant) {
        if self.split == Some(view.tab) {
            return;
        }
        if let Some(entry) = self.source(view) {
            if !entry.info.active
                && !entry.info.loading
                && !entry.disposable
                && !entry.stays_awake()
                && entry.last_used == stamp
                && entry.live.as_ref().is_some_and(|l| {
                    std::rc::Rc::strong_count(&l.downloads) == 1 && !l.page.playing_audio()
                })
            {
                entry.live = None;
                entry.info.suspended = true;
            }
        }
    }

    pub fn apply(&mut self, action: Action) -> Result<()> {
        self.change(self.active, action).map(|_| ())
    }

    /// Like a restored tab: keep the current focus and split, wake on selection.
    #[cfg(any(test, windows, target_os = "linux"))]
    pub(crate) fn open_background(&mut self, source: ViewId, link: &str) -> Result<()> {
        ensure!(
            self.visible(source) && !self.is_disposable(source.tab),
            "invalid source tab"
        );
        ensure!(self.entries.len() < 500, "tab limit reached");
        let index = self.index(source.tab)? + 1;
        let url = web_url(link)?;
        self.entries
            .insert(index, Entry::new(self.next, url, String::new()));
        self.next += 1;
        Ok(())
    }

    fn new_tab(&mut self, location: Option<String>, disposable: bool) -> Result<TabId> {
        ensure!(self.entries.len() < 500, "tab limit reached");
        let id = self.next;
        self.next += 1;
        let mut entry = Entry::new(id, NEWTAB_URL.into(), String::new());
        entry.disposable = disposable;
        self.entries.push(entry);
        if let Err(e) = self.load(id, location.unwrap_or_else(|| NEWTAB_URL.into())) {
            self.entries.pop();
            return Err(e);
        }
        self.split = None;
        self.mark_active(id);
        self.layout()?;
        Ok(id)
    }

    fn change(&mut self, id: TabId, action: Action) -> Result<Response> {
        let selected = match action {
            Action::List => {
                let ordinary = self
                    .with_privacy()
                    .filter_map(|(tab, private)| (!private).then_some(tab));
                return Ok(Response::Now(json!(ordinary.collect::<Vec<_>>())));
            }
            Action::NewTab(location) => self.new_tab(location, false)?,
            Action::Open(url) => {
                self.load(id, url)?;
                self.layout()?;
                id
            }
            Action::Activate(id) => {
                self.wake(id)?;
                if self.split == Some(id) {
                    self.split = Some(self.active);
                } else if id != self.active {
                    self.split = None;
                }
                self.mark_active(id);
                self.layout()?;
                id
            }
            Action::Close(id) => {
                let index = self.index(id)?;
                let mut removed = self.entries.remove(index);
                removed.complete(Err(anyhow!("tab closed")));
                if self.entries.is_empty() {
                    let mut blank = Entry::new(self.next, NEWTAB_URL.into(), "New tab".into());
                    blank.info.active = true;
                    self.entries.push(blank);
                    self.next += 1;
                }
                if id == self.active {
                    let previous = (removed.disposable
                        && self.index(self.session_active).is_ok()
                        && !self.entries.iter().any(|e| e.disposable))
                    .then_some(self.session_active);
                    self.mark_active(
                        self.split
                            .or(previous)
                            .unwrap_or(self.entries[index.min(self.entries.len() - 1)].info.id),
                    );
                    self.split = None;
                    self.wake(self.active)?;
                } else if self.split == Some(id) {
                    self.split = None;
                }
                self.layout()?;
                return Ok(Response::Now(json!({"closed":id,"active":self.active})));
            }
            Action::Navigate(nav) => {
                let index = self.index(id)?;
                let entry = &mut self.entries[index];
                if nav != Navigation::Stop {
                    ensure!(
                        entry.pending.as_ref().is_none_or(Reply::is_closed),
                        "navigation already pending"
                    );
                }
                entry.page()?.navigate(nav)?;
                if nav == Navigation::Stop {
                    entry.complete(Err(anyhow!("navigation stopped")));
                } else {
                    entry.info.loading = true;
                    entry.traversing_history =
                        matches!(nav, Navigation::Back | Navigation::Forward);
                }
                id
            }
            Action::Evaluate(_) | Action::Screenshot => bail!("a reply channel is required"),
        };
        let entry = &self.entries[self.index(selected)?];
        if entry.info.loading && entry.pending.as_ref().is_none_or(Reply::is_closed) {
            Ok(Response::AfterLoad(selected))
        } else {
            Ok(Response::Now(json!(entry.info)))
        }
    }

    pub fn handle(&mut self, request: Request) {
        let Request { tab, action, reply } = request;
        if reply.is_closed() {
            return;
        }
        let id = tab.unwrap_or(self.active);
        // The UI disallows automated disposable tabs. Enforce the boundary
        // here too for requests from extension popups and queued commands.
        let target = match action {
            Action::Activate(target) | Action::Close(target) => Some(target),
            Action::List | Action::NewTab(_) => None,
            _ => Some(id),
        };
        if target.is_some_and(|target| self.is_disposable(target)) {
            let _ = reply.send(Err(anyhow!("unknown tab ID")));
            return;
        }
        let result = match action {
            Action::Evaluate(_) | Action::Screenshot => {
                match self.index(id).and_then(|i| {
                    let entry = &self.entries[i];
                    // WebView2 can defer evaluation until navigation finishes;
                    // Wry on GTK can additionally discard the pending callback.
                    ensure!(!entry.info.loading, bun_automation::PageNotReady::Loading);
                    entry.page()
                }) {
                    Ok(page) => {
                        if let Action::Evaluate(expression) = action {
                            page.evaluate(&expression, reply);
                        } else if self.visible_pages().any(|(tab, _)| tab == id) {
                            page.screenshot(reply);
                        } else {
                            let _ = reply.send(Err(anyhow!(
                                "select the tab and close overlays before capture"
                            )));
                        }
                        return;
                    }
                    Err(e) => Err(e),
                }
            }
            other => self.change(id, other),
        };
        match result {
            Ok(Response::Now(value)) => {
                let _ = reply.send(Ok(Output::Json(value)));
            }
            Ok(Response::AfterLoad(id)) => {
                if let Ok(index) = self.index(id) {
                    self.entries[index].pending = Some(reply);
                }
            }
            Err(error) => {
                let _ = reply.send(Err(error));
            }
        }
    }

    fn source(&mut self, view: ViewId) -> Option<&mut Entry> {
        self.entries
            .iter_mut()
            .find(|entry| entry.live.as_ref().is_some_and(|p| p.view == view))
    }

    pub fn started(&mut self, view: ViewId, url: String) {
        if let Some(entry) = self.source(view) {
            entry.last_used = Instant::now();
            // Both native adapters send Started at document commit.
            entry.previous = None;
            entry.traversing_history = false;
            entry.icon = None;
            entry.info.url = url;
            entry.info.loading = true;
        }
    }

    pub fn loaded(&mut self, view: ViewId, url: String) -> Option<&Tab> {
        let entry = self.source(view)?;
        if !entry.info.loading {
            return None;
        }
        entry.info.url = url;
        entry.complete(Ok(()));
        Some(&entry.info)
    }

    pub fn location(&mut self, view: ViewId, url: String) {
        if let Some(entry) = self.source(view) {
            // Fragments and History API entries may commit without any
            // document load. Accept a same-document notification only for
            // history traversal or the exact fragment requested on this page.
            // A provisional URI for an ordinary request cannot confirm it.
            let fragment = entry.info.url == url
                && entry.previous.as_ref().is_some_and(|(previous, _, _)| {
                    previous != &url && previous.split('#').next() == url.split('#').next()
                });
            let finished = entry.traversing_history || fragment;
            entry.info.url = url;
            if finished {
                if let Some((_, title, icon)) = entry.previous.take() {
                    entry.info.title = title;
                    entry.icon = icon;
                }
                entry.complete(Ok(()));
            }
        }
    }

    pub fn failed(&mut self, view: ViewId, message: String) {
        if let Some(entry) = self.source(view) {
            if message == crate::phishing::BLOCKED {
                // A policy veto keeps the old document. Its address must remain
                // visible even when the rejected URL came from a redirect.
                entry.restore_previous();
            }
            entry.complete(Err(anyhow!(message)));
        }
    }

    /// An attachment ends a navigation without committing a new document.
    /// Links with `download` can also fire while a different URL is loading.
    pub fn interrupted(&mut self, view: ViewId, download_url: Option<&str>) {
        if let Some(entry) = self.source(view) {
            if entry.info.loading && download_url.is_none_or(|url| entry.info.url == url) {
                entry.interrupted();
            }
        }
    }

    pub fn title(&mut self, view: ViewId, title: String) -> Option<&Tab> {
        let entry = self.source(view)?;
        if title.trim().is_empty() || title == entry.info.title {
            return None;
        }
        entry.info.title = title;
        Some(&entry.info)
    }
}
