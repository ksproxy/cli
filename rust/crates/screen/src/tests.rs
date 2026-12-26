//! The controller, driven through what `start` gives it: the rows (`observe` and the sink), with a stand-in for the
//! terminal and a clock that only moves when the test says.

use super::*;
use crate::keys::Key;
use crate::testing::{Grid, Pad};
use crate::view::without_colour;
use crate::view::{REVERSE, places_in};
use ksp_base::traits::{Boxed, stopped};
use ksp_wire::log_format::id_of;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{MutexGuard, PoisonError};
use tokio::sync::watch;

const NOW: &str = "2026-11-20T14:20:10.000Z";

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

// The rows of start, as far as the screen needs them.
#[derive(Default)]
struct Rowing {
    counter: AtomicU64,
    sink: Mutex<Option<Arc<dyn Sink>>>,
    normal: Mutex<String>,
}

impl RowsSide for Arc<Rowing> {
    fn id(&self) -> u64 {
        self.counter.fetch_add(1, Ordering::SeqCst) + 1
    }
    fn attach(&self, sink: Arc<dyn Sink>) {
        *lock(&self.sink) = Some(sink);
    }
    fn detach(&self) {
        *lock(&self.sink) = None;
    }
    fn write_error(&self, text: &str) {
        lock(&self.normal).push_str(text);
    }
}

// A real terminal stand-in for the questions before the screen opens.
#[derive(Default)]
struct Real {
    log: Mutex<Vec<String>>,
    cannot: bool,
}

impl Real {
    fn note_down(&self, what: &str) {
        lock(&self.log).push(what.to_owned());
    }
}

impl Exclusive for Real {
    fn run<'a>(&'a self, work: Box<dyn FnOnce(bool) + Send + 'a>) -> Boxed<'a, ()> {
        self.note_down("run");
        Box::pin(async move { work(false) })
    }
}

struct RealTurn<'a>(&'a Real);

impl Turn for RealTurn<'_> {
    fn ask<'a>(&'a mut self, prompt: &'a str, _stop: Option<Stop>) -> Boxed<'a, Typed> {
        self.0.note_down(&format!("ask {prompt}"));
        Box::pin(async { Typed::Text("before".into()) })
    }
    fn note(&mut self, text: &str) {
        self.0.note_down(&format!("turn note {text}"));
    }
    fn ended(&self) -> bool {
        false
    }
}

impl OwnerTerminal for Real {
    fn can_ask(&self) -> bool {
        !self.cannot
    }
    fn exclusive(&self, hidden: bool) -> Boxed<'_, Box<dyn Turn + '_>> {
        self.note_down(&format!("exclusive {hidden}"));
        Box::pin(async move { Box::new(RealTurn(self)) as Box<dyn Turn + '_> })
    }
    fn note(&self, text: &str) {
        self.note_down(&format!("note {text}"));
    }
    fn ctrl_c_cancels<'a>(
        &'a self,
        _stop: Option<Stop>,
        _before_block: Option<Arc<dyn Fn() + Send + Sync>>,
        work: Boxed<'a, ()>,
    ) -> Boxed<'a, ()> {
        self.note_down("ctrlCCancels");
        work
    }
    fn stop(&self) {
        self.note_down("stop");
    }
    fn stopped(&self) -> bool {
        false
    }
}

struct Fixture {
    screen: Screen,
    rows: Arc<Rowing>,
    output: Grid,
    pad: Arc<Pad>,
    real: Arc<Real>,
    signals: broadcast::Sender<Signal>,
    heard: broadcast::Receiver<Signal>,
    clock: Arc<AtomicU64>,
    lines: Vec<String>,
    sent: Arc<Mutex<Vec<String>>>,
    // Whether the full screen still showed when a signal was sent.
    sent_over_the_screen: Arc<AtomicBool>,
    stored: Arc<Mutex<Vec<(String, String)>>>,
}

struct Setup {
    columns: usize,
    rows: usize,
    // No signal can come: the channel of them is gone.
    deaf: bool,
    env: Vec<(&'static str, &'static str)>,
    // The folder of the logs.
    state_dir: Option<String>,
    // When this start began, in milliseconds since 1970.
    began: i64,
    label: &'static str,
    several: bool,
    serves: &'static str,
    verbose: bool,
}

impl Default for Setup {
    fn default() -> Setup {
        Setup {
            columns: 80,
            rows: 16,
            deaf: false,
            env: vec![("NO_COLOR", "1")],
            state_dir: None,
            began: 0,
            label: "default",
            several: false,
            serves: "--all",
            verbose: false,
        }
    }
}

fn chosen(name: &str, kind: &str, description: &str) -> ChosenName {
    ChosenName {
        project: None,
        target: name.to_owned(),
        kind: kind.to_owned(),
        description: Some(description.to_owned()),
    }
}

fn targets() -> Vec<ChosenName> {
    vec![
        chosen("web1", "ssh", "web servers"),
        chosen("db1", "pg", "orders database"),
    ]
}

fn object(value: Value) -> Object {
    value.as_object().expect("an object").clone()
}

impl Setup {
    fn make(self, targets: Vec<ChosenName>) -> Fixture {
        let deaf = self.deaf;
        let rows = Arc::new(Rowing::default());
        let output = Grid::new(self.columns, self.rows);
        let pad = Pad::new();
        let real = Arc::new(Real::default());
        let (signals, heard) = broadcast::channel(64);
        let clock = Arc::new(AtomicU64::new(0));
        let mut env: Env = self.env.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        if let Some(dir) = &self.state_dir {
            env.insert("KSPROXY_STATE_DIR".to_owned(), dir.clone());
        }
        let (send, listen, time) = (signals.clone(), signals.clone(), clock.clone());
        let over = Arc::new(AtomicBool::new(false));
        let (seen_over, shown) = (over.clone(), output.clone());
        let screen = Screen::assemble(
            Parts {
                output: Arc::new(output.clone()),
                console: pad.clone(),
                send: Box::new(move |signal| {
                    seen_over.fetch_or(shown.model().alternate, Ordering::SeqCst);
                    send.send(signal).ok();
                }),
                listen: Box::new(move || {
                    if deaf {
                        broadcast::channel::<Signal>(1).1
                    } else {
                        listen.subscribe()
                    }
                }),
                clock: Box::new(move || Duration::from_millis(time.load(Ordering::SeqCst))),
                kinds: Arc::new(ksp_kinds::all()),
                env,
                label: self.label.into(),
                several: self.several,
                serves: self.serves.into(),
                verbose: self.verbose,
                began: self.began,
            },
            |_| (Box::new(rows.clone()), real.clone()),
        );
        screen.targets(&targets);
        Fixture {
            screen,
            rows,
            output,
            pad,
            real,
            signals,
            heard,
            clock,
            lines: Vec::new(),
            sent: Arc::default(),
            sent_over_the_screen: over,
            stored: Arc::default(),
        }
    }
}

fn fixture() -> Fixture {
    Setup::default().make(targets())
}

fn bare() -> Fixture {
    Setup::default().make(Vec::new())
}

impl Fixture {
    fn core(&self) -> &Arc<Core> {
        &self.screen.core
    }

    // What the screen would draw now.
    fn draw(&mut self) {
        if self.core().showing() {
            self.lines = self.core().compose();
        }
    }

    fn open(&mut self) {
        self.screen.open().expect("open");
        self.draw();
    }

    fn keys(&mut self, keys: &[Key]) {
        for key in keys {
            self.core().on_key(key.clone());
        }
        self.draw();
    }

    // Each sign of the text is a key.
    fn typed(&mut self, text: &str) {
        let keys: Vec<Key> = text.chars().map(Key::Sign).collect();
        self.keys(&keys);
    }

    fn pass(&self, ms: u64) {
        self.clock.fetch_add(ms, Ordering::SeqCst);
    }

    fn record(&mut self, entry: Value, project: Option<&str>) {
        self.core().observe(RowInfo {
            id: None,
            entry: Some(object(entry)),
            said: None,
            project: project.map(str::to_owned),
            stream: Which::Stdout,
        });
        self.draw();
    }

    fn info(&mut self, id: u64, entry: Value) {
        self.core().observe(RowInfo {
            id: Some(id),
            entry: Some(object(entry)),
            said: None,
            project: None,
            stream: Which::Stdout,
        });
    }

    fn text(&mut self, name: Which, text: &str, whole: bool) {
        self.core().text(name, text, whole);
        self.draw();
    }

    // A row as show of start gives it: its entry first, then its text.
    fn row(&mut self, id: u64, entry: Value, text: &str) {
        let short = id_of(Some(&object(entry.clone()))).to_owned();
        self.info(id, entry);
        self.text(Which::Stdout, &format!("{short:<8}  {text}\n"), true);
    }

    fn started(&mut self, call_id: &str, id: u64, text: &str) {
        self.core().started(Started {
            call_id: call_id.to_owned(),
            id,
            text: text.to_owned(),
            ts: Some(NOW.to_owned()),
        });
        self.draw();
    }

    fn all(&self) -> String {
        self.lines.join("\n")
    }

    fn has(&self, text: &str) -> bool {
        self.all().contains(text)
    }

    fn line(&self, part: impl Fn(&str) -> bool) -> bool {
        self.lines.iter().any(|line| part(line))
    }

    fn bottom(&self) -> &str {
        self.lines.last().map_or("", String::as_str)
    }

    fn selected(&self) -> String {
        let plain = self
            .lines
            .iter()
            .map(|line| line.replace(REVERSE, "").replace("\u{1b}[0m", ""));
        plain.into_iter().find(|line| line.starts_with('>')).unwrap_or_default()
    }

    fn ready(&mut self) {
        self.record(up("web1", "ssh", "2 rules"), None);
        self.record(up("db1", "pg", "1 rule"), None);
        self.open();
    }

    fn register(&self, reconnect: ReconnectFails, write_error: Option<&'static str>) {
        let (sent, stored) = (self.sent.clone(), self.stored.clone());
        let reconnect_of: Reconnect = Arc::new(move |name: String, send: Reply| {
            lock(&sent).push(name.clone());
            send(&Message::Line(format!("ssh {name} UP")));
            send(&Message::Error("WARN slow".into()));
            send(&Message::Wait);
            send(&Message::Login("x".into()));
            Box::pin(async move { !matches!(reconnect, ReconnectFails::Yes) })
        });
        self.core().add_project(Project {
            project: None,
            reconnect: reconnect_of,
            write: Arc::new(move |name: String, value: String| {
                if let Some(error) = write_error {
                    return Box::pin(async move { Err(error.to_owned()) });
                }
                lock(&stored).push((name, value));
                Box::pin(async { Ok(()) })
            }),
            rule_text: Arc::new(|_, _, _, _| None),
            item: Arc::new(|_| None),
        });
    }

    fn heard(&mut self) -> Vec<Signal> {
        std::iter::from_fn(|| self.heard.try_recv().ok()).collect()
    }

    // Lets the spawned work run, then draws.
    async fn settle(&mut self) {
        for _ in 0..20 {
            tokio::task::yield_now().await;
        }
        self.draw();
    }
}

#[derive(Clone, Copy)]
enum ReconnectFails {
    No,
    Yes,
}

fn up(target: &str, kind: &str, count: &str) -> Value {
    json!({"ts": NOW, "event": "target_up", "kind": kind, "target": target, "count": count})
}

fn entry(event: &str, target: &str, message: &str) -> Value {
    let kind = if target == "db1" { "pg" } else { "ssh" };
    json!({"ts": NOW, "event": event, "kind": kind, "target": target, "message": message})
}

fn call(extra: Value) -> Value {
    let mut entry = object(json!({"ts": NOW, "event": "call", "kind": "ssh", "target": "web1",
        "decision": "allowed", "command": "uptime", "exitCode": 0, "durationMs": 400}));
    entry.extend(object(extra));
    entry.into()
}

fn pad(id: u64) -> String {
    format!("{id:>5}")
}

fn message() -> Value {
    json!({"type": "message", "ts": NOW, "message": "x"})
}

fn reversed(text: &str) -> String {
    format!("{REVERSE}{text}\u{1b}[0m")
}

#[tokio::test]
async fn the_main_screen() {
    let mut w = fixture();
    w.ready();
    w.row(
        1,
        call(json!({"callId": "3f9a1c0b00000001"})),
        "14:19:58  ssh   web1    ok          0.4s  uptime",
    );
    let ls = call(json!({"command": "ls", "callId": "c51b8f3e00000002"}));
    w.row(2, ls, "14:20:03  ssh   web1    ok          0.1s  ls");
    let expected = [
        " ksproxy  default  running  2 targets: 2 up".to_owned(),
        " KIND    STATUS    NAME  DESCRIPTION      ALLOWED".to_owned(),
        " \u{100000}  ssh  UP        web1  web servers      2 rules".to_owned(),
        " \u{100006}  pg   UP        db1   orders database  1 rule".to_owned(),
        format!(" 2 up · 0 down {}", "─".repeat(65)),
        "  3f9a1c0b  14:19:58  ssh   web1    ok          0.4s  uptime".to_owned(),
        reversed("> c51b8f3e  14:20:03  ssh   web1    ok          0.1s  ls"),
        String::new(),
        String::new(),
        String::new(),
        String::new(),
        String::new(),
        String::new(),
        String::new(),
        format!("{} following", "─".repeat(70)),
        " ↑↓ select  v view  / search  f follow  tab switch  t hide table  ? more  q quit".to_owned(),
    ];
    assert_eq!(w.lines, expected);
}

#[tokio::test]
async fn a_long_row_is_cut_and_a_resize_draws_again() {
    let mut w = Setup {
        columns: 40,
        ..Setup::default()
    }
    .make(targets());
    w.ready();
    w.row(
        1,
        call(json!({})),
        "14:19:58  ssh   web1    ok          0.4s  a very long command that does not fit the window",
    );
    assert!(w.line(|line| line.contains('…')));
    w.output.resize(130, 16);
    w.core().signal(Signal::Resize);
    w.draw();
    assert!(w.has("does not fit the window"));
}

