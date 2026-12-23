use super::*;
use std::cell::{Cell, OnceCell};
use std::sync::OnceLock;
use windows::Win32::{
    Foundation::HWND,
    UI::WindowsAndMessaging::{KillTimer, SetTimer},
};

struct Job {
    timer: usize,
    run: Box<dyn FnOnce()>,
}

thread_local! {
    static PENDING: Cell<Option<Job>> = const { Cell::new(None) };
    static READY: Cell<Option<(Arc<Window>, FirstPage)>> = const { Cell::new(None) };
}

// Wry 0.53 pumps Win32 messages while waiting for the shell controller.
// Dispatch once on that STA, outside WebView2 completion callbacks. Remove
// the timer first: building the child also pumps messages.
unsafe extern "system" fn start(_: HWND, _: u32, timer: usize, _: u32) {
    let Some(job) = PENDING.take() else { return };
    if job.timer != timer {
        PENDING.set(Some(job));
        return;
    }
    let _ = KillTimer(None, timer);
    (job.run)();
}

fn cancel() {
    if let Some(job) = PENDING.take() {
        // SAFETY: the timer belongs to the calling thread, with no HWND.
        let _ = unsafe { KillTimer(None, job.timer) };
    }
}

fn schedule(run: impl FnOnce() + 'static) {
    cancel();
    // SAFETY: the callback only uses thread-local state and verifies the ID.
    let timer = unsafe { SetTimer(None, 0, 0, Some(start)) };
    if timer != 0 {
        PENDING.set(Some(Job {
            timer,
            run: Box::new(run),
        }));
    }
}

// The shell may finish before the timer fires. Never wait for the job or
// transfer a child to another window; the normal builder is the fallback.
pub(super) fn take(window: &Arc<Window>) -> Option<FirstPage> {
    cancel();
    let (parent, page) = READY.take()?;
    Arc::ptr_eq(&parent, window).then_some(page)
}

// Wry needs the callbacks at construction. The tab identity and senders
// arrive after session restore. Only window.open runs off the GUI thread.
pub(super) struct FirstPage {
    web: WebView,
    target: Rc<OnceCell<(ViewId, Events)>>,
    opened: Arc<OnceLock<tokio::sync::mpsc::Sender<String>>>,
    blocked: Arc<AtomicUsize>,
}

impl PageProfile {
    pub(crate) fn schedule_first_page(self: &Rc<Self>, window: Arc<Window>) {
        let profile = self.clone();
        schedule(move || {
            if let Ok(page) = profile.first_page(&window) {
                READY.set(Some((window, page)));
            }
        });
    }

    fn first_page(&self, window: &Window) -> Result<FirstPage> {
        let target = Rc::new(OnceCell::new());
        let opened = Arc::new(OnceLock::<tokio::sync::mpsc::Sender<String>>::new());
        let events = target.clone();
        let urls = opened.clone();
        let blocked = Arc::new(AtomicUsize::new(0));
        let mut context = self.context.try_borrow_mut()?;
        let web = self
            .page_builder(
                &mut context,
                Rect::new(0, 0, 1, 1),
                move || events.get().cloned(),
                move |url| {
                    if let Some(sender) = urls.get() {
                        let _ = sender.try_send(url);
                    }
                },
                blocked.clone(),
            )
            .with_visible(false)
            .with_browser_accelerator_keys(false)
            .build_as_child(window)?;
        Ok(FirstPage {
            web,
            target,
            opened,
            blocked,
        })
    }
}

impl Parent {
    pub(in crate::engine::system) fn take_first(
        &self,
        view: ViewId,
        events: &Events,
        opened: &tokio::sync::mpsc::Sender<String>,
        area: Rect,
    ) -> Option<(WebView, Arc<AtomicUsize>)> {
        let first = self.first.take()?;
        first.target.set((view, events.clone())).ok()?;
        first.opened.set(opened.clone()).ok()?;
        first.web.set_bounds(bounds(area)).ok()?;
        first.web.set_visible(true).ok()?;
        Some((first.web, first.blocked))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancelled_job_ignores_already_queued_timer_message() {
        let fired = Rc::new(Cell::new(false));
        let flag = fired.clone();
        schedule(move || flag.set(true));
        let job = PENDING.take().unwrap();
        let timer = job.timer;
        PENDING.set(Some(job));
        cancel();
        // SAFETY: simulate a late WM_TIMER on the creating thread.
        unsafe { start(HWND::default(), 0, timer, 0) };
        assert!(!fired.get());
    }

    #[test]
    fn startup_job_runs_once_even_with_nested_dispatch() {
        let fired = Rc::new(Cell::new(0));
        let count = fired.clone();
        schedule(move || {
            assert!(PENDING.take().is_none());
            count.set(count.get() + 1);
        });
        let job = PENDING.take().unwrap();
        let timer = job.timer;
        PENDING.set(Some(job));
        // SAFETY: simulate dispatch on the thread that owns the timer.
        unsafe {
            start(HWND::default(), 0, timer.wrapping_add(1), 0);
            assert_eq!(fired.get(), 0);
            start(HWND::default(), 0, timer, 0);
            start(HWND::default(), 0, timer, 0);
        }
        assert_eq!(fired.get(), 1);
    }
}
