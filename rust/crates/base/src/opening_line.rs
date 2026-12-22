//! src/opening-line.js: the OPENING line of one target on the screen of `ksproxy start`. The screen shows it only for
//! an open that takes long, or at once for an open that may start an ssh that asks its own question on the terminal.

use crate::traits::Boxed;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use tokio::sync::watch;
use tokio::task::AbortHandle;

/// How long the open of a target may take before its line is shown.
pub const OPENING_MS: u64 = 2000;

/// The terminal, as far as the line needs it (`terminal.exclusive`).
pub trait Exclusive: Send + Sync {
    /// Runs `work` once no question of the terminal is open, and tells it whether it had to wait for one. A terminal
    /// that fails never runs it.
    fn run<'a>(&'a self, work: Box<dyn FnOnce(bool) + Send + 'a>) -> Boxed<'a, ()>;
}

/// A terminal that never has a question open.
pub struct Free;

impl Exclusive for Free {
    fn run<'a>(&'a self, work: Box<dyn FnOnce(bool) + Send + 'a>) -> Boxed<'a, ()> {
        Box::pin(async move { work(false) })
    }
}

impl Inner {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    // Whether this call is the one that shows the line.
    fn begin(&self) -> bool {
        let mut state = self.state();
        let first = state.phase == Phase::Idle && !*self.stop.borrow();
        if first {
            state.phase = Phase::Waiting;
        }
        first
    }

    fn show_if_waiting(&self) {
        let mut state = self.state();
        if state.phase != Phase::Waiting || *self.stop.borrow() {
            return;
        }
        state.phase = Phase::Shown;
        drop(state);
        (self.show)();
    }

    // When the timer fires while a question is open, it starts again once the question ended.
    async fn timer(self: Arc<Self>) {
        let mut again = true;
        while again {
            again = false;
            tokio::time::sleep(Duration::from_millis(self.ms)).await;
            let work = Box::new(|waited: bool| {
                if waited && self.state().phase == Phase::Waiting {
                    again = true;
                } else {
                    self.show_if_waiting();
                }
            });
            self.exclusive.run(work).await;
        }
    }
}

/// The notice of one open. The line is shown once at most, never after `end` or after the stop signal.
pub struct Notice {
    inner: Option<Arc<Inner>>,
}

struct Inner {
    show: Box<dyn Fn() + Send + Sync>,
    ms: u64,
    exclusive: Arc<dyn Exclusive>,
    stop: watch::Receiver<bool>,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    phase: Phase,
    timer: Option<AbortHandle>,
}

#[derive(Default, PartialEq)]
enum Phase {
    #[default]
    Idle,
    Waiting,
    Shown,
    Ended,
}

impl Notice {
    /// The value with nothing set, or made from what is given.
    pub fn new(
        show: Box<dyn Fn() + Send + Sync>,
        ms: u64,
        exclusive: Arc<dyn Exclusive>,
        stop: watch::Receiver<bool>,
    ) -> Self {
        let inner = Inner {
            show,
            ms,
            exclusive,
            stop,
            state: Mutex::default(),
        };
        Notice {
            inner: Some(Arc::new(inner)),
        }
    }

    /// The notice for a caller that shows none.
    pub fn none() -> Self {
        Notice { inner: None }
    }

    /// Shows the line at once, after a question that is open.
    pub async fn now(&self) {
        let Some(inner) = &self.inner else {
            return;
        };
        if !inner.begin() {
            return;
        }
        inner.exclusive.run(Box::new(|_| inner.show_if_waiting())).await;
    }

    /// Starts the timer of `ms`. The time of a question does not count.
    pub fn start(&self) {
        let Some(inner) = &self.inner else {
            return;
        };
        if !inner.begin() {
            return;
        }
        let task = tokio::spawn(inner.clone().timer());
        inner.state().timer = Some(task.abort_handle());
    }

    /// From now on nothing is shown.
    pub fn end(&self) {
        if let Some(inner) = &self.inner {
            let mut state = inner.state();
            state.phase = Phase::Ended;
            if let Some(timer) = state.timer.take() {
                timer.abort();
            }
        }
    }
}

/// As the `finally` of the JavaScript: an open that is dropped (a time limit, `select!`) ends its notice.
impl Drop for Notice {
    fn drop(&mut self) {
        self.end();
    }
}