#[tokio::test]
async fn tab_moves_between_table_and_log() {
    let mut w = fixture();
    w.ready();
    w.keys(&[Key::Tab]);
    assert!(w.has("↑↓ select  v view  tab switch  t hide table  ? more  q quit"));
    assert!(w.line(|line| line.starts_with(&format!("{REVERSE}>\u{100000}  ssh"))));
    w.keys(&[Key::Down]);
    assert!(w.line(|line| line.starts_with(&format!("{REVERSE}>\u{100006}  pg"))));
    w.keys(&[Key::Tab]);
    assert!(w.has("/ search"));
}

#[tokio::test]
async fn t_hides_and_shows_the_table() {
    let mut w = fixture();
    w.ready();
    w.typed("t");
    assert!(!w.has("KIND"));
    w.keys(&[Key::Tab]);
    assert!(w.has("/ search"));
    w.typed("t");
    assert!(w.has("KIND"));
}

#[tokio::test]
async fn follow_during_a_scroll_up_ends_that_scroll() {
    for press in [Key::Sign('f'), Key::End] {
        let mut w = Setup {
            rows: 14,
            ..Setup::default()
        }
        .make(targets());
        w.open();
        for i in 1..=30 {
            w.row(i, message(), &format!("{}  line {i}", pad(i)));
        }
        let scroll = |w: &mut Fixture, steps: u32, every: u64| {
            for _ in 0..steps {
                w.pass(every);
                w.keys(&[Key::Up]);
            }
        };
        scroll(&mut w, 60, 16);
        assert!(w.selected().ends_with("line 1"), "{}", w.selected());
        w.pass(40);
        w.keys(std::slice::from_ref(&press));
        scroll(&mut w, 20, 16);
        scroll(&mut w, 3, 250);
        assert!(w.selected().ends_with("line 30"));
        assert!(w.has("following"));
        w.row(31, message(), &format!("{}  line 31", pad(31)));
        assert!(w.selected().ends_with("line 31"));
        w.pass(300);
        w.keys(&[Key::Up]);
        assert!(w.selected().ends_with("line 30"));
        assert!(w.has("paused"));
        w.pass(300);
        w.keys(&[press, Key::Up]);
        assert!(w.selected().ends_with("line 30"));
    }
}

#[tokio::test]
async fn follow_in_a_scroll_below_the_top_and_f_that_pauses() {
    let mut w = Setup {
        rows: 14,
        ..Setup::default()
    }
    .make(targets());
    w.open();
    for i in 1..=30 {
        w.row(i, message(), &format!("{}  line {i}", pad(i)));
    }
    w.keys(&[Key::Up, Key::Up, Key::Up, Key::Sign('f'), Key::Up, Key::Up]);
    assert!(w.selected().ends_with("line 30"));
    assert!(w.has("following"));
    w.keys(&[Key::Home]);
    assert!(w.selected().ends_with("line 1"));
    w.pass(300);
    w.typed("f");
    w.typed("f");
    assert!(w.has("paused"));
    w.keys(&[Key::Up]);
    assert!(w.selected().ends_with("line 29"));
}

#[tokio::test]
async fn up_pauses_and_f_and_end_follow_again() {
    let mut w = Setup {
        rows: 10,
        ..Setup::default()
    }
    .make(targets());
    w.ready();
    for id in 1..=12 {
        let text = format!("14:20:00  ssh   web1    ok  0.4s  c{id}");
        w.row(id, call(json!({"command": format!("c{id}")})), &text);
    }
    w.keys(&[Key::Up]);
    assert!(w.has("paused, 0 new lines"));
    w.row(
        13,
        call(json!({"command": "c13"})),
        "14:20:00  ssh   web1    ok  0.4s  c13",
    );
    assert!(w.has("paused, 1 new line"));
    w.typed("f");
    assert!(w.has("following"));
    w.typed("f");
    assert!(w.has("paused"));
    w.keys(&[Key::End]);
    assert!(w.has("following"));
    w.keys(&[Key::PageUp]);
    assert!(w.has("paused"));
    w.keys(&[Key::Home]);
    assert!(w.has("c1"));
    w.keys(&[Key::PageDown, Key::Down]);
    assert!(w.has("paused"));
}

#[tokio::test]
async fn search_keeps_only_the_rows_with_the_text() {
    let mut w = Setup {
        columns: 60,
        ..Setup::default()
    }
    .make(targets());
    w.ready();
    w.row(
        1,
        call(json!({"command": "uptime"})),
        "14:20:00  ssh   web1    ok  0.4s  uptime",
    );
    let long =
        "14:20:01  ssh   web1    ok  0.4s  df -h  and a long tail with PushFiles beyond the width of this window";
    w.row(2, call(json!({"command": "df -h"})), long);
    w.typed("/");
    assert!(w.has(" / ▌"));
    w.typed("pushfi");
    w.keys(&[
        Key::Backspace,
        Key::Sign('i'),
        Key::Sign('l'),
        Key::Space,
        Key::Sign('x'),
        Key::Backspace,
    ]);
    assert!(w.has("/ pushfil"));
    w.keys(&[Key::Backspace, Key::Sign('e')]);
    assert!(w.has("search \"pushfile\": 1 of 2 lines"));
    w.keys(&[Key::Enter]);
    assert!(w.has("search \"pushfile\": 1 of 2 lines"));
    assert!(w.has("v view  / search"));
    w.row(3, call(json!({})), "14:20:02  ssh   web1    ok  0.4s  PUSHFILE again");
    assert!(w.has("search \"pushfile\": 2 of 3 lines"));
    w.keys(&[Key::Up]);
    assert!(w.has(&format!("{REVERSE}PUSHFILE")), "{:?}", w.lines);
    w.keys(&[Key::Esc]);
    assert!(w.has("paused"));
    w.keys(&[Key::Sign('/'), Key::Sign('z'), Key::Esc]);
    assert!(w.has("paused"));
}

// The line of / with # first, then these signs.
fn hash(text: &str) -> Vec<Key> {
    "/#".chars().chain(text.chars()).map(Key::Sign).collect()
}

fn go_to(w: &mut Fixture, text: &str) {
    w.keys(&hash(text));
    w.keys(&[Key::Enter]);
}

// Two calls of two ids.
fn two_calls() -> Fixture {
    let mut w = fixture();
    w.ready();
    w.row(
        2,
        call(json!({"callId": "3f9a1c0b00000001"})),
        "14:20:00  ssh   web1    ok  0.4s  uptime",
    );
    w.row(
        3,
        call(json!({"callId": "8e21d0f400000002"})),
        "14:20:01  ssh   web1    ok  0.4s  ls",
    );
    w
}

#[tokio::test]
async fn hash_goes_to_the_newest_row_whose_id_starts_with_the_characters_typed() {
    let mut w = fixture();
    w.ready();
    w.text(Which::Stdout, "a note nobody asked for\n", false);
    w.row(
        2,
        call(json!({"callId": "3f9a1c0b00000001"})),
        "14:20:00  ssh   web1    ok  0.4s  uptime",
    );
    w.row(
        5,
        call(json!({"callId": "3f9ab00000000002"})),
        "14:20:01  ssh   web1    ok  0.4s  ls",
    );
    w.row(6, up("web1", "ssh", "2 rules"), "14:20:02  ssh   web1    UP");
    w.typed("/#");
    assert_eq!(w.bottom(), " /# ▌");
    // Only 0-9 and a-f, either case, up to the 8 characters of an id: nothing else is taken, and the log is not
    // filtered.
    w.typed("x9Fg#");
    w.keys(&[Key::Space]);
    assert_eq!(w.bottom(), " /# 9f▌");
    assert!(w.has("uptime") && w.has("following"));
    w.keys(&[Key::Backspace, Key::Backspace]);
    w.typed("3F9A");
    w.keys(&[Key::Enter]);
    assert!(w.has("paused"));
    assert!(
        w.selected().contains("3f9ab000") && w.selected().ends_with("ls"),
        "{}",
        w.selected()
    );
    go_to(&mut w, "3f9a1");
    assert!(w.selected().contains("3f9a1c0b") && w.selected().ends_with("uptime"));
    go_to(&mut w, "4");
    assert!(w.has("no row with an id that starts with 4"));
    go_to(&mut w, "3f9a2");
    assert!(w.has("no row with an id that starts with 3f9a2"));
    // Esc leaves, and Enter on # alone does nothing.
    w.keys(&hash("8"));
    w.keys(&[Key::Esc]);
    assert!(w.has("v view  / search"));
    go_to(&mut w, "");
    assert!(w.has("v view  / search"));
    assert!(w.selected().ends_with("uptime"));
    // The most that an id shows: 8 characters; more are not taken.
    go_to(&mut w, "3f9ab0007");
    assert!(w.selected().contains("3f9ab000") && w.selected().ends_with("ls"));
}

#[tokio::test]
async fn backspace_over_the_hash_is_a_text_search_again() {
    let mut w = two_calls();
    w.keys(&hash("3"));
    w.keys(&[Key::Backspace]);
    assert_eq!(w.bottom(), " /# ▌");
    w.keys(&[Key::Backspace]);
    assert!(w.bottom().starts_with(" / ▌"));
    w.typed("ls");
    assert_eq!(w.bottom(), " / ls▌");
    assert!(w.has("search \"ls\": 1 of 2 lines"));
}

#[tokio::test]
async fn a_hash_that_is_not_first_is_text_also_in_a_kept_search() {
    let mut w = two_calls();
    w.typed("/a#");
    assert_eq!(w.bottom(), " / a#▌");
    w.keys(&[Key::Enter]);
    w.typed("/#");
    assert_eq!(w.bottom(), " / a##▌");
}

#[tokio::test]
async fn a_paste_works_like_typing_an_id() {
    let mut w = two_calls();
    w.keys(&hash(""));
    w.keys(&[Key::Paste(" 3F9a-1c0b77\n".into())]);
    assert_eq!(w.bottom(), " /# 3f9a1c0b▌");
    w.keys(&[Key::Enter]);
    assert!(w.selected().ends_with("uptime"));
    w.typed("/");
    w.keys(&[Key::Paste("#8e21".into())]);
    assert_eq!(w.bottom(), " /# 8e21▌");
    assert!(w.has("uptime"), "the log is not filtered");
    w.keys(&[Key::Enter]);
    assert!(w.selected().ends_with("ls"));
    // A paste goes behind the characters of an id that are there, typed or pasted.
    w.keys(&hash("3"));
    w.keys(&[Key::Paste("f9a".into())]);
    assert_eq!(w.bottom(), " /# 3f9a▌");
    w.keys(&[Key::Paste("1c".into())]);
    assert_eq!(w.bottom(), " /# 3f9a1c▌");
    w.keys(&[Key::Esc]);
    w.typed("/a");
    w.keys(&[Key::Paste("#b".into())]);
    assert_eq!(w.bottom(), " / a#b▌");
}

#[tokio::test]
async fn the_empty_search_line_says_the_two_ways_until_the_first_character() {
    let mut w = fixture();
    w.ready();
    w.typed("/");
    assert_eq!(w.bottom(), " / ▌   text to search, or #id to go to a call");
    w.typed("d");
    assert_eq!(w.bottom(), " / d▌");
    w.keys(&[Key::Backspace]);
    assert_eq!(w.bottom(), " / ▌   text to search, or #id to go to a call");
}

#[tokio::test]
async fn the_key_g_does_nothing() {
    let mut w = two_calls();
    let before = w.all();
    w.typed("g");
    assert_eq!(w.all(), before);
    w.typed("/");
    assert!(w.bottom().starts_with(" / ▌"), "no id input took the keys");
}

#[tokio::test]
async fn the_id_of_a_row_that_is_gone_is_not_found() {
    let mut w = bare();
    w.screen.open().expect("open");
    for id in 1..=5002_u64 {
        let call = call(json!({"callId": format!("{id:08x}00000000")}));
        w.info(id, call);
        w.core().text(Which::Stdout, &format!("{id:08x}  c{id}\n"), true);
    }
    go_to(&mut w, "00000001");
    assert!(w.has("no row with an id that starts with 00000001"));
    go_to(&mut w, "0000138a");
    assert!(w.has("paused"));
}

#[tokio::test]
async fn v_opens_the_box_of_a_row_and_a_started_row_updates_in_it() {
    let mut w = Setup {
        rows: 12,
        ..Setup::default()
    }
    .make(targets());
    w.ready();
    let started = call(json!({"event": "call_start", "callId": "aaaaaaaaaaaaaaaa", "rule": "uptime"}));
    w.info(7, started);
    let text = format!("{}  14:20:10  ssh   web1    STARTED           uptime", pad(7));
    w.started("aaaaaaaaaaaaaaaa", 7, &text);
    assert!(w.has("STARTED"));
    w.typed("v");
    assert!(w.has("status: STARTED"));
    let slot = w.core().take("aaaaaaaaaaaaaaaa").expect("a slot");
    assert_eq!(slot.id, 7);
    assert_eq!(slot.ts.as_deref(), Some(NOW));
    let done = call(json!({"stdoutBytes": 10, "stderrBytes": 0,
        "review": {"certainty": "high", "reason": "looks fine"}, "rule": "uptime"}));
    w.info(7, done);
    assert!((slot.replace)(&format!(
        "{}  14:20:10  ssh   web1    ok          0.4s  uptime",
        pad(7)
    )));
    w.draw();
    assert!(w.has("status: ok, exit 0, 0.4s"), "{}", w.all());
    assert!(w.has("size: out 10B"));
    assert!(w.has("review: looks fine"));
    w.keys(&[Key::Down, Key::Down, Key::PageDown, Key::Up, Key::PageUp]);
    w.keys(&[Key::Esc]);
    assert!(w.has("/ search"));
}

#[tokio::test]
async fn v_on_a_row_that_is_gone_says_so_and_on_an_empty_log_does_nothing() {
    let mut w = bare();
    w.open();
    w.typed("v");
    assert!(!w.has("╭"));
    w.row(1, call(json!({})), "14:20:00  ssh   web1    ok  0.4s  uptime");
    w.typed("v");
    assert!(w.has("╭"));
    lock(&w.core().ui).state.rows.clear();
    w.keys(&[Key::Down]);
    assert!(w.has("this row is no longer kept"));
}

#[tokio::test]
async fn v_on_a_target_opens_its_box_with_no_connection() {
    let mut w = fixture();
    w.core().add_project(Project {
        item: Arc::new(|_| {
            Some(Item {
                kind: "ssh".into(),
                base: None,
                target: Some(object(
                    json!({"name": "web1", "kind": "ssh", "host": "web1.example.com",
                    "allow": ["uptime"], "block": ["rm *"], "description": "web servers"}),
                )),
                raw: None,
                forward: None,
            })
        }),
        ..quiet_project()
    });
    w.ready();
    w.record(entry("target_down", "web1", "the connection closed"), None);
    w.keys(&[Key::Tab, Key::Sign('v')]);
    assert!(w.has("status: DOWN"));
    assert!(w.has("reason: the connection closed"));
    assert!(w.has("  uptime"));
    assert!(!w.has("web1.example.com"));
    w.keys(&[Key::Esc, Key::Down, Key::Sign('v')]);
    assert!(w.has("status: UP"));
}

fn quiet_project() -> Project {
    Project {
        project: None,
        reconnect: Arc::new(|_, _| Box::pin(async { true })),
        write: Arc::new(|_, _| Box::pin(async { Ok(()) })),
        rule_text: Arc::new(|_, _, _, _| None),
        item: Arc::new(|_| None),
    }
}

#[tokio::test]
async fn r_reconnects_and_asks_for_a_target_that_is_up() {
    let mut w = fixture();
    w.register(ReconnectFails::No, None);
    w.ready();
    w.record(entry("target_down", "web1", "down"), None);
    w.keys(&[Key::Tab, Key::Sign('r')]);
    w.settle().await;
    assert_eq!(*lock(&w.sent), ["web1"]);
    assert!(w.has("ssh web1 UP"));
    assert!(w.has("WARN slow"));
    assert!(w.has("waiting for the passphrase of the store"));
    // The address of a login is no row.
    assert!(!w.line(
        |line| ksp_base::js::trim(&line.replace(REVERSE, "").replace("\u{1b}[0m", "")) == "x"
            || line.ends_with("  x\u{1b}[0m")
            || line.ends_with("  x")
    ));
    w.keys(&[Key::Down, Key::Sign('r')]);
    assert!(w.has("db1 is up: reconnect? y/n"));
    w.typed("n");
    w.settle().await;
    assert_eq!(*lock(&w.sent), ["web1"]);
    w.typed("ry");
    w.settle().await;
    assert_eq!(*lock(&w.sent), ["web1", "db1"]);
}

#[tokio::test]
async fn r_says_so_without_a_start_and_when_the_reconnect_fails() {
    let mut w = fixture();
    w.ready();
    w.keys(&[Key::Tab, Key::Sign('r'), Key::Sign('y')]);
    assert!(w.has("this target cannot be reconnected now"));
    w.register(ReconnectFails::Yes, None);
    w.typed("ry");
    w.settle().await;
    assert!(w.has("the reconnect failed"));
}

fn skipped(w: &mut Fixture) {
    w.record(entry("target_skipped", "db1", "DB_PASSWORD is not set"), None);
}

#[tokio::test]
async fn s_asks_hidden_saves_and_reconnects() {
    let mut w = fixture();
    w.register(ReconnectFails::No, None);
    w.ready();
    skipped(&mut w);
    w.keys(&[Key::Tab, Key::Sign('s'), Key::Down, Key::Sign('s')]);
    assert!(w.has("DB_PASSWORD (typed hidden): "));
    w.typed("hunter2");
    w.keys(&[Key::Backspace, Key::Space, Key::Enter]);
    w.settle().await;
    assert_eq!(*lock(&w.stored), [("DB_PASSWORD".to_owned(), "hunter ".to_owned())]);
    assert_eq!(*lock(&w.sent), ["db1"]);
    assert!(!w.has("hunter"));
    {
        let ui = lock(&w.core().ui);
        let shown = format!("{:?} {:?} {:?}", ui.state.rows, ui.state.targets, ui.state.mode);
        assert!(!shown.contains("hunter") && ui.prompts.is_empty());
    }
    assert!(w.has("remembered DB_PASSWORD"));
}

#[tokio::test]
async fn s_with_no_answer_or_a_store_error_changes_nothing() {
    let mut w = fixture();
    w.register(ReconnectFails::No, Some("the store is locked"));
    w.ready();
    skipped(&mut w);
    w.keys(&[Key::Tab, Key::Down, Key::Sign('s'), Key::Enter]);
    w.settle().await;
    assert!(w.has("nothing changed"));
    w.keys(&[Key::Sign('s'), Key::Esc]);
    w.settle().await;
    assert!(w.has("nothing changed"));
    w.keys(&[Key::Sign('s'), Key::Sign('x'), Key::Enter]);
    w.settle().await;
    assert!(w.has("the store is locked"));
    w.keys(&[Key::Sign('s'), Key::CtrlC]);
    assert!(lock(&w.sent).is_empty());
}

#[tokio::test]
async fn s_without_a_start_behind_the_target_asks_nothing() {
    let mut w = fixture();
    w.ready();
    skipped(&mut w);
    w.keys(&[Key::Tab, Key::Down, Key::Sign('s')]);
    assert!(w.has("this target cannot be changed now"));
}

#[test]
fn only_a_missing_secret_with_a_plain_name_can_be_typed() {
    let target = |status, reason: &str| Target {
        status,
        reason: reason.to_owned(),
        ..Target::default()
    };
    assert_eq!(secret_var_of(&target(Some("UP"), "")), None);
    assert_eq!(secret_var_of(&target(Some("SKIPPED"), "the host is down")), None);
    assert_eq!(secret_var_of(&target(Some("SKIPPED"), "a b is not set")), None);
    assert_eq!(secret_var_of(&target(Some("SKIPPED"), "9A is not set")), None);
    assert_eq!(
        secret_var_of(&target(Some("SKIPPED"), "DB_PASSWORD is not set")),
        Some("DB_PASSWORD".into())
    );
}

#[test]
fn secret_var_of_answers_as_node() {
    ksp_base::answers::check("start-screen.index", "secretVarOf", |args| {
        let target = Target {
            status: match args[0]["status"].as_str() {
                Some("SKIPPED") => Some("SKIPPED"),
                Some("UP") => Some("UP"),
                _ => None,
            },
            reason: args[0]["reason"].as_str().unwrap_or_default().to_owned(),
            ..Target::default()
        };
        Ok(secret_var_of(&target).map_or(Value::Null, Value::from))
    });
}

// test/secret-texts.test.js, its screen part.
#[test]
fn s_is_offered_for_a_secret_of_the_store_and_never_for_a_variable_or_a_file() {
    let of = |reason: &str| {
        secret_var_of(&Target {
            status: Some("SKIPPED"),
            reason: reason.to_owned(),
            ..Target::default()
        })
    };
    let named = "secrets PW is not set; run ksproxy secrets set PW";
    assert_eq!(of(&format!("credentials.password: {named}")), Some("PW".into()));
    assert_eq!(of("PW is not set"), Some("PW".into()));
    assert_eq!(of("credentials.token: env PW is not set"), None);
    assert_eq!(of(&format!("credentials.identityFile: {named} --from-file PATH")), None);
}

#[tokio::test]
async fn q_asks_before_it_stops() {
    let mut w = fixture();
    w.ready();
    w.typed("q");
    assert!(w.has("stop ksproxy and close every target? y/n"));
    w.typed("n");
    assert_eq!(w.heard(), []);
    assert!(w.core().showing());
    w.typed("qy");
    assert_eq!(w.heard(), [Signal::Interrupt]);
    assert!(!w.core().showing());
    assert!(!w.output.model().alternate);
}

#[tokio::test]
async fn ctrl_c_stops_from_any_mode_and_so_does_sigint() {
    let mut w = fixture();
    w.ready();
    w.keys(&[Key::Sign('/'), Key::CtrlC]);
    assert_eq!(w.heard(), [Signal::Interrupt]);
    let mut second = fixture();
    second.ready();
    second.core().signal(Signal::Interrupt);
    assert!(!second.core().showing());
    // The signal itself reaches start: it is not sent twice.
    assert_eq!(second.heard(), []);
}

#[tokio::test]
async fn a_terminal_that_ends_on_its_own_closes_the_screen_and_tells_start() {
    let ended = |how: fn(&Fixture)| {
        let mut w = fixture();
        w.ready();
        how(&w);
        assert!(!w.core().showing());
        w.heard()
    };
    assert_eq!(ended(|w| w.core().input(b"")), [Signal::HangUp]);
    assert_eq!(
        ended(|w| w.core().input_failed(&io::Error::other("read failed"))),
        [Signal::HangUp]
    );
    assert_eq!(ended(|w| w.core().signal(Signal::Terminate)), []);
    assert_eq!(ended(|w| w.core().signal(Signal::HangUp)), []);
    let mut w = fixture();
    w.ready();
    w.output.fail_next("write failed", 1);
    w.core().flush();
    w.output.resize(70, 10);
    w.core().signal(Signal::Resize);
    assert!(!w.core().showing());
    assert_eq!(w.heard(), [Signal::HangUp]);
}

#[tokio::test]
async fn no_key_of_a_piece_follows_the_one_that_quits() {
    let mut w = fixture();
    w.ready();
    w.core().input(b"qyt");
    assert!(!w.core().showing());
    // The t after the quit hid no table.
    assert!(!lock(&w.core().ui).state.hide_table);
}

#[tokio::test]
async fn signals_that_were_missed_are_taken_as_a_resize() {
    let w = fixture();
    w.screen.open().expect("open");
    // More than the channel holds, before the screen reads one.
    for _ in 0..200 {
        w.signals.send(Signal::Continue).ok();
    }
    let (output, clock) = (w.output.clone(), w.clock.clone());
    drawn(&clock, || output.screen_rows()[0].contains("ksproxy")).await;
    w.pad.send(b"qy");
    drawn(&clock, || !output.model().alternate).await;
    assert!(!w.core().showing());
}

#[test]
fn the_rows_tell_the_screen_of_each_row() {
    let told = Arc::new(Mutex::new(None));
    let into = told.clone();
    let real = Arc::new(Real::default());
    let pad = Pad::new();
    let screen = Screen::assemble(
        Parts {
            output: Arc::new(Grid::new(10, 5)),
            console: pad,
            send: Box::new(|_| {}),
            listen: Box::new(|| broadcast::channel::<Signal>(1).1),
            clock: Box::new(|| Duration::ZERO),
            kinds: Arc::new(ksp_kinds::all()),
            env: Env::default(),
            label: "default".into(),
            several: false,
            serves: "--all".into(),
            verbose: false,
            began: 0,
        },
        |observe| {
            *lock(&into) = Some(observe);
            (Box::new(Arc::new(Rowing::default())), real.clone())
        },
    );
    let observe = lock(&told).take().expect("observe");
    observe(RowInfo {
        id: None,
        entry: Some(object(up("web1", "ssh", "1 allowed"))),
        said: None,
        project: None,
        stream: Which::Stdout,
    });
    assert_eq!(lock(&screen.core.ui).state.targets.len(), 1);
}

#[tokio::test]
async fn a_terminal_that_cannot_be_opened_is_an_error() {
    let w = fixture();
    w.pad.raw().fail = Some("no terminal".into());
    assert_eq!(w.screen.open(), Err("no terminal".to_owned()));
    assert!(!w.core().showing());
    w.pad.raw().fail = None;
    assert_eq!(w.screen.open(), Ok(()));
    assert!(!w.core().showing());
    assert!(!w.pad.raw().on);
    assert!(lock(&w.rows.sink).is_none());
}

#[tokio::test]
async fn open_and_close_once_and_then_the_rows_go_to_the_normal_screen() {
    let mut w = fixture();
    w.ready();
    assert_eq!(w.screen.open(), Ok(()));
    w.register(ReconnectFails::No, None);
    w.screen.close();
    w.screen.close();
    assert!(!w.core().showing());
    assert!(lock(&w.rows.sink).is_none());
    assert!(lock(&w.core().ui).projects.is_empty());
    assert!(!w.output.model().alternate && !w.pad.raw().on);
    // The reader of the input ends too.
    w.settle().await;
    assert_eq!(w.pad.raw().reading, 0);
}

#[tokio::test]
async fn a_dropped_screen_gives_the_terminal_back() {
    let mut w = fixture();
    w.ready();
    let (output, pad, rows) = (w.output.clone(), w.pad.clone(), w.rows.clone());
    drop(w);
    assert!(!output.model().alternate && !pad.raw().on);
    assert!(lock(&rows.sink).is_none());
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
    assert_eq!(pad.raw().reading, 0);
}

#[test]
fn a_runtime_that_ends_gives_the_terminal_back() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .expect("a runtime");
    let w = fixture();
    runtime.block_on(async {
        w.screen.open().expect("open");
        tokio::task::yield_now().await;
    });
    assert!(w.pad.raw().on);
    drop(runtime);
    assert!(!w.pad.raw().on && !w.output.model().alternate);
    assert!(!w.core().showing());
}

fn turns(w: &Fixture) -> Arc<dyn OwnerTerminal> {
    w.screen.terminal()
}