/// What `start` gives to show the line: `opening` of the JavaScript.
pub struct Opening {
    pub show: Arc<dyn Fn(Value) + Send + Sync>,
    pub ms: Option<u64>,
    pub exclusive: Option<Arc<dyn Exclusive>>,
}

/// The notice of the open of one target, or of one port of the owner; none when the caller shows none. The line shows
/// the description, never the connection.
pub fn notice_of(
    kind: &str,
    name: &str,
    description: &Value,
    opening: Option<&Opening>,
    stop: watch::Receiver<bool>,
) -> Notice {
    let Some(opening) = opening else {
        return Notice::none();
    };
    // A description that is not a text, which no kind gives today, is shown as none.
    let message = description.as_str().unwrap_or_default();
    let entry = json!({"event": "target_opening", "kind": kind, "target": name, "message": message});
    let show = opening.show.clone();
    let exclusive = opening.exclusive.clone().unwrap_or_else(|| Arc::new(Free));
    Notice::new(
        Box::new(move || show(entry.clone())),
        opening.ms.unwrap_or(OPENING_MS),
        exclusive,
        stop,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    type Shown = Arc<Mutex<Vec<&'static str>>>;
    type Line = Box<dyn Fn() + Send + Sync>;

    fn lines() -> (Shown, impl Fn(&'static str) -> Line) {
        let shown = Arc::new(Mutex::new(Vec::new()));
        let into = shown.clone();
        (shown, move |text| {
            let into = into.clone();
            Box::new(move || into.lock().unwrap().push(text))
        })
    }

    fn free() -> Arc<dyn Exclusive> {
        Arc::new(Free)
    }

    fn never() -> watch::Receiver<bool> {
        watch::channel(false).1
    }

    async fn wait(ms: u64) {
        tokio::time::sleep(Duration::from_millis(ms)).await;
    }

    /// A terminal with a question that is open until the test ends it, as `terminal.exclusive`.
    #[derive(Default)]
    struct Terminal {
        turn: tokio::sync::Mutex<()>,
        calls: AtomicUsize,
    }

    impl Exclusive for Terminal {
        fn run<'a>(&'a self, work: Box<dyn FnOnce(bool) + Send + 'a>) -> Boxed<'a, ()> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Box::pin(async move {
                let (waited, _turn) = match self.turn.try_lock() {
                    Ok(turn) => (false, turn),
                    Err(_) => (true, self.turn.lock().await),
                };
                work(waited);
            })
        }
    }

    /// A terminal that fails.
    struct Gone(AtomicUsize);

    impl Exclusive for Gone {
        fn run<'a>(&'a self, _: Box<dyn FnOnce(bool) + Send + 'a>) -> Boxed<'a, ()> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Box::pin(async {})
        }
    }

    // test/opening-line.test.js: the late OPENING line
    #[tokio::test(start_paused = true)]
    async fn the_late_line_is_shown_after_ms_and_never_after_the_end() {
        assert_eq!(OPENING_MS, 2000);
        let (shown, show) = lines();
        let late = Notice::new(show("late"), OPENING_MS, free(), never());
        late.start();
        wait(1999).await;
        assert!(shown.lock().unwrap().is_empty());
        wait(2).await;
        assert_eq!(*shown.lock().unwrap(), ["late"]);
        late.end();
        late.start();
        late.now().await;
        let quick = Notice::new(show("quick"), 60_000, free(), never());
        quick.start();
        quick.end();
        wait(120_000).await;
        assert_eq!(*shown.lock().unwrap(), ["late"]);
    }

    // test/opening-line.test.js: the line waits for a question, and is dropped when the open ended meanwhile
    #[tokio::test(start_paused = true)]
    async fn an_open_that_ends_during_a_question_shows_nothing() {
        let terminal = Arc::new(Terminal::default());
        let question = terminal.turn.lock().await;
        let (shown, show) = lines();
        let notice = Notice::new(show("line"), 1, terminal.clone(), never());
        notice.start();
        wait(10).await;
        assert!(shown.lock().unwrap().is_empty());
        notice.end();
        drop(question);
        wait(10).await;
        assert!(shown.lock().unwrap().is_empty());
    }

    // test/opening-line.test.js: a timer that fires while a question is open starts again once it ends
    #[tokio::test(start_paused = true)]
    async fn the_time_of_a_question_does_not_count() {
        let terminal = Arc::new(Terminal::default());
        let question = terminal.turn.lock().await;
        let (shown, show) = lines();
        let notice = Notice::new(show("line"), 100, terminal.clone(), never());
        notice.start();
        wait(500).await;
        drop(question);
        wait(50).await;
        assert!(shown.lock().unwrap().is_empty(), "nothing at the end of the question");
        wait(100).await;
        assert_eq!(*shown.lock().unwrap(), ["line"]);
        assert_eq!(terminal.calls.load(Ordering::SeqCst), 2);

        let question = terminal.turn.lock().await;
        let quiet = Notice::new(show("quiet"), 100, terminal.clone(), never());
        quiet.start();
        wait(150).await;
        drop(question);
        wait(50).await;
        quiet.end();
        wait(500).await;
        assert_eq!(*shown.lock().unwrap(), ["line"]);
    }

    // test/opening-line.test.js: the signal of the open
    #[tokio::test(start_paused = true)]
    async fn no_line_after_a_stop() {
        let (shown, show) = lines();
        let (stop, signal) = watch::channel(false);
        let stopped = Notice::new(show("stopped"), 1, free(), signal.clone());
        stopped.start();
        stop.send(true).unwrap();
        wait(10).await;
        let late = Notice::new(show("late"), 1, free(), signal);
        late.now().await;
        late.start();
        wait(10).await;
        assert!(shown.lock().unwrap().is_empty());
    }

    // test/opening-line.test.js: now
    #[tokio::test(start_paused = true)]
    async fn now_shows_at_once_after_a_question_and_never_twice() {
        let (shown, show) = lines();
        let terminal = Arc::new(Terminal::default());
        let notice = Arc::new(Notice::new(show("now"), 1, terminal.clone(), never()));
        let question = terminal.turn.lock().await;
        let waiting = tokio::spawn({
            let notice = notice.clone();
            async move { notice.now().await }
        });
        wait(10).await;
        assert!(shown.lock().unwrap().is_empty());
        drop(question);
        waiting.await.unwrap();
        notice.now().await;
        notice.start();
        notice.end();
        wait(10).await;
        assert_eq!(*shown.lock().unwrap(), ["now"]);

        let gone = Arc::new(Gone(AtomicUsize::new(0)));
        let failing = Notice::new(show("x"), 1, gone.clone(), never());
        failing.now().await;
        failing.start();
        let late = Notice::new(show("y"), 1, gone.clone(), never());
        late.start();
        wait(10).await;
        assert_eq!(gone.0.load(Ordering::SeqCst), 2);
        assert_eq!(*shown.lock().unwrap(), ["now"]);
    }

    #[tokio::test(start_paused = true)]
    async fn the_notice_of_a_target_shows_its_description_only() {
        let shown = Arc::new(Mutex::new(Vec::new()));
        let into = shown.clone();
        let opening = Opening {
            show: Arc::new(move |entry| into.lock().unwrap().push(entry.to_string())),
            ms: Some(1),
            exclusive: None,
        };
        for description in [json!("the shop database"), json!(7), Value::Null] {
            notice_of("postgres", "db1", &description, Some(&opening), never())
                .now()
                .await;
        }
        assert_eq!(
            *shown.lock().unwrap(),
            [
                r#"{"event":"target_opening","kind":"postgres","target":"db1","message":"the shop database"}"#,
                r#"{"event":"target_opening","kind":"postgres","target":"db1","message":""}"#,
                r#"{"event":"target_opening","kind":"postgres","target":"db1","message":""}"#,
            ]
        );
        let none = notice_of("postgres", "db1", &json!("x"), None, never());
        none.start();
        none.now().await;
        none.end();
        let default = Opening { ms: None, ..opening };
        let waits = notice_of("ssh", "web1", &json!(""), Some(&default), never());
        waits.start();
        wait(1999).await;
        assert_eq!(shown.lock().unwrap().len(), 3);
        wait(2).await;
        assert_eq!(shown.lock().unwrap().len(), 4);
    }

    // As the `finally` of the JavaScript: a dropped open ends its notice.
    #[tokio::test(start_paused = true)]
    async fn a_notice_that_is_dropped_shows_nothing_more() {
        let (shown, show) = lines();
        let notice = Notice::new(show("late"), 10, free(), never());
        notice.start();
        drop(notice);
        wait(100).await;
        assert!(shown.lock().unwrap().is_empty());
    }
}