// A question as the parts ask one: in a turn of its own.
fn ask(terminal: &Arc<dyn OwnerTerminal>, prompt: &'static str, stop: Option<Stop>) -> tokio::task::JoinHandle<Typed> {
    let terminal = terminal.clone();
    tokio::spawn(async move { terminal.exclusive(false).await.ask(prompt, stop).await })
}

// Generous: it is only there so that a fault fails a test instead of hanging it.
const DEADLINE: Duration = Duration::from_secs(60);

async fn text_of(answer: tokio::task::JoinHandle<Typed>) -> Typed {
    let answer = tokio::time::timeout(DEADLINE, answer).await;
    answer.expect("no answer").expect("the question")
}

fn typed(text: &str) -> Typed {
    Typed::Text(text.to_owned())
}

#[tokio::test]
async fn the_questions_go_to_the_real_terminal_before_and_after_the_screen() {
    let mut w = fixture();
    let terminal = turns(&w);
    assert!(terminal.can_ask());
    assert!(terminal.exclusive(true).await.ask("before: ", None).await == typed("before"));
    let (_stop, never) = watch::channel(false);
    assert!(terminal.ask_alone("alone: ", never).await == typed("before"));
    terminal.ctrl_c_cancels(None, None, Box::pin(async {})).await;
    terminal.note("a note");
    terminal.exclusive(false).await.note("in a turn");
    terminal.run(Box::new(|waited| assert!(!waited))).await;
    terminal.stop();
    assert!(!terminal.stopped());
    assert_eq!(
        *lock(&w.real.log),
        [
            "exclusive true",
            "ask before: ",
            "exclusive false",
            "ask alone: ",
            "ctrlCCancels",
            "note a note",
            "exclusive false",
            "turn note in a turn",
            "run",
            "stop"
        ]
    );
    w.ready();
    let answered = ask(&terminal, "passphrase: ", None);
    w.settle().await;
    assert!(w.has("passphrase: "));
    w.keys(&[Key::Sign('a'), Key::Sign('b'), Key::Enter]);
    assert!(text_of(answered).await == typed("ab"));
    assert!(!w.has("ab\n"));
    terminal.ctrl_c_cancels(None, None, Box::pin(async {})).await;
    terminal.note("shown in the log");
    terminal.exclusive(true).await.note("and from a turn");
    w.draw();
    assert!(w.has("shown in the log") && w.has("and from a turn"));
    let (stop, stopped_at) = watch::channel(false);
    let second = ask(&terminal, "again: ", Some(stopped_at.clone()));
    w.settle().await;
    assert!(w.has("again: "));
    stop.send(true).ok();
    assert!(text_of(second).await == Typed::Cancelled);
    assert!(text_of(ask(&terminal, "aborted: ", Some(stopped_at))).await == Typed::Cancelled);
    let third = ask(&terminal, "pending: ", None);
    w.settle().await;
    w.screen.close();
    assert!(text_of(third).await == Typed::Cancelled);
    assert!(text_of(ask(&terminal, "after: ", None)).await == typed("before"));
    assert!(terminal.can_ask());
    assert!(!lock(&w.real.log).iter().any(|line| line.contains("passphrase")));
}

#[tokio::test]
async fn a_turn_taken_before_the_screen_opened_asks_where_the_screen_is() {
    let mut w = fixture();
    let terminal = turns(&w);
    let mut early = terminal.exclusive(true).await;
    w.ready();
    let core = w.core().clone();
    let typing = async {
        tokio::task::yield_now().await;
        core.on_key(Key::Sign('y'));
        core.on_key(Key::Enter);
    };
    let answer = tokio::time::timeout(DEADLINE, async { tokio::join!(early.ask("x: ", None), typing) });
    let answer = answer.await.expect("no answer");
    assert!(answer.0 == typed("y"));
    assert!(!early.ended());
    drop(early);
    let mut late = terminal.exclusive(false).await;
    w.screen.close();
    assert!(late.ask("after: ", None).await == typed("before"));
    late.note("gone");
    assert!(lock(&w.real.log).contains(&"note gone".to_owned()));
}

#[tokio::test]
async fn one_turn_at_a_time_and_the_opening_line_waits_for_it() {
    let mut w = fixture();
    let terminal = turns(&w);
    w.ready();
    let held = terminal.exclusive(true).await;
    let waited = Arc::new(Mutex::new(None));
    let (other, into) = (terminal.clone(), waited.clone());
    let line = tokio::spawn(async move {
        other.run(Box::new(move |waited| *lock(&into) = Some(waited))).await;
    });
    w.settle().await;
    assert_eq!(*lock(&waited), None);
    drop(held);
    tokio::time::timeout(DEADLINE, line)
        .await
        .expect("no line")
        .expect("the line");
    assert_eq!(*lock(&waited), Some(true));
    terminal.run(Box::new(|waited| assert!(!waited))).await;
}

#[tokio::test]
async fn a_question_no_real_terminal_can_ask() {
    let w = fixture();
    let real = Arc::new(Real {
        cannot: true,
        ..Real::default()
    });
    let terminal = ScreenTerminal::of(&w.screen.core, real);
    assert!(!terminal.can_ask());
    assert!(!terminal.stopped());
    terminal.stop();
}

#[tokio::test]
async fn a_long_secret_is_cut_at_the_limit_and_never_shown() {
    let mut w = fixture();
    w.ready();
    let answer = ask(&turns(&w), "secret: ", None);
    w.settle().await;
    for _ in 0..33_000 {
        w.core().on_key(Key::Sign('é'));
    }
    w.keys(&[Key::Left, Key::Enter]);
    let Typed::Text(got) = text_of(answer).await else {
        panic!("no answer");
    };
    assert_eq!(got.len(), 65536);
    assert!(!w.has("é"));
}

#[tokio::test]
async fn the_table_follows_the_entries() {
    let mut w = fixture();
    w.record(entry("target_opening", "web1", ""), None);
    w.record(entry("target_warn", "web1", "slow"), None);
    w.record(entry("target_review", "db1", "a reviewer is needed"), None);
    w.record(up("web1", "ssh", "2 rules"), None);
    w.record(entry("target_warn", "web1", "late"), None);
    w.record(entry("target_down", "web1", "gone"), None);
    w.record(entry("target_reconnect", "web1", ""), None);
    w.record(
        json!({"ts": NOW, "event": "target_recovered", "kind": "ssh", "target": "web1", "count": "3 rules"}),
        None,
    );
    w.record(up("cache1", "redis", ""), Some("acme"));
    w.record(json!({"ts": NOW, "event": "session_start", "target": "x"}), None);
    w.record(json!({"ts": NOW, "event": "call", "target": "ghost"}), None);
    w.record(entry("target_warn", "new1", "w"), None);
    w.record(json!({"ts": NOW}), None);
    w.core().observe(RowInfo {
        id: None,
        entry: None,
        said: Some(object(json!({"text": "x"}))),
        project: None,
        stream: Which::Stdout,
    });
    w.open();
    assert!(w.has("4 targets: 2 up, 1 with a warning"), "{}", w.all());
    assert!(w.has("3 rules"));
}

#[tokio::test]
async fn nothing_of_a_connection_or_an_escape_code_is_shown() {
    let mut w = Setup::default().make(vec![chosen("wiki", "mcp", "wiki \u{1b}[2J\u{1b}]0;pwned\u{7}")]);
    w.core().add_project(Project {
        item: Arc::new(|_| {
            Some(Item {
                kind: "mcp".into(),
                base: None,
                target: Some(object(json!({"name": "wiki", "kind": "mcp",
                    "url": "https://wiki.example.com/mcp?token=SECRET-TOKEN", "tokenEnv": "WIKI_TOKEN",
                    "allow": ["any"], "block": [], "env": {"TOKEN": "SECRET-TOKEN"}}))),
                raw: None,
                forward: None,
            })
        }),
        ..quiet_project()
    });
    w.record(
        json!({"ts": NOW, "event": "target_up", "kind": "mcp", "target": "wiki", "count": "1 of 2 tools"}),
        None,
    );
    w.open();
    let bad = call(
        json!({"kind": "mcp", "target": "wiki", "command": "x\u{1b}[2Jy\rz", "decision": "refused",
        "reason": "no\u{1b}]0;t\u{7}", "exitCode": 1}),
    );
    w.row(
        1,
        bad,
        "14:20:00  mcp   wiki    DENIED        a\u{1b}[2Jb\rc\u{1b}]0;t\u{7}",
    );
    w.typed("v");
    let screen = w.all();
    w.keys(&[Key::Esc, Key::Tab, Key::Sign('v')]);
    let boxed = w.all();
    for text in [&screen, &boxed] {
        assert!(!text.contains("SECRET-TOKEN"));
        assert!(!text.contains("wiki.example.com"));
        let rest = text.replace(REVERSE, "").replace("\u{1b}[0m", "");
        assert!(!rest.contains(['\u{1b}', '\r', '\u{7}']), "{rest:?}");
    }
    assert!(boxed.contains("WIKI_TOKEN"));
}

#[tokio::test]
async fn a_piece_of_a_line_waits_for_its_end() {
    let mut w = bare();
    w.open();
    w.text(Which::Stderr, "half", false);
    assert!(lock(&w.core().ui).state.rows.is_empty());
    w.text(Which::Stderr, " done\n\n", false);
    w.text(Which::Stderr, "\n", true);
    assert_eq!(lock(&w.core().ui).state.rows.len(), 1);
    assert!(w.has("half done"));
}

#[tokio::test]
async fn a_line_of_a_stream_and_a_started_row_that_is_gone() {
    let mut w = bare();
    w.open();
    w.text(Which::Stdout, "[acme] a prefixed line\n", false);
    assert!(w.has("[acme] a prefixed line"));
    assert!(w.core().take("bbbbbbbbbbbbbbbb").is_none());
    w.started("cccccccccccccccc", 9, &format!("{}  x", pad(9)));
    lock(&w.core().ui).state.rows.clear();
    let gone = w.core().take("cccccccccccccccc").expect("a slot");
    assert_eq!((gone.id, gone.ts), (9, None));
    assert!(!(gone.replace)("x"));
}

#[tokio::test]
async fn nothing_is_drawn_before_the_screen_is_open() {
    let mut w = fixture();
    w.record(up("web1", "ssh", "2 rules"), None);
    w.core().flush();
    assert!(w.lines.is_empty());
    assert_eq!(w.output.model().text, "");
}

#[tokio::test]
async fn an_empty_table_and_a_target_with_no_start_behind_it() {
    let mut w = bare();
    w.open();
    w.keys(&[Key::Tab, Key::Sign('r'), Key::Sign('v'), Key::Up, Key::Down]);
    let mut other = fixture();
    other.ready();
    other.keys(&[Key::Tab, Key::Down, Key::Up, Key::Sign('v')]);
    assert!(other.has("status: UP"));
    assert!(other.has("allowed: 2 rules"));
    other.keys(&[Key::Esc]);
    other.record(
        json!({"ts": NOW, "event": "target_down", "kind": "ssh", "target": "web1"}),
        None,
    );
    other.text(Which::Stdout, "a line with no entry behind it\n", true);
    assert!(other.has("a line with no entry behind it"));
}

#[tokio::test]
async fn a_result_without_an_entry_keeps_that_of_the_started_row() {
    let mut w = bare();
    w.open();
    w.info(3, call(json!({"event": "call_start"})));
    w.started("dddddddddddddddd", 3, &format!("{}  x STARTED", pad(3)));
    let slot = w.core().take("dddddddddddddddd").expect("a slot");
    assert!((slot.replace)(&format!("{}  x ok", pad(3))));
    let ui = lock(&w.core().ui);
    let row = ui.state.row_of(3).expect("the row");
    assert_eq!(
        row.entry.as_ref().and_then(|entry| entry.get("event")),
        Some(&Value::from("call_start"))
    );
}

// Waits for the whole of what is expected, not for its first sign.
async fn until(mut done: impl FnMut() -> bool) {
    let all = async {
        while !done() {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    };
    tokio::time::timeout(DEADLINE, all).await.expect("it did not happen");
}

// As `until`, with the clock of the screen going on: a drawing waits for its pace, a lone esc for its time.
async fn drawn(clock: &AtomicU64, mut done: impl FnMut() -> bool) {
    until(|| {
        clock.fetch_add(10, Ordering::SeqCst);
        done()
    })
    .await;
}

#[tokio::test]
async fn the_screen_reads_its_keys_and_draws_on_its_own() {
    let mut w = fixture();
    w.screen.open().expect("open");
    let (output, clock) = (w.output.clone(), w.clock.clone());
    let shows = |text: &str| output.screen_rows().iter().any(|row| row.contains(text));
    drawn(&clock, || shows("ksproxy")).await;
    assert!(output.model().text.contains("\u{1b}[?1049h"));
    w.text(Which::Stdout, "a line that came\n", true);
    drawn(&clock, || shows("a line that came")).await;
    w.pad.send(b"/x\r");
    drawn(&clock, || shows("search \"x\"")).await;
    // A lone esc is given after its wait: it clears the search.
    w.pad.send(b"\x1b");
    drawn(&clock, || !shows("search \"x\"")).await;
    w.signals.send(Signal::Resize).ok();
    w.pad.send(b"qy");
    drawn(&clock, || !output.model().alternate).await;
    assert!(w.heard().contains(&Signal::Interrupt));
    until(|| w.pad.raw().reading == 0).await;
}

#[tokio::test]
async fn the_screen_ends_when_its_input_does() {
    let mut w = fixture();
    w.screen.open().expect("open");
    w.pad.send(b"");
    until(|| !w.core().showing()).await;
    assert_eq!(w.heard(), [Signal::HangUp]);
    let mut second = fixture();
    second.screen.open().expect("open");
    second.pad.fail("read failed");
    until(|| !second.core().showing()).await;
    assert_eq!(second.heard(), [Signal::HangUp]);
    let third = fixture();
    third.screen.open().expect("open");
    third.signals.send(Signal::Terminate).ok();
    until(|| !third.core().showing()).await;
}

#[tokio::test]
async fn a_paste_goes_into_a_secret_or_a_search_and_nowhere_else() {
    let mut w = fixture();
    w.ready();
    w.row(1, call(json!({})), "14:20:00  ssh   web1    ok  0.4s  uptime");
    let answer = ask(&turns(&w), "secret: ", None);
    w.settle().await;
    w.keys(&[Key::Paste("pa ste".into()), Key::Enter]);
    assert!(text_of(answer).await == typed("pa ste"));
    let long = ask(&turns(&w), "secret: ", None);
    w.settle().await;
    w.keys(&[Key::Paste("x".repeat(65536).into()), Key::Paste("y".into()), Key::Enter]);
    let Typed::Text(got) = text_of(long).await else {
        panic!("no answer");
    };
    assert_eq!(got.len(), 65536);
    w.keys(&[Key::Paste("q".into())]);
    assert!(w.core().showing());
    w.keys(&[Key::Sign('/'), Key::Paste("upt".into())]);
    assert!(w.has("search \"upt\": 1 of 1 lines"));
}

#[tokio::test]
async fn a_search_is_cut_at_200_units() {
    let mut w = fixture();
    w.ready();
    w.keys(&[
        Key::Sign('/'),
        Key::Paste("a".repeat(300).into()),
        Key::Sign('b'),
        Key::Space,
    ]);
    assert_eq!(lock(&w.core().ui).state.search.len(), 200);
}

#[tokio::test]
async fn in_ctrl_c_cancels_the_wait_is_told_once_and_the_stop_cancels() {
    let mut w = fixture();
    w.ready();
    let terminal = turns(&w);
    let told = Arc::new(Mutex::new(0));
    let (stop, stopped_at) = watch::channel(false);
    let answers = Arc::new(Mutex::new(Vec::new()));
    let (asks, into, count) = (terminal.clone(), answers.clone(), told.clone());
    let work = tokio::spawn(async move {
        let inner = asks.clone();
        let before: Arc<dyn Fn() + Send + Sync> = Arc::new(move || *lock(&count) += 1);
        let work = Box::pin(async move {
            for prompt in ["one: ", "two: "] {
                let answer = inner.exclusive(false).await.ask(prompt, None).await;
                lock(&into).push(answer);
            }
        });
        asks.ctrl_c_cancels(Some(stopped_at), Some(before), work).await;
    });
    w.settle().await;
    w.keys(&[Key::Sign('a'), Key::Enter]);
    w.settle().await;
    assert!(w.has("two: "));
    stop.send(true).ok();
    tokio::time::timeout(DEADLINE, work)
        .await
        .expect("no end")
        .expect("the work");
    assert!(*lock(&answers) == [typed("a"), Typed::Cancelled]);
    assert_eq!(*lock(&told), 1);
}

// What the AsyncLocalStorage of Node does: a task that is begun inside the work counts for the scope.
#[tokio::test]
async fn a_task_that_is_spawned_within_the_work_counts_for_the_scope() {
    let mut w = fixture();
    w.ready();
    let terminal = turns(&w);
    let told = Arc::new(Mutex::new(0));
    let count = told.clone();
    let before: Arc<dyn Fn() + Send + Sync> = Arc::new(move || *lock(&count) += 1);
    let (stop, stopped_at) = watch::channel(false);
    let got = Arc::new(Mutex::new(None));
    let (asks, into) = (terminal.clone(), got.clone());
    let work = tokio::spawn(async move {
        let inner = asks.clone();
        let work = Box::pin(async move {
            let asked =
                ksp_secrets::terminal::spawn_within(async move { inner.exclusive(true).await.ask("x: ", None).await });
            *lock(&into) = Some(asked.await.expect("the task"));
        });
        asks.ctrl_c_cancels(Some(stopped_at), Some(before), work).await;
    });
    w.settle().await;
    assert!(w.has("x: "));
    stop.send(true).ok();
    tokio::time::timeout(DEADLINE, work)
        .await
        .expect("no end")
        .expect("the work");
    assert!(*lock(&got) == Some(Typed::Cancelled));
    assert_eq!(*lock(&told), 1);
}

#[tokio::test]
async fn a_scope_that_ended_counts_for_nothing() {
    let mut w = fixture();
    w.ready();
    let terminal = turns(&w);
    let told = Arc::new(Mutex::new(0));
    let count = told.clone();
    let before: Arc<dyn Fn() + Send + Sync> = Arc::new(move || *lock(&count) += 1);
    let later = Arc::new(Mutex::new(None));
    let (asks, into, ran) = (terminal.clone(), later.clone(), before.clone());
    let work = Box::pin(async move {
        // A task made inside the work, which asks later.
        let go = async move {
            tokio::time::sleep(Duration::from_millis(5)).await;
            asks.exclusive(false).await.ask("late: ", None).await
        };
        *lock(&into) = Some(tokio::spawn(go));
    });
    terminal.ctrl_c_cancels(None, Some(ran), work).await;
    until(|| {
        w.draw();
        w.has("late: ")
    })
    .await;
    w.keys(&[Key::Sign('a'), Key::Enter]);
    let answer = lock(&later).take().expect("the task");
    assert!(text_of(answer).await == typed("a"));
    let (stop, stopped_at) = watch::channel(true);
    let got = Arc::new(Mutex::new(None));
    let (asks, into) = (terminal.clone(), got.clone());
    let work = Box::pin(async move {
        *lock(&into) = Some(asks.exclusive(false).await.ask("x: ", None).await);
    });
    terminal.ctrl_c_cancels(Some(stopped_at), Some(before), work).await;
    drop(stop);
    assert!(*lock(&got) == Some(Typed::Cancelled));
    assert_eq!(*lock(&told), 0);
}

// In Node the code that was answered asks its next question before the loop draws again, so that the keys do not flash
// between the two questions of a block, and the second one is not held back by the pace of the drawing.
#[tokio::test]
async fn a_question_that_follows_another_is_drawn_without_the_keys_between() {
    let mut w = fixture();
    w.ready();
    let terminal = turns(&w);
    // One turn of the task that draws.
    let drawn = |w: &Fixture| {
        w.core().flush();
        w.core().timers();
        w.output.screen_rows().last().cloned().unwrap_or_default()
    };
    w.pass(1000);
    let first = ask(&terminal, "one: ", None);
    w.settle().await;
    w.pass(1000);
    assert!(drawn(&w).contains("one:"), "{}", drawn(&w));
    w.pass(1000);
    w.core().on_key(Key::Enter);
    // The task that draws may come before the one that was answered.
    assert!(drawn(&w).contains("one:"), "{}", drawn(&w));
    assert!(text_of(first).await == typed(""));
    let second = ask(&terminal, "two: ", None);
    w.settle().await;
    assert!(drawn(&w).contains("two:"), "{}", drawn(&w));
    // With no question after it, the keys are back after a moment.
    w.pass(1000);
    w.core().on_key(Key::Enter);
    text_of(second).await;
    w.pass(5);
    assert!(drawn(&w).contains("q quit"), "{}", drawn(&w));
}

#[tokio::test]
async fn a_dropped_question_leaves_the_bottom_line() {
    let mut w = fixture();
    w.ready();
    let terminal = turns(&w);
    let answer = ask(&terminal, "secret: ", None);
    w.settle().await;
    assert_eq!(w.bottom(), " secret: ");
    answer.abort();
    w.settle().await;
    assert!(w.bottom().contains("q quit"), "{}", w.bottom());
    assert!(lock(&w.core().ui).prompts.is_empty());
}

#[tokio::test]
async fn say_is_a_row_while_the_screen_shows_and_a_line_before() {
    let mut w = fixture();
    w.screen.say("before \u{1b}[2J");
    assert!(lock(&w.rows.normal).contains("ssh: before \\u001b[2J\n"));
    w.ready();
    w.screen.say("Timeout, server not responding\u{7}");
    w.draw();
    assert!(w.has("ssh: Timeout, server not responding\\u0007"));
}

fn colour() -> Setup {
    Setup {
        env: Vec::new(),
        ..Setup::default()
    }
}

#[tokio::test]
async fn the_status_of_a_row_is_in_colour_but_not_with_no_color() {
    let mut w = colour().make(targets());
    w.ready();
    let green = |word: &str| format!("\u{1b}[32m{word}\u{1b}[0m");
    w.row(
        1,
        call(json!({})),
        &format!("14:19:58  ssh   web1    {}          0.4s  uptime", green("ok")),
    );
    w.row(
        2,
        call(json!({})),
        &format!("14:19:59  ssh   web1    {}          0.4s  ls", green("ok")),
    );
    assert!(w.has(&format!("web1    {}", green("ok"))));
    assert!(w.has(&format!("ssh  {}", green("UP"))));
    assert!(w.line(|line| line.starts_with(&format!("{REVERSE}>")) && !line.contains("\u{1b}[32m")));
    w.keys(&[Key::Tab, Key::Down]);
    assert!(w.line(|line| line.starts_with(&format!("{REVERSE}>\u{100006}  pg"))));
    w.started(
        "ffffffffffffffff",
        3,
        &format!("{}  14:20:00  ssh   web1    STARTED           x", pad(3)),
    );
    let slot = w.core().take("ffffffffffffffff").expect("a slot");
    (slot.replace)(&format!(
        "{}  14:20:00  ssh   web1    {}          0.1s  x",
        pad(3),
        green("ok")
    ));
    w.draw();
    assert!(w.has(&format!("web1    {}          0.1s", green("ok"))));
    let mut plain = fixture();
    plain.ready();
    plain.row(
        1,
        call(json!({})),
        &format!("14:19:58  ssh   web1    {}          0.4s  uptime", green("ok")),
    );
    assert!(!plain.has("\u{1b}[32m"));
}

#[tokio::test]
async fn v_and_esc_close_both_boxes() {
    let mut w = fixture();
    w.ready();
    w.row(1, call(json!({})), "14:20:00  ssh   web1    ok  0.4s  uptime");
    for (focus, bar) in [
        (None, "↑↓ select  v view  / search"),
        (Some(Key::Tab), "↑↓ select  v view  tab"),
    ] {
        focus.into_iter().for_each(|key| w.keys(&[key]));
        for close in [Key::Sign('v'), Key::Esc] {
            w.typed("v");
            assert!(w.has("╭"));
            assert_eq!(w.bottom(), " v or Esc close");
            w.keys(&[close]);
            assert!(!w.has("╭"));
            assert!(w.bottom().contains(bar), "{}", w.bottom());
        }
    }
}

#[tokio::test]
async fn a_question_over_a_box_and_the_box_comes_back() {
    let mut w = fixture();
    w.ready();
    w.row(1, call(json!({})), "14:20:00  ssh   web1    ok  0.4s  uptime");
    w.typed("v");
    let answer = ask(&turns(&w), "secret: ", None);
    w.settle().await;
    assert_eq!(w.bottom(), " secret: ");
    w.keys(&[Key::Sign('v'), Key::Enter]);
    assert!(text_of(answer).await == typed("v"));
    assert_eq!(w.bottom(), " v or Esc close");
}

#[tokio::test]
async fn the_keys_of_the_bar_are_in_colour_but_not_with_no_color_or_dumb() {
    let bottom = |env: Vec<(&'static str, &'static str)>| {
        let mut w = Setup {
            env,
            ..Setup::default()
        }
        .make(targets());
        w.ready();
        w.bottom().to_owned()
    };
    assert!(bottom(Vec::new()).contains("\u{1b}[1;36mv\u{1b}[0m view"));
    assert!(bottom(Vec::new()).contains("\u{1b}[1;31mq\u{1b}[0m quit"));
    for env in [vec![("NO_COLOR", "1")], vec![("TERM", "dumb")]] {
        assert!(!bottom(env).contains('\u{1b}'));
    }
}

// The text of the rows of the box, without its edges.
fn box_body(w: &Fixture) -> Vec<String> {
    let rows = box_rows(w);
    let inside = rows.len().saturating_sub(2);
    rows.iter()
        .skip(1)
        .take(inside)
        .map(|row| {
            let text = row.split_once('│').map_or("", |(_, text)| text);
            let text = text.rsplit_once('│').map_or(text, |(text, _)| text);
            let mut signs: Vec<char> = text.chars().skip(1).collect();
            signs.pop();
            js::trim_end(&signs.into_iter().collect::<String>()).to_owned()
        })
        .collect()
}

const WEB: &str = "http://127.0.0.1:52144/#k=4fa9";

fn connect_world(setup: Setup) -> Fixture {
    let mut w = setup.make(targets());
    w.ready();
    w.screen.connect(Connect::Web(WEB.into()));
    w.screen.connect(Connect::Local("ksproxy mcp-template claude".into()));
    w
}

fn tall(rows: usize) -> Setup {
    Setup {
        rows,
        ..Setup::default()
    }
}

#[tokio::test]
async fn a_opens_the_box_to_connect_and_a_and_esc_close_it() {
    let mut w = connect_world(tall(24));
    for key in [Key::Sign('a'), Key::Esc] {
        w.typed("a");
        assert!(box_rows(&w)[0].contains("╭─ Connect an agent ─"), "{}", box_rows(&w)[0]);
        assert_eq!(
            box_body(&w),
            [
                "Web page:",
                "  http://127.0.0.1:52144/#k=4fa9",
                "",
                "This machine:",
                "  ksproxy mcp-template claude",
                "",
                "Other machines:",
                "  ksproxy expose --all --listen HOST:PORT",
                "  in a second terminal",
            ]
        );
        assert!(
            box_rows(&w)
                .last()
                .is_some_and(|row| row.contains("╰─ a or Esc close ─"))
        );
        assert_eq!(w.bottom(), " a or Esc close");
        assert!(w.lines[0].starts_with(" ksproxy"), "the screen stays behind");
        // Every other key is nothing, and a paste.
        w.keys(&[Key::Enter]);
        w.typed("cvqny");
        w.keys(&[Key::Tab, Key::Paste("aqy".into())]);
        assert_eq!(box_rows(&w).len(), 11);
        w.keys(&[key]);
        assert!(!w.has("╭"));
        w.keys(&[Key::Tab]);
    }
    assert!(!w.has("52144"), "the address is in the box only");
}

#[tokio::test]
async fn c_does_nothing_on_the_screen() {
    let mut w = connect_world(tall(16));
    let before = w.all();
    w.typed("c");
    assert_eq!(w.all(), before);
}

#[tokio::test]
async fn a_is_a_letter_where_text_is_typed_and_nothing_in_a_box_or_a_question() {
    let mut w = connect_world(tall(16));
    w.row(1, call(json!({})), "row one");
    w.typed("/a");
    assert!(w.has(" / a▌"));
    w.keys(&[Key::Esc, Key::Sign('v'), Key::Sign('a')]);
    assert!(!w.has("Connect an agent"));
    w.keys(&[Key::Esc, Key::Sign('q'), Key::Sign('a')]);
    assert!(!w.has("Connect an agent"));
}

#[tokio::test]
async fn the_box_of_a_says_ended_when_the_page_ends_while_it_is_open() {
    let mut w = connect_world(tall(16));
    w.typed("a");
    w.screen.connect(Connect::WebEnded);
    w.draw();
    assert_eq!(box_body(&w)[1], "  ended");
}

#[tokio::test]
async fn the_box_of_a_is_as_wide_as_the_window_needs_and_cuts_a_long_line() {
    let local = format!("ksproxy mcp-template claude --project {}", "p".repeat(90));
    let mut w = Setup {
        columns: 140,
        rows: 24,
        ..Setup::default()
    }
    .make(targets());
    w.ready();
    w.screen.connect(Connect::Local(local.clone()));
    w.typed("a");
    assert_eq!(box_body(&w)[4], format!("  {local}"));
    assert_eq!(places_in(js::trim(&box_rows(&w)[0])), places_in(&local) + 6);
    resize(&mut w, 80, 24);
    assert_eq!(places_in(&box_rows(&w)[0]), 80);
    let cut: String = format!("  {local}").chars().take(75).collect();
    assert_eq!(box_body(&w)[4], format!("{cut}…"));
    assert_eq!(box_body(&w).len(), 9);
}

#[tokio::test]
async fn the_box_of_a_is_100_wide_in_a_wide_window_also_with_short_lines() {
    let mut w = connect_world(Setup {
        columns: 140,
        rows: 24,
        ..Setup::default()
    });
    w.typed("a");
    assert_eq!(places_in(js::trim(&box_rows(&w)[0])), 100);
}

#[tokio::test]
async fn the_box_of_a_scrolls_and_a_small_window_shows_none() {
    let mut w = connect_world(tall(10));
    w.typed("a");
    assert!(box_rows(&w)[0].contains(" 1-6 of 9 "));
    assert_eq!(w.bottom(), " ↑↓ PgUp PgDn scroll · a or Esc close");
    w.keys(&[Key::End]);
    assert!(box_rows(&w)[0].contains(" 4-9 of 9 "));
    w.keys(&[Key::Home, Key::Down]);
    assert!(box_rows(&w)[0].contains(" 2-7 of 9 "));
    resize(&mut w, 19, 10);
    assert!(!w.has("╭"));
    w.typed("q");
    assert!(!w.has("stop ksproxy"), "the box still takes the keys, as that of v");
    w.typed("aq");
    assert!(w.bottom().starts_with(" stop ksproxy"));
}

#[tokio::test]
async fn a_question_takes_the_place_of_the_box_of_a_until_the_answer() {
    let mut w = connect_world(tall(24));
    w.typed("a");
    w.row(1, call(json!({})), "a row of that time");
    w.keys(&[Key::Esc]);
    assert!(w.has("a row of that time"));
    w.typed("a");
    let answer = ask(&turns(&w), "Passphrase: ", None);
    w.settle().await;
    assert_eq!(w.bottom(), " Passphrase: ");
    assert!(!w.has("╭"), "the question is on the screen");
    w.keys(&[Key::Sign('s'), Key::Enter]);
    assert!(text_of(answer).await == typed("s"));
    w.settle().await;
    assert!(box_rows(&w)[0].contains("Connect an agent"), "the box is back");
    assert_eq!(w.bottom(), " a or Esc close");
    w.keys(&[Key::Esc, Key::Sign('a'), Key::CtrlC]);
    assert_eq!(w.heard(), [Signal::Interrupt]);
    assert!(!w.output.model().alternate);
}

// 23 targets web1 to web23.
fn many_targets() -> Vec<ChosenName> {
    (1..=23).map(|i| chosen(&format!("web{i}"), "ssh", "")).collect()
}

fn selected_name(w: &Fixture) -> String {
    let line = w.selected();
    let words = js::split_space(&line).into_iter();
    words
        .rev()
        .find(|word| word.starts_with("web"))
        .unwrap_or_default()
        .to_owned()
}

#[tokio::test]
async fn in_the_list_pages_home_and_end_move_the_selection() {
    let mut w = tall(40).make(many_targets());
    w.open();
    w.keys(&[Key::Tab]);
    for (key, name) in [
        (Key::PageDown, "web11"),
        (Key::PageDown, "web21"),
        (Key::PageDown, "web23"),
        (Key::PageUp, "web13"),
        (Key::End, "web23"),
        (Key::Home, "web1"),
        (Key::PageUp, "web1"),
        (Key::Down, "web2"),
    ] {
        w.keys(std::slice::from_ref(&key));
        assert_eq!(selected_name(&w), name, "{key:?}");
    }
    // A smaller window shows 8 rows, and a page is 8.
    resize(&mut w, 80, 20);
    w.keys(&[Key::Home, Key::PageDown]);
    assert_eq!(selected_name(&w), "web9");
}

#[tokio::test]
async fn the_list_keys_do_nothing_without_a_target_and_the_log_keeps_its_keys() {
    let mut w = bare();
    w.open();
    w.keys(&[Key::Tab, Key::PageDown, Key::PageUp, Key::Home, Key::End]);
    assert_eq!(lock(&w.core().ui).state.table_sel, 0);
    let mut other = tall(40).make(many_targets());
    other.open();
    other.keys(&[Key::PageDown, Key::End, Key::Home]);
    assert_eq!(lock(&other.core().ui).state.table_sel, 0);
}

#[tokio::test]
async fn t_hides_a_long_list_and_v_opens_the_box_of_the_chosen_target() {
    let mut w = tall(40).make(many_targets());
    w.open();
    w.keys(&[Key::Tab, Key::End, Key::Sign('t')]);
    assert!(!w.has("░") && !w.has(" of 23 "));
    w.keys(&[Key::Sign('t'), Key::Tab]);
    assert_eq!(selected_name(&w), "web23");
    assert!(w.has(" 14-23 of 23 "));
    w.typed("v");
    assert!(w.has("╭─ ssh  web23"));
}

#[tokio::test]
async fn the_screen_is_the_sink_and_the_host_of_start() {
    let mut w = fixture();
    w.ready();
    let sink = lock(&w.rows.sink).clone().expect("attached");
    sink.text(Which::Stdout, "through the sink\n", true);
    sink.started(Started {
        call_id: "eeeeeeeeeeeeeeee".into(),
        id: 4,
        text: "a started row".into(),
        ts: None,
    });
    assert!(sink.take("eeeeeeeeeeeeeeee").is_some());
    w.draw();
    assert!(w.has("through the sink") && w.has("a started row"));
    let host: &dyn ScreenHost = &w.screen;
    host.close();
    sink.text(Which::Stdout, "late\n", true);
    assert!(sink.take("eeeeeeeeeeeeeeee").is_none());
}

#[test]
fn stops_of_a_question() {
    let (stop, at) = watch::channel(false);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("a runtime");
    runtime.block_on(async {
        stop.send(true).ok();
        any_stopped(vec![at.clone()]).await;
        any_stopped(vec![watch::channel(false).1, at.clone()]).await;
        stopped(at).await;
    });
}

// Stalls the terminal until it is dropped: also when the test fails, so that it does not hang.
struct Stalled(Grid);

impl Stalled {
    fn new(output: &Grid) -> Stalled {
        output.stall(true);
        Stalled(output.clone())
    }
}

impl Drop for Stalled {
    fn drop(&mut self) {
        self.0.stall(false);
    }
}

// Runs the call on a thread of its own: true when it came back.
fn returns(call: impl FnOnce() + Send + 'static) -> bool {
    let (done, heard) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        call();
        done.send(()).ok();
    });
    heard.recv_timeout(DEADLINE / 4).is_ok()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_terminal_that_nobody_reads_holds_no_stop() {
    let w = fixture();
    w.screen.open().expect("open");
    let (output, clock) = (w.output.clone(), w.clock.clone());
    drawn(&clock, || output.screen_rows()[0].contains("ksproxy")).await;
    let stalled = Stalled::new(&output);
    // The drawing of this row never ends.
    let core = w.core().clone();
    std::thread::spawn(move || core.text(Which::Stdout, "a row nobody reads\n", true));
    tokio::time::sleep(Duration::from_millis(100)).await;
    clock.fetch_add(1000, Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(100)).await;
    let core = w.core().clone();
    assert!(returns(move || core.leave()), "leave waits for the terminal");
    // What start says then is dropped, and waits for nothing.
    let core = w.core().clone();
    assert!(returns(move || {
        core.text(Which::Stdout, "CLOSING\n", true);
        core.observe(RowInfo {
            id: None,
            entry: None,
            said: None,
            project: None,
            stream: Which::Stdout,
        });
        assert!(core.take("aaaaaaaaaaaaaaaa").is_none());
        assert!(!core.showing());
    }));
    drop(stalled);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_slow_terminal_loses_no_row() {
    let w = fixture();
    w.screen.open().expect("open");
    let (output, clock) = (w.output.clone(), w.clock.clone());
    drawn(&clock, || output.screen_rows()[0].contains("ksproxy")).await;
    let stalled = Stalled::new(&output);
    let core = w.core().clone();
    std::thread::spawn(move || core.text(Which::Stdout, "first\n", true));
    clock.fetch_add(1000, Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(100)).await;
    // A row that comes while a drawing is stuck waits for it, as with Node.
    let core = w.core().clone();
    let second = std::thread::spawn(move || core.text(Which::Stdout, "second\n", true));
    tokio::time::sleep(LEAVE_LIMIT + Duration::from_millis(500)).await;
    assert!(!second.is_finished());
    drop(stalled);
    second.join().expect("the row");
    drawn(&clock, || output.screen_rows().iter().any(|row| row.contains("second"))).await;
}

// The faults that a review planted and no test saw.

#[tokio::test]
async fn only_a_small_y_confirms() {
    let mut w = fixture();
    w.register(ReconnectFails::No, None);
    w.ready();
    for not in [Key::Sign('Y'), Key::Enter, Key::Space] {
        w.keys(&[Key::Sign('q'), not.clone()]);
        assert!(w.core().showing(), "{not:?} stopped");
        w.keys(&[Key::Tab, Key::Sign('r'), not.clone(), Key::Tab]);
        w.settle().await;
        assert!(lock(&w.sent).is_empty(), "{not:?} reconnected");
    }
}

#[tokio::test]
async fn a_project_that_registers_again_takes_the_place_of_the_first() {
    let mut w = fixture();
    w.ready();
    w.register(ReconnectFails::Yes, None);
    w.register(ReconnectFails::No, None);
    w.core().add_project(Project {
        project: Some("acme".into()),
        ..quiet_project()
    });
    assert_eq!(lock(&w.core().ui).projects.len(), 2);
    w.keys(&[Key::Tab, Key::Sign('r'), Key::Sign('y')]);
    w.settle().await;
    assert!(!w.has("the reconnect failed"), "the first one answered");
}

fn box_scroll(w: &Fixture) -> usize {
    match lock(&w.core().ui).state.mode {
        Some(Mode::Box { scroll, .. }) => scroll,
        _ => panic!("no box"),
    }
}

#[tokio::test]
async fn a_box_is_72_wide_has_its_room_and_stops_at_its_end() {
    let mut w = Setup {
        columns: 140,
        rows: 10,
        ..Setup::default()
    }
    .make(Vec::new());
    w.open();
    let command: String = (0..700).map(|i| char::from(b'a' + (i % 26) as u8)).collect();
    w.row(1, call(json!({ "command": command, "stdoutBytes": 5 })), "a long call");
    w.typed("v");
    // What shows inside the frame, without the frame and the spaces after the text.
    let inside = |w: &Fixture| -> Vec<String> {
        let rows = w
            .lines
            .iter()
            .filter_map(|line| ksp_base::js::trim_start(line).strip_prefix("│ "));
        // The last place before the frame is the scroll bar.
        rows.filter_map(|row| row.strip_suffix('│'))
            .map(|row| ksp_base::js::trim_end(row.trim_end_matches(['█', '░'])).to_owned())
            .collect()
    };
    // 10 rows: the header and the keys stay, the frame takes two, so 6 lines of the box show.
    assert_eq!(inside(&w).len(), 6, "{:?}", w.lines);
    assert!(w.lines.iter().any(|line| places_in(line) == 34 + 72), "{:?}", w.lines);
    // The command is wrapped at the room inside a box of 72: no sign of it is lost at the frame.
    let shown = inside(&w)[1..].concat();
    assert!(
        shown.starts_with("command: ") && command.starts_with(&shown["command: ".len()..]),
        "{shown}"
    );
    assert_eq!(inside(&w)[1].len(), 68);
    for _ in 0..40 {
        w.keys(&[Key::Down]);
    }
    // At the end the last line of the box is the last that shows.
    assert_eq!(inside(&w).last().map(String::as_str), Some("size: out 5B"));
    let end = box_scroll(&w);
    let last = w.lines.clone();
    w.keys(&[Key::Down]);
    assert_eq!(box_scroll(&w), end);
    // One up from the end moves at once.
    w.keys(&[Key::Up]);
    assert_eq!(box_scroll(&w), end - 1);
    assert_ne!(w.lines, last);
}

#[tokio::test]
async fn a_line_takes_the_entry_of_no_row_before_it() {
    let mut w = bare();
    w.open();
    w.info(5, call(json!({"callId": "aaaaaaaaaaaaaaaa"})));
    w.text(Which::Stdout, "aaaaaaaa  the call\n", true);
    w.text(Which::Stdout, "a line that start wrote by itself\n", true);
    let ui = lock(&w.core().ui);
    assert_eq!(ui.state.rows.len(), 2);
    assert!(ui.state.rows[1].entry.is_none());
    assert_ne!(ui.state.rows[1].id, 5);
}

#[tokio::test]
async fn the_result_of_a_call_keeps_the_project_and_what_was_said() {
    let mut w = bare();
    w.open();
    w.core().observe(RowInfo {
        id: Some(3),
        entry: Some(object(call(json!({"event": "call_start"})))),
        said: Some(object(json!({"text": "said"}))),
        project: Some("acme".into()),
        stream: Which::Stdout,
    });
    w.started("dddddddddddddddd", 3, "x STARTED");
    let slot = w.core().take("dddddddddddddddd").expect("a slot");
    assert!((slot.replace)("x ok"));
    let ui = lock(&w.core().ui);
    let row = ui.state.row_of(3).expect("the row");
    assert_eq!(row.project.as_deref(), Some("acme"));
    assert_eq!(row.said, Some(object(json!({"text": "said"}))));
}

#[tokio::test]
async fn the_terminal_is_back_before_start_is_told_to_stop() {
    for keys in [vec![Key::CtrlC], vec![Key::Sign('q'), Key::Sign('y')]] {
        let mut w = fixture();
        w.ready();
        w.keys(&keys);
        assert_eq!(w.heard(), [Signal::Interrupt]);
        assert!(!w.sent_over_the_screen.load(Ordering::SeqCst));
    }
    let mut w = fixture();
    w.ready();
    w.core().input(b"");
    assert_eq!(w.heard(), [Signal::HangUp]);
    assert!(!w.sent_over_the_screen.load(Ordering::SeqCst));
}

#[tokio::test]
async fn while_the_screen_shows_it_can_always_ask() {
    let mut w = fixture();
    w.ready();
    let real = Arc::new(Real {
        cannot: true,
        ..Real::default()
    });
    assert!(ScreenTerminal::of(&w.screen.core, real).can_ask());
}

#[tokio::test]
async fn signals_that_were_missed_draw_anew_at_the_size_of_now() {
    let w = fixture();
    w.screen.open().expect("open");
    let (output, clock) = (w.output.clone(), w.clock.clone());
    let shows = |text: &str| output.screen_rows().iter().any(|row| row.contains(text));
    drawn(&clock, || shows(" following")).await;
    // The new size, with more signals than the channel holds: none of them alone draws anew.
    output.resize(60, 16);
    for _ in 0..200 {
        w.signals.send(Signal::Continue).ok();
    }
    drawn(&clock, || shows(" following")).await;
}

#[tokio::test]
async fn a_channel_of_signals_that_is_gone_leaves_the_screen_open() {
    let w = Setup {
        deaf: true,
        ..Setup::default()
    }
    .make(targets());
    w.screen.open().expect("open");
    let (output, clock) = (w.output.clone(), w.clock.clone());
    let shows = |text: &str| output.screen_rows().iter().any(|row| row.contains(text));
    drawn(&clock, || shows(" following")).await;
    w.pad.send(b"/zz\r");
    drawn(&clock, || shows("search \"zz\"")).await;
    assert!(w.core().showing());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_panic_while_it_draws_gives_the_terminal_back_and_tells_start() {
    let mut w = fixture();
    w.core().add_project(Project {
        rule_text: Arc::new(|_, _, _, _| panic!("a value that is never printed")),
        ..quiet_project()
    });
    let failed = w.screen.failed();
    w.screen.open().expect("open");
    let (output, clock) = (w.output.clone(), w.clock.clone());
    drawn(&clock, || output.screen_rows()[0].contains("ksproxy")).await;
    w.info(
        1,
        call(json!({"callId": "aaaaaaaaaaaaaaaa", "ruleAt": "allow[0]", "rulesVersion": "v"})),
    );
    w.core().text(Which::Stdout, "aaaaaaaa  the call\n", true);
    drawn(&clock, || {
        output.screen_rows().iter().any(|row| row.contains("the call"))
    })
    .await;
    w.pad.send(b"v");
    let words = tokio::time::timeout(DEADLINE, failed).await.expect("start is told");
    assert_eq!(words, "internal error");
    assert!(!output.model().alternate && !w.pad.raw().on);
    assert!(!w.core().showing());
    assert_eq!(*lock(&w.rows.normal), "ksproxy: internal error\n");
    // Who asks later hears it too.
    assert_eq!(w.screen.failed().await, "internal error");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_panic_of_a_task_of_r_tells_start() {
    let mut w = fixture();
    w.core().add_project(Project {
        reconnect: Arc::new(|_, _| Box::pin(async { panic!("never printed") })),
        ..quiet_project()
    });
    let failed = w.screen.failed();
    w.ready();
    w.keys(&[Key::Tab, Key::Sign('r'), Key::Sign('y')]);
    let words = tokio::time::timeout(DEADLINE, failed).await.expect("start is told");
    assert_eq!(words, "internal error");
    assert!(!w.core().showing() && !w.output.model().alternate);
}

#[tokio::test]
async fn a_screen_that_ends_well_has_not_failed() {
    let mut w = fixture();
    w.ready();
    let mut failed = w.screen.failed();
    w.screen.close();
    let waited = tokio::time::timeout(Duration::from_millis(50), &mut failed).await;
    assert!(waited.is_err());
    drop(w);
    assert!(tokio::time::timeout(Duration::from_millis(50), failed).await.is_err());
}

// A target whose rules are longer than the box of a screen of 24 rows.
const RULES: [&str; 20] = [
    "uptime",
    "df -h",
    "free -m",
    "whoami",
    "hostname",
    "date",
    "uname -a",
    "ls /var/log",
    "ls /srv",
    "cat /etc/os-release",
    "tail -n 200 /var/log/nginx/error.log",
    "tail -n 200 /var/log/nginx/access.log",
    "systemctl status nginx",
    "systemctl status ssh",
    "journalctl -u nginx -n 100",
    "du -sh /srv",
    "ps aux",
    "ss -tln",
    "id",
    "nproc",
];

fn long_target() -> Item {
    Item {
        kind: "ssh".into(),
        base: None,
        target: Some(object(
            json!({"name": "web1", "kind": "ssh", "host": "web1.example.com",
            "allow": RULES, "block": ["rm *", "reboot"], "description": "web servers"}),
        )),
        raw: Some(Object::new()),
        forward: None,
    }
}

fn long_box(columns: usize, rows: usize) -> Fixture {
    let mut w = Setup {
        columns,
        rows,
        ..Setup::default()
    }
    .make(targets());
    w.core().add_project(Project {
        item: Arc::new(|_| Some(long_target())),
        ..quiet_project()
    });
    w.ready();
    w.record(up("web1", "ssh", "22 rules"), None);
    w.keys(&[Key::Tab, Key::Sign('v')]);
    w
}

fn box_rows(w: &Fixture) -> Vec<String> {
    let top = w.lines.iter().position(|line| line.contains('╭'));
    let bottom = w.lines.iter().position(|line| line.contains('╰'));
    match (top, bottom) {
        (Some(top), Some(bottom)) => w.lines[top..=bottom].to_vec(),
        _ => Vec::new(),
    }
}

// A row of a box from its left edge to its right edge, without what stands beside it.
fn box_of(line: &str) -> &str {
    let from = line.find(['╭', '│', '╰']).unwrap_or(0);
    let to = ['╮', '│', '╯']
        .iter()
        .filter_map(|&edge| line.rfind(edge).map(|at| at + edge.len_utf8()));
    line.get(from..to.max().unwrap_or(line.len())).unwrap_or(line)
}

// The rows of the box, each without what stands beside it.
fn boxed(w: &Fixture) -> Vec<String> {
    box_rows(w).iter().map(|line| box_of(line).to_owned()).collect()
}

// The lines in view and all of them, as the top line of the box says them.
fn count_of(w: &Fixture) -> String {
    let Some(top) = box_rows(w).first().cloned() else {
        return String::new();
    };
    let words: Vec<&str> = top.split(' ').collect();
    let of = words.iter().position(|word| *word == "of");
    of.map_or_else(String::new, |of| words[of - 1..=of + 1].join(" "))
}

fn resize(w: &mut Fixture, columns: usize, rows: usize) {
    w.output.resize(columns, rows);
    w.draw();
}

#[tokio::test]
async fn a_box_scrolls_by_a_row_by_the_rows_in_view_and_to_its_ends() {
    let mut w = long_box(80, 24);
    w.row(1, call(json!({})), "14:20:00  ssh   web1    ok  0.4s  uptime");
    let behind = |w: &Fixture| {
        let ui = lock(&w.core().ui);
        (ui.state.table_sel, ui.state.sel, ui.state.follow)
    };
    let before = behind(&w);
    assert_eq!(count_of(&w), "1-15 of 28");
    for (key, count) in [
        (Key::Down, "2-16 of 28"),
        (Key::Down, "3-17 of 28"),
        (Key::Up, "2-16 of 28"),
        (Key::PageDown, "14-28 of 28"),
        (Key::Down, "14-28 of 28"),
        (Key::PageUp, "1-15 of 28"),
        (Key::Up, "1-15 of 28"),
        (Key::End, "14-28 of 28"),
        (Key::Up, "13-27 of 28"),
        (Key::Home, "1-15 of 28"),
        (Key::Sign('x'), "1-15 of 28"),
    ] {
        w.keys(std::slice::from_ref(&key));
        assert_eq!(count_of(&w), count, "{key:?}");
    }
    // Several keys before a draw, as one swipe of the wheel gives them: each one counts.
    for key in [Key::End, Key::Up, Key::Up] {
        w.core().on_key(key);
    }
    w.draw();
    assert_eq!(count_of(&w), "12-26 of 28");
    assert_eq!(behind(&w), before);
}

#[tokio::test]
async fn pgup_and_pgdn_move_a_box_by_the_rows_it_shows() {
    let mut w = long_box(80, 12);
    assert_eq!(count_of(&w), "1-8 of 28");
    w.keys(&[Key::PageDown]);
    assert_eq!(count_of(&w), "9-16 of 28");
    w.keys(&[Key::PageUp]);
    assert_eq!(count_of(&w), "1-8 of 28");
}

#[tokio::test]
async fn a_resize_cuts_the_text_of_a_box_anew_and_a_small_screen_shows_none() {
    let mut w = long_box(80, 24);
    w.keys(&[Key::End]);
    resize(&mut w, 80, 10);
    assert_eq!(count_of(&w), "14-19 of 28");
    resize(&mut w, 80, 50);
    // A taller window shows 15 lines at most, and fills them.
    assert_eq!(count_of(&w), "14-28 of 28");
    assert!(box_rows(&w).iter().any(|line| line.contains("  nproc")));
    // The long rules are two lines here.
    resize(&mut w, 40, 12);
    assert_eq!(count_of(&w), "14-21 of 30");
    resize(&mut w, 19, 12);
    assert!(!w.has("╭"));
    resize(&mut w, 40, 4);
    assert!(!w.has("╭"));
    w.typed("v");
    resize(&mut w, 40, 12);
    assert!(!w.has("╭"));
}

#[tokio::test]
async fn the_keys_bar_under_a_box_words_the_keys_as_the_box_does() {
    let mut w = long_box(80, 24);
    let words = |w: &Fixture| {
        let bottom = box_rows(w).last().cloned().unwrap_or_default();
        let inner = bottom.trim_start_matches(' ').trim_start_matches("╰─");
        let inner = inner.trim_end_matches('╯').trim_end_matches('─');
        inner.trim_end_matches(' ').to_owned()
    };
    for (columns, rows, keys) in [
        (80, 24, " ↑↓ PgUp PgDn scroll · v or Esc close"),
        (40, 12, " ↑↓ scroll · v or Esc close"),
        (80, 50, " ↑↓ PgUp PgDn scroll · v or Esc close"),
    ] {
        resize(&mut w, columns, rows);
        assert_eq!(words(&w), keys);
        assert_eq!(w.bottom(), keys);
    }
    // A screen too small for a box has the bar alone; also one narrower than the words, where the bar is cut.
    for (columns, bar) in [(19, " v or Esc close"), (18, " v or Esc close"), (10, " v or Esc…")] {
        resize(&mut w, columns, 24);
        assert!(!w.has("╭"));
        assert_eq!(w.bottom(), bar);
    }
}

#[tokio::test]
async fn a_log_that_grows_behind_a_box_leaves_its_text_where_it_is() {
    let mut w = long_box(80, 24);
    w.keys(&[Key::Down, Key::Down]);
    let before = box_rows(&w);
    for i in 0..30 {
        let text = format!("14:20:00  ssh   web1    ok  0.4s  echo {i}");
        w.row(100 + i, call(json!({})), &text);
    }
    assert_eq!(box_rows(&w), before);
    w.keys(&[Key::Esc]);
    assert!(w.has("echo 29"));
}

#[tokio::test]
async fn after_a_box_f_still_selects_the_newest_row() {
    let mut w = fixture();
    w.ready();
    for i in 0..30 {
        let text = format!("14:20:00  ssh   web1    ok  0.4s  echo {i}");
        w.row(i, call(json!({})), &text);
    }
    w.keys(&[Key::Sign('v'), Key::Down, Key::PageDown, Key::Esc]);
    for _ in 0..60 {
        w.keys(&[Key::Up]);
    }
    assert!(w.selected().ends_with("echo 0"), "{}", w.selected());
    w.keys(&[Key::Sign('f'), Key::Up, Key::Up]);
    assert!(w.selected().ends_with("echo 29"), "{}", w.selected());
}

#[tokio::test]
async fn a_box_dims_the_screen_behind_it_with_colour_only() {
    for (env, dimmed) in [
        (vec![], true),
        (vec![("NO_COLOR", "1")], false),
        (vec![("TERM", "dumb")], false),
    ] {
        let mut w = Setup {
            env: env.clone(),
            ..Setup::default()
        }
        .make(targets());
        w.ready();
        w.row(1, call(json!({})), "14:20:00  ssh   web1    ok  0.4s  uptime");
        w.typed("v");
        assert_eq!(w.lines[0].starts_with("\u{1b}[2m"), dimmed, "{env:?}");
        assert_eq!(w.bottom().starts_with("\u{1b}[2m"), dimmed);
        // The box itself has no code; the screen beside it is dimmed.
        assert!(box_rows(&w).iter().all(|line| !box_of(line).contains('\u{1b}')));
        w.typed("v");
        assert!(!w.has("\u{1b}[2m"));
    }
}

// The boxes as they are drawn, row by row.
#[tokio::test]
async fn the_box_of_a_target_with_a_long_rule_list_scrolled_to_the_middle() {
    let mut w = long_box(80, 24);
    w.keys(&[Key::Down, Key::Down, Key::Down, Key::Down]);
    let expected = [
        "╭─ ssh  web1 ───────────────────────────────────────────── 5-19 of 28 ─╮",
        "│ allow:                                                              ░│",
        "│   uptime                                                            ░│",
        "│   df -h                                                             █│",
        "│   free -m                                                           █│",
        "│   whoami                                                            █│",
        "│   hostname                                                          █│",
        "│   date                                                              █│",
        "│   uname -a                                                          █│",
        "│   ls /var/log                                                       █│",
        "│   ls /srv                                                           █│",
        "│   cat /etc/os-release                                               ░│",
        "│   tail -n 200 /var/log/nginx/error.log                              ░│",
        "│   tail -n 200 /var/log/nginx/access.log                             ░│",
        "│   systemctl status nginx                                            ░│",
        "│   systemctl status ssh                                              ░│",
        "╰─ ↑↓ PgUp PgDn scroll · v or Esc close ───────────────────────────────╯",
    ];
    assert_eq!(boxed(&w), expected);
}

#[tokio::test]
async fn the_box_of_the_same_target_on_80_by_24_and_on_40_by_12() {
    let wide = [
        "╭─ ssh  web1 ───────────────────────────────────────────── 1-15 of 28 ─╮",
        "│ status: UP                                                          █│",
        "│ description: web servers                                            █│",
        "│ allowed: 22 rules                                                   █│",
        "│                                                                     █│",
        "│ allow:                                                              █│",
        "│   uptime                                                            █│",
        "│   df -h                                                             █│",
        "│   free -m                                                           █│",
        "│   whoami                                                            ░│",
        "│   hostname                                                          ░│",
        "│   date                                                              ░│",
        "│   uname -a                                                          ░│",
        "│   ls /var/log                                                       ░│",
        "│   ls /srv                                                           ░│",
        "│   cat /etc/os-release                                               ░│",
        "╰─ ↑↓ PgUp PgDn scroll · v or Esc close ───────────────────────────────╯",
    ];
    assert_eq!(boxed(&long_box(80, 24)), wide);
    let narrow = [
        "╭─ ssh  web1 ────────────── 1-8 of 30 ─╮",
        "│ status: UP                          █│",
        "│ description: web servers            █│",
        "│ allowed: 22 rules                   ░│",
        "│                                     ░│",
        "│ allow:                              ░│",
        "│   uptime                            ░│",
        "│   df -h                             ░│",
        "│   free -m                           ░│",
        "╰─ ↑↓ scroll · v or Esc close ─────────╯",
    ];
    assert_eq!(box_rows(&long_box(40, 12)), narrow);
}

#[tokio::test]
async fn the_box_of_a_row_of_the_log_short_is_of_the_same_size_with_blank_lines() {
    let mut w = Setup {
        rows: 24,
        ..Setup::default()
    }
    .make(targets());
    w.ready();
    let message = "the MCP server did not answer server/discover";
    w.core().observe(RowInfo {
        id: Some(3),
        entry: Some(object(
            json!({"ts": NOW, "event": "target_down", "kind": "mcp", "target": "docs", "message": message}),
        )),
        said: None,
        project: None,
        stream: Which::Stderr,
    });
    w.text(Which::Stderr, "14:20:10  mcp   docs        DOWN\n", true);
    w.typed("v");
    // The title has the local time of the entry, the text is as it was written.
    let at = ksp_base::time::local(ksp_base::time::date_ms(&NOW.into()).expect("a date"));
    let title = format!("╭─ {:02}:{:02}:{:02}  mcp  docs ", at.hour, at.minute, at.second);
    let row = |text: &str| format!("│ {text}{}│", " ".repeat(72 - 3 - places_in(text)));
    let mut expected = vec![
        format!("{title}{}╮", "─".repeat(72 - 1 - places_in(&title))),
        row("14:20:10  mcp   docs        DOWN"),
        row("reason: the MCP server did not answer server/discover"),
    ];
    expected.extend(std::iter::repeat_n(row(""), 13));
    expected.push(format!("╰─ v or Esc close {}╯", "─".repeat(72 - 2 - 17)));
    assert_eq!(boxed(&w), expected);
}

// The box of the key ?: the keys that the bar does not name.
const HISTORY: &str = "h  history    earlier runs";
const AGENT: &str = "a  agent      connect an agent";
const RECONNECT: &str = "r  reconnect  the selected target";
const SECRET: &str = "s  secret     type the missing secret";

fn more_world() -> Fixture {
    let mut w = fixture();
    w.register(ReconnectFails::No, None);
    w.ready();
    w
}

fn top_of_more() -> String {
    format!("╭─ more {}╮", "─".repeat(25))
}

#[tokio::test]
async fn the_key_of_more_opens_its_box_with_h_and_a_and_it_and_esc_close_it_with_nothing_done() {
    let mut w = Setup {
        env: Vec::new(),
        ..Setup::default()
    }
    .make(targets());
    w.ready();
    let before = w.all();
    for close in [Key::Sign('?'), Key::Esc] {
        w.typed("?");
        assert_eq!(
            boxed(&w),
            [
                top_of_more(),
                "│ h  history    earlier runs     │".to_owned(),
                "│ a  agent      connect an agent │".to_owned(),
                format!("╰─ ? or Esc close {}╯", "─".repeat(15)),
            ]
        );
        assert!(w.lines[0].starts_with("\u{1b}[2m"));
        assert_eq!(without_colour(w.bottom()), " ? or Esc close");
        w.keys(&[close]);
        assert_eq!(w.all(), before);
    }
    assert!(lock(&w.sent).is_empty());
}

#[tokio::test]
async fn the_box_of_more_is_as_wide_as_its_longest_line_in_the_middle_of_the_screen() {
    let mut w = Setup {
        rows: 24,
        ..Setup::default()
    }
    .make(targets());
    w.ready();
    w.typed("?");
    let top = w.lines.iter().position(|line| line.contains('╭')).expect("a box");
    assert_eq!(top, 10);
    let row = without_colour(&w.lines[top]);
    assert_eq!(row.chars().position(|sign| sign == '╭'), Some((80 - 34) / 2));
    assert_eq!(box_body(&w), [HISTORY, AGENT]);
}

#[tokio::test]
async fn the_box_of_more_in_the_table_names_r_and_s_only_for_a_target_that_waits_for_a_secret() {
    let mut w = more_world();
    w.keys(&[Key::Tab, Key::Sign('?')]);
    assert_eq!(box_body(&w), [HISTORY, AGENT, RECONNECT]);
    w.keys(&[Key::Esc]);
    skipped(&mut w);
    w.keys(&[Key::Down, Key::Sign('?')]);
    assert_eq!(box_body(&w), [HISTORY, AGENT, RECONNECT, SECRET]);
    assert_eq!(places_in(&boxed(&w)[0]), places_in(SECRET) + 4);
    // The box follows the target while it is open.
    w.record(up("db1", "pg", "1 rule"), None);
    assert_eq!(box_body(&w), [HISTORY, AGENT, RECONNECT]);
}

#[tokio::test]
async fn the_box_of_more_in_the_log_and_of_an_empty_table_names_no_r_and_no_s() {
    let mut w = more_world();
    skipped(&mut w);
    w.keys(&[Key::Tab, Key::Down, Key::Tab, Key::Sign('?')]);
    assert_eq!(box_body(&w), [HISTORY, AGENT]);
    w.typed("s");
    assert!(boxed(&w)[0].contains("╭─ more "));
    let mut empty = bare();
    empty.open();
    empty.keys(&[Key::Tab, Key::Sign('?')]);
    assert_eq!(box_body(&empty), [HISTORY, AGENT]);
}

#[tokio::test]
async fn h_a_and_r_in_the_box_of_more_close_it_and_do_what_the_key_does() {
    let mut w = more_world();
    w.typed("?");
    assert!(boxed(&w)[0].contains("╭─ more "));
    w.typed("h");
    assert!(!w.has("╭"));
    w.settle().await;
    assert!(w.has("no earlier rows in the log"));
    w.typed("?a");
    assert!(boxed(&w)[0].contains("Connect an agent"));
    w.keys(&[Key::Sign('a'), Key::Tab, Key::Sign('?'), Key::Sign('r')]);
    assert!(!w.has("╭"));
    assert!(w.has("web1 is up: reconnect? y/n"));
    w.typed("y");
    w.settle().await;
    assert_eq!(*lock(&w.sent), ["web1"]);
    w.record(entry("target_down", "web1", "down"), None);
    w.typed("?r");
    w.settle().await;
    assert_eq!(*lock(&w.sent), ["web1", "web1"]);
}

#[tokio::test]
async fn s_in_the_box_of_more_closes_it_and_asks_for_the_secret() {
    let mut w = more_world();
    skipped(&mut w);
    w.keys(&[Key::Tab, Key::Down, Key::Sign('?')]);
    assert!(boxed(&w)[0].contains("╭─ more "));
    w.typed("s");
    assert!(!w.has("╭"));
    assert!(w.has("DB_PASSWORD (typed hidden): "));
    w.keys(&[Key::Sign('x'), Key::Enter]);
    w.settle().await;
    assert_eq!(*lock(&w.stored), [("DB_PASSWORD".to_owned(), "x".to_owned())]);
}

#[tokio::test]
async fn any_other_key_in_the_box_of_more_is_nothing() {
    let mut w = more_world();
    w.typed("?");
    let open = w.all();
    w.typed("rsvcqnytf/");
    w.keys(&[
        Key::Tab,
        Key::Enter,
        Key::Space,
        Key::Up,
        Key::Down,
        Key::PageDown,
        Key::End,
    ]);
    w.keys(&[Key::Paste("ha?".into())]);
    assert_eq!(w.all(), open);
    w.keys(&[Key::Esc, Key::Tab, Key::Sign('?')]);
    let in_table = w.all();
    w.keys(&[Key::Sign('s'), Key::Down]);
    assert_eq!(w.all(), in_table);
    assert!(lock(&w.sent).is_empty());
}

#[tokio::test]
async fn the_key_of_more_does_nothing_in_another_box_or_a_question_and_is_a_letter_where_text_is_typed() {
    let mut w = more_world();
    w.row(1, call(json!({})), "row one");
    for key in ["v", "a"] {
        w.typed(key);
        let open = w.all();
        w.typed("?");
        assert_eq!(w.all(), open);
        w.keys(&[Key::Esc]);
    }
    w.typed("q?");
    assert!(!w.has("╭"));
    w.typed("/?");
    assert!(w.has(" / ?▌"));
    w.keys(&[Key::Esc]);
    let answer = ask(&turns(&w), "secret: ", None);
    w.settle().await;
    w.keys(&[Key::Sign('?'), Key::Enter]);
    assert!(text_of(answer).await == typed("?"));
}

#[tokio::test]
async fn the_box_of_more_in_a_small_window_is_cut_and_scrolls_and_below_20_by_5_is_none() {
    let mut w = more_world();
    w.typed("?");
    resize(&mut w, 24, 16);
    assert_eq!(box_body(&w), ["h  history    earli…", "a  agent      conne…"]);
    assert_eq!(places_in(&boxed(&w)[0]), 24);
    resize(&mut w, 80, 5);
    assert!(boxed(&w)[0].contains(" 1-1 of 2 "));
    assert!(
        boxed(&w)
            .last()
            .is_some_and(|row| row.contains("╰─ ↑↓ scroll · ? or Esc close ─"))
    );
    w.keys(&[Key::Down]);
    assert!(boxed(&w)[0].contains(" 2-2 of 2 "));
    resize(&mut w, 19, 16);
    assert!(!w.has("╭"));
    w.typed("?");
    resize(&mut w, 80, 16);
    assert!(!w.has("╭"));
}

mod beside;
mod earlier;

// `beforeOpen`: once, while the normal screen still shows.
#[tokio::test]
async fn what_runs_before_the_screen_opens_runs_once_on_the_normal_screen() {
    let mut w = fixture();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let (noted, output) = (seen.clone(), w.output.clone());
    w.screen
        .before_open(Box::new(move || noted.lock().unwrap().push(output.model().alternate)));
    w.open();
    w.open();
    assert_eq!(*seen.lock().unwrap(), [false]);
    assert!(w.output.model().alternate);
}
