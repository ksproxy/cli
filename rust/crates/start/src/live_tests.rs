//! test/start-live.test.js, case by case (CASES-rows.md), and the recorded answers of `rowsOf`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use ksp_base::opening_line::Exclusive;
use ksp_base::traits::{Boxed, OwnerTerminal, Stop, Turn, Typed};
use ksp_base::{Env, answers};
use tokio::sync::{Notify, broadcast, watch};

use super::*;

const ESC: &str = "\u{1b}";

fn up(n: u64) -> String {
    format!("{ESC}[{n}A\r{ESC}[2K")
}

fn down(n: u64) -> String {
    format!("{ESC}[{n}B\r")
}

/// A stand-in stream: what was written, and what a terminal says of itself.
struct Out {
    text: Mutex<String>,
    tty: bool,
    columns: Mutex<Option<u64>>,
    height: Mutex<Option<u64>>,
    device: Option<u64>,
    closed: AtomicBool,
}

impl Out {
    fn text(&self) -> String {
        self.text.lock().unwrap().clone()
    }
}

impl Stream for Out {
    fn write(&self, text: &str) -> std::io::Result<()> {
        if self.closed.load(Ordering::SeqCst) {
            return Err(std::io::ErrorKind::BrokenPipe.into());
        }
        self.text.lock().unwrap().push_str(text);
        Ok(())
    }
    fn is_tty(&self) -> bool {
        self.tty
    }
    fn columns(&self) -> Option<u64> {
        *self.columns.lock().unwrap()
    }
    fn rows(&self) -> Option<u64> {
        *self.height.lock().unwrap()
    }
    fn device(&self) -> Option<u64> {
        self.device
    }
}

#[derive(Clone, Copy)]
struct Tty {
    tty: bool,
    columns: Option<u64>,
    rows: Option<u64>,
    device: Option<u64>,
}

impl Default for Tty {
    fn default() -> Tty {
        Tty {
            tty: true,
            columns: Some(40),
            rows: Some(24),
            device: None,
        }
    }
}

fn stream(shape: Tty) -> Arc<Out> {
    Arc::new(Out {
        text: Mutex::default(),
        tty: shape.tty,
        columns: Mutex::new(shape.columns),
        height: Mutex::new(shape.rows),
        device: shape.device,
        closed: AtomicBool::new(false),
    })
}

fn plain() -> Tty {
    Tty {
        tty: false,
        columns: None,
        rows: None,
        device: None,
    }
}

struct World {
    rows: Rows,
    out: Arc<Out>,
    err: Arc<Out>,
    signals: broadcast::Sender<Signal>,
}

fn world_with(out: Tty, err: Tty, env: &[(&str, &str)], observe: Option<Observe>) -> World {
    let (out, err) = (stream(out), stream(err));
    let io = Io {
        stdout: out.clone(),
        stderr: err.clone(),
    };
    let env: Env = env.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect();
    let (signals, receiver) = broadcast::channel(8);
    let rows = Rows::with_signals(&io, &env, receiver, observe);
    World {
        rows,
        out,
        err,
        signals,
    }
}

fn world(out: Tty, err: Tty) -> World {
    world_with(out, err, &[], None)
}

fn usual() -> World {
    world(Tty::default(), Tty::default())
}

fn call(call_id: &str, id: u64) -> Started {
    Started {
        call_id: call_id.into(),
        id,
        text: format!("STARTED {call_id}"),
        ts: Some("2026-12-14T19:00:59.000Z".into()),
    }
}

fn start_out(rows: &Rows, call_id: &str) {
    rows.started(Which::Stdout, call(call_id, 1));
}

fn replace(rows: &Rows, call_id: &str, text: &str) -> bool {
    (rows.take(call_id).expect("a row").replace)(text)
}

#[test]
fn rows_of_answers_as_node() {
    let count = answers::check("start-live", "rowsOf", |a| {
        let text = a[0].as_str().ok_or("not text")?;
        let columns = a[1].as_u64().ok_or("no columns")?;
        Ok(rows_of(text, columns).map_or(serde_json::Value::Null, Into::into))
    });
    assert!(count > 20);
}

#[test]
fn a_short_line_is_one_row_and_a_long_one_wraps() {
    assert_eq!(rows_of("abc\n", 10), Some(1));
    assert_eq!(rows_of("\n", 10), Some(1));
    assert_eq!(rows_of("a\nb\n", 10), Some(2));
    assert_eq!(rows_of(&format!("{}\n", "x".repeat(10)), 10), Some(1));
    assert_eq!(rows_of(&format!("{}\n", "x".repeat(11)), 10), Some(2));
    assert_eq!(rows_of(&format!("{}\nb\n", "x".repeat(25)), 10), Some(4));
}

#[test]
fn a_sign_of_uncertain_width_cannot_be_counted_and_colour_takes_no_place() {
    for text in ["日本", "e\u{301}", "★", "─────", "\u{2139}\u{fe0f}"] {
        assert_eq!(rows_of(&format!("{text}\n"), 10), None, "{text}");
    }
    assert_eq!(rows_of(&format!("{}\n", "é".repeat(10)), 10), Some(1));
    assert_eq!(rows_of(&format!("{}…\n", "x".repeat(9)), 10), Some(1));
    assert_eq!(rows_of(&format!("{ESC}[32mok{ESC}[0m{}\n", "x".repeat(8)), 10), Some(1));
    assert_eq!(rows_of(&format!("{ESC}[32m{}{ESC}[0m\n", "x".repeat(11)), 10), Some(2));
    // Only a whole colour code is taken away.
    assert_eq!(rows_of(&format!("{ESC}[32x\n"), 10), None);
    assert_eq!(rows_of(&format!("{ESC}{ESC}[m\n"), 10), None);
}

#[test]
fn a_text_without_an_end_or_with_a_control_sign_cannot_be_counted() {
    let control = [
        "abc",
        "",
        "abc\r\n",
        "a\rb\n",
        "a\tb\n",
        "a\u{8}b\n",
        "a\u{1b}[2Kb\n",
        "a\u{1b}[1Ab\n",
        "a\0b\n",
        "a\u{7f}b\n",
        "a\u{85}b\n",
        "ok\nfine\nbad\r\n",
    ];
    for text in control {
        assert_eq!(rows_of(text, 10), None, "{text:?}");
    }
}

#[test]
fn the_keys_count_from_1_for_each_rows() {
    let w = usual();
    assert_eq!([w.rows.id(), w.rows.id(), w.rows.clone().id()], [1, 2, 3]);
    assert_eq!(usual().rows.id(), 1);
}

#[test]
fn a_terminal_is_a_tty_unless_term_is_dumb() {
    let w = world(Tty::default(), plain());
    assert!(w.rows.is_terminal(Which::Stdout));
    assert!(!w.rows.is_terminal(Which::Stderr));
    let dumb = world_with(Tty::default(), Tty::default(), &[("TERM", "dumb")], None);
    assert!(!dumb.rows.is_terminal(Which::Stdout) && !dumb.rows.is_terminal(Which::Stderr));
    let xterm = world_with(Tty::default(), Tty::default(), &[("TERM", "xterm-256color")], None);
    assert!(xterm.rows.is_terminal(Which::Stdout));
}

#[test]
fn the_stream_of_rows_passes_the_shape_on_and_counts_what_it_writes() {
    let w = world(
        Tty {
            columns: Some(77),
            rows: Some(31),
            device: Some(1),
            ..Tty::default()
        },
        Tty::default(),
    );
    let view = w.rows.stream(Which::Stdout);
    assert!(view.is_tty());
    assert_eq!(
        (view.columns(), view.rows(), view.device()),
        (Some(77), Some(31), Some(1))
    );
    *w.out.columns.lock().unwrap() = Some(50);
    assert_eq!(view.columns(), Some(50), "read at each call");
    view.write("one\n").unwrap();
    assert_eq!(w.out.text(), "one\n");
    start_out(&w.rows, "c1");
    view.write("a\nb\n").unwrap();
    assert!(replace(&w.rows, "c1", "RESULT"));
    assert!(w.out.text().ends_with(&format!("{}RESULT{}", up(3), down(3))));
    let p = world(plain(), plain());
    let view = p.rows.stream(Which::Stderr);
    assert!(!view.is_tty());
    assert_eq!(view.device(), None);
}

#[test]
fn whole_lines_go_to_the_real_stream_and_are_counted() {
    let w = usual();
    start_out(&w.rows, "c1");
    w.rows.text(Which::Stdout, "one\ntwo\n");
    assert_eq!(w.out.text(), "STARTED c1\none\ntwo\n");
    assert!(replace(&w.rows, "c1", "R"));
    assert!(w.out.text().ends_with(&format!("{}R{}", up(3), down(3))));
}

#[test]
fn a_row_is_rewritten_in_place_with_the_id_and_time_of_its_start() {
    let w = usual();
    assert!(w.rows.take("nothing").is_none());
    w.rows.started(
        Which::Stdout,
        Started {
            ts: Some("TS1".into()),
            ..call("c1", 7)
        },
    );
    assert_eq!(w.out.text(), "STARTED c1\n");
    let slot = w.rows.take("c1").unwrap();
    assert_eq!((slot.id, slot.ts.as_deref()), (7, Some("TS1")));
    assert!((slot.replace)("RESULT"));
    assert_eq!(w.out.text(), format!("STARTED c1\n{}RESULT{}", up(1), down(1)));
    assert!(w.rows.take("c1").is_none(), "a call is taken once");
}

#[test]
fn each_call_goes_up_by_the_rows_since_its_own() {
    let w = usual();
    w.rows.started(Which::Stdout, call("c1", 1));
    w.rows.started(Which::Stdout, call("c2", 2));
    assert!(replace(&w.rows, "c1", "R1"));
    assert!(replace(&w.rows, "c2", "R2"));
    let wanted = format!("STARTED c1\nSTARTED c2\n{}R1{}{}R2{}", up(2), down(2), up(1), down(1));
    assert_eq!(w.out.text(), wanted);
}

#[test]
fn a_row_that_scrolled_off_is_not_rewritten() {
    for (height, limit) in [(Some(10), 10), (Some(24), 24), (None, 24), (Some(0), 24)] {
        let w = world(
            Tty {
                rows: height,
                ..Tty::default()
            },
            Tty::default(),
        );
        let survives = limit - 2;
        w.rows.started(Which::Stdout, call("keep", 5));
        w.rows.started(Which::Stdout, call("lose", 6));
        for _ in 0..survives {
            w.rows.text(Which::Stdout, "x\n");
        }
        assert!(replace(&w.rows, "lose", "R"), "{height:?}: still on the screen");
        let keep = w.rows.take("keep").unwrap();
        assert_eq!(keep.id, 5);
        assert!(!(keep.replace)("R"), "{height:?}: one row more and it scrolled off");
        start_out(&w.rows, "edge");
        for _ in 0..=survives {
            w.rows.text(Which::Stdout, "x\n");
        }
        assert!(!replace(&w.rows, "edge", "R"));
        assert!(
            w.out.text().ends_with("x\n"),
            "nothing was written by a refused rewrite"
        );
    }
}

#[test]
fn a_terminal_that_got_lower_since_is_not_rewritten() {
    let w = usual();
    start_out(&w.rows, "c1");
    for _ in 0..4 {
        w.rows.text(Which::Stdout, "x\n");
    }
    *w.out.height.lock().unwrap() = Some(5);
    assert!(!replace(&w.rows, "c1", "R"));
    assert!(!w.out.text().contains(ESC));
}

#[test]
fn wrapped_rows_count_by_their_width_and_120_is_the_width_without_columns() {
    let w = usual();
    start_out(&w.rows, "c1");
    w.rows.text(Which::Stdout, &format!("{}\n", "x".repeat(100)));
    assert!(replace(&w.rows, "c1", "R"));
    assert!(w.out.text().ends_with(&format!("{}R{}", up(4), down(4))));
    let bare = world(
        Tty {
            columns: None,
            ..Tty::default()
        },
        Tty::default(),
    );
    start_out(&bare.rows, "c1");
    bare.rows
        .text(Which::Stdout, &format!("{}\n{}\n", "x".repeat(120), "y".repeat(121)));
    assert!(replace(&bare.rows, "c1", "R"));
    assert!(bare.out.text().ends_with(&format!("{}R{}", up(4), down(4))));
}

#[test]
fn a_wrapped_row_can_push_the_started_row_off() {
    let w = world(
        Tty {
            columns: Some(10),
            rows: Some(5),
            ..Tty::default()
        },
        Tty::default(),
    );
    start_out(&w.rows, "c1");
    w.rows.text(Which::Stdout, &format!("{}\n", "x".repeat(40)));
    let slot = w.rows.take("c1").unwrap();
    assert_eq!(slot.id, 1);
    assert!(!(slot.replace)("R"));
}

// Node takes the resize of each stream; here the one signal of the window counts for every terminal.
#[test]
fn a_resize_makes_every_earlier_row_final() {
    let w = usual();
    start_out(&w.rows, "c1");
    w.rows.started(Which::Stderr, call("c2", 2));
    w.signals.send(Signal::Resize).unwrap();
    assert!(!replace(&w.rows, "c1", "R"));
    assert!(!replace(&w.rows, "c2", "R"));
    start_out(&w.rows, "c3");
    assert!(replace(&w.rows, "c3", "R"), "a row after the resize is fine");
    // A resize before the next row does not freeze it.
    w.signals.send(Signal::Resize).unwrap();
    start_out(&w.rows, "c4");
    assert!(replace(&w.rows, "c4", "R"));
    // Any other signal changes nothing.
    start_out(&w.rows, "c5");
    w.signals.send(Signal::Continue).unwrap();
    assert!(replace(&w.rows, "c5", "R"));
    // More signals than the channel holds: one of them may have been a resize.
    start_out(&w.rows, "c6");
    for _ in 0..20 {
        w.signals.send(Signal::Continue).unwrap();
    }
    assert!(!replace(&w.rows, "c6", "R"));
}

#[test]
fn a_partial_line_or_a_control_sign_freezes_the_earlier_rows() {
    for foreign in ["partial", "a\rb\n", "\u{1b}[2J", "tab\there\n"] {
        let w = usual();
        start_out(&w.rows, "c1");
        w.rows.stream(Which::Stdout).write(foreign).unwrap();
        assert!(!replace(&w.rows, "c1", "R"), "{foreign:?}");
        assert!(w.out.text().ends_with(foreign));
        start_out(&w.rows, "c2");
        w.rows.text(Which::Stdout, foreign);
        assert!(!replace(&w.rows, "c2", "R"), "{foreign:?}");
    }
}

#[test]
fn a_row_after_a_barrier_can_be_rewritten_and_a_frozen_one_keeps_its_id() {
    let w = usual();
    w.rows.stream(Which::Stdout).write("partial").unwrap();
    start_out(&w.rows, "c1");
    assert!(replace(&w.rows, "c1", "R"));
    w.rows.started(Which::Stdout, call("c2", 4));
    w.rows.stream(Which::Stdout).write("partial").unwrap();
    w.rows.text(Which::Stdout, "x\n");
    let slot = w.rows.take("c2").unwrap();
    assert_eq!(slot.id, 4);
    assert!(!(slot.replace)("R"));
}

fn on(device: Option<u64>) -> Tty {
    Tty {
        device,
        ..Tty::default()
    }
}

#[test]
fn streams_of_one_terminal_count_each_others_rows() {
    // (stdout, stderr, the rows up from a STARTED row of stdout after a line of stderr)
    for (out, err, wanted) in [(Some(7), Some(7), 2), (Some(7), Some(8), 1), (None, None, 1)] {
        let w = world(on(out), on(err));
        start_out(&w.rows, "c1");
        w.rows.text(Which::Stderr, "warning\n");
        assert!(replace(&w.rows, "c1", "R"));
        assert!(w.out.text().ends_with(&format!("{}R{}", up(wanted), down(wanted))));
    }
    let w = world(on(Some(7)), on(Some(7)));
    w.rows.started(Which::Stderr, call("e1", 1));
    w.rows.text(Which::Stdout, "x\n");
    assert!(replace(&w.rows, "e1", "R"));
    assert!(w.err.text().ends_with(&format!("{}R{}", up(2), down(2))));
}

#[test]
fn a_device_counts_only_for_a_terminal_and_one_stream_is_one_terminal() {
    let none = Tty {
        tty: false,
        device: Some(7),
        ..Tty::default()
    };
    let w = world(none, none);
    start_out(&w.rows, "c1");
    w.rows.text(Which::Stderr, "x\n");
    assert!(replace(&w.rows, "c1", "R"));
    assert!(w.out.text().ends_with(&format!("{}R{}", up(1), down(1))));
    // The same stream twice.
    let one = stream(Tty::default());
    let io = Io {
        stdout: one.clone(),
        stderr: one.clone(),
    };
    let (_signals, receiver) = broadcast::channel(1);
    let rows = Rows::with_signals(&io, &Env::default(), receiver, None);
    start_out(&rows, "c1");
    rows.text(Which::Stderr, "x\n");
    assert!(replace(&rows, "c1", "R"));
    assert!(one.text().ends_with(&format!("{}R{}", up(2), down(2))));
}

#[test]
fn a_stream_that_is_closed_is_remembered() {
    let w = usual();
    assert!(!w.rows.failed(Which::Stdout) && !w.rows.failed(Which::Stderr));
    start_out(&w.rows, "c1");
    w.out.closed.store(true, Ordering::SeqCst);
    assert!(!w.rows.failed(Which::Stdout), "nothing was written yet");
    assert!(!replace(&w.rows, "c1", "R"));
    assert!(w.rows.failed(Which::Stdout) && !w.rows.failed(Which::Stderr));
    for what in ["text", "started"] {
        let w = usual();
        w.err.closed.store(true, Ordering::SeqCst);
        if what == "text" {
            w.rows.text(Which::Stderr, "x\n");
        } else {
            w.rows.started(Which::Stderr, call("c", 1));
            assert!(w.rows.take("c").is_none(), "no row was written");
        }
        assert!(w.rows.failed(Which::Stderr), "{what}");
    }
    let w = usual();
    w.out.closed.store(true, Ordering::SeqCst);
    assert!(w.rows.stream(Which::Stdout).write("x\n").is_err());
}

/// A terminal that keeps what is called, and can hold a question open.
#[derive(Default)]
struct Asked {
    log: Arc<Mutex<Vec<String>>>,
    hold: Option<Arc<Notify>>,
    stopped: AtomicBool,
}

impl Asked {
    fn take(&self) -> Vec<String> {
        std::mem::take(&mut *self.log.lock().unwrap())
    }
}

struct AskedTurn<'a>(&'a Asked);

impl Turn for AskedTurn<'_> {
    fn ask<'a>(&'a mut self, prompt: &'a str, _: Option<Stop>) -> Boxed<'a, Typed> {
        Box::pin(async move {
            self.0.log.lock().unwrap().push(format!("ask {prompt}"));
            if let Some(hold) = &self.0.hold {
                hold.notified().await;
            }
            Typed::Text("answer".into())
        })
    }
    fn note(&mut self, text: &str) {
        self.0.log.lock().unwrap().push(format!("turn note {text}"));
    }
    fn ended(&self) -> bool {
        true
    }
}

impl Drop for AskedTurn<'_> {
    fn drop(&mut self) {
        self.0.log.lock().unwrap().push("turn over".into());
    }
}

impl Exclusive for Asked {
    fn run<'a>(&'a self, work: Box<dyn FnOnce(bool) + Send + 'a>) -> Boxed<'a, ()> {
        Box::pin(async move {
            self.log.lock().unwrap().push("line".into());
            work(false);
        })
    }
}

impl OwnerTerminal for Asked {
    fn can_ask(&self) -> bool {
        true
    }
    fn exclusive(&self, hidden: bool) -> Boxed<'_, Box<dyn Turn + '_>> {
        Box::pin(async move {
            self.log.lock().unwrap().push(format!("exclusive {hidden}"));
            Box::new(AskedTurn(self)) as Box<dyn Turn>
        })
    }
    fn note(&self, text: &str) {
        self.log.lock().unwrap().push(format!("note {text}"));
    }
    fn ctrl_c_cancels<'a>(
        &'a self,
        _: Option<Stop>,
        _: Option<Arc<dyn Fn() + Send + Sync>>,
        work: Boxed<'a, ()>,
    ) -> Boxed<'a, ()> {
        self.log.lock().unwrap().push("cancels".into());
        work
    }
    fn stop(&self) {
        self.stopped.store(true, Ordering::SeqCst);
    }
    fn stopped(&self) -> bool {
        self.stopped.load(Ordering::SeqCst)
    }
}

#[tokio::test]
async fn a_question_of_the_guarded_terminal_is_a_barrier_and_a_line_of_start_is_none() {
    let inner = Arc::new(Asked::default());
    let w = usual();
    let guarded = w.rows.guard(inner.clone());
    assert!(guarded.can_ask() && !guarded.stopped());
    guarded.stop();
    assert!(guarded.stopped() && inner.stopped());

    start_out(&w.rows, "c1");
    let (_send, stop) = watch::channel(false);
    let typed = guarded.ask_alone("Password: ", stop).await;
    assert!(matches!(typed, Typed::Text(text) if text == "answer"));
    assert!(!replace(&w.rows, "c1", "R"), "ask");
    assert_eq!(inner.take(), ["exclusive false", "ask Password: ", "turn over"]);

    start_out(&w.rows, "c2");
    guarded.note("hello");
    assert!(!replace(&w.rows, "c2", "R"), "note");
    assert_eq!(inner.take(), ["note hello"]);

    start_out(&w.rows, "c3");
    {
        let mut turn = guarded.exclusive(true).await;
        assert!(turn.ended());
        turn.note("in the block");
    }
    assert!(!replace(&w.rows, "c3", "R"), "exclusive");
    assert_eq!(inner.take(), ["exclusive true", "turn note in the block", "turn over"]);

    start_out(&w.rows, "c4");
    let mut ran = false;
    guarded.run(Box::new(|_| ran = true)).await;
    assert!(ran);
    assert_eq!(inner.take(), ["line"]);
    assert!(replace(&w.rows, "c4", "R"), "a line of start is no barrier");

    guarded.ctrl_c_cancels(None, None, Box::pin(async {})).await;
    assert_eq!(inner.take(), ["cancels"]);
}

#[tokio::test]
async fn a_row_printed_while_a_question_is_open_is_never_rewritten_and_a_dropped_question_ends_it() {
    let hold = Arc::new(Notify::new());
    let inner = Arc::new(Asked {
        hold: Some(hold),
        ..Asked::default()
    });
    let w = usual();
    let guarded = w.rows.guard(inner.clone());
    {
        let (_send, stop) = watch::channel(false);
        let mut asked = guarded.ask_alone("Password: ", stop);
        tokio::select! {
            biased;
            _ = &mut asked => panic!("the question is held"),
            () = std::future::ready(()) => {}
        }
        w.rows.started(Which::Stdout, call("b1", 7));
        w.rows.text(Which::Stdout, "a later line\n");
        let slot = w.rows.take("b1").unwrap();
        assert_eq!(slot.id, 7);
        let before = w.out.text();
        assert!(!(slot.replace)("result"));
        assert_eq!(w.out.text(), before);
        start_out(&w.rows, "open");
        // The question is dropped half way.
    }
    assert!(!replace(&w.rows, "open", "R"), "printed while it was open");
    w.rows.started(Which::Stdout, call("b2", 8));
    assert!(replace(&w.rows, "b2", "ok"), "the question is over");
}

/// A screen that keeps what it gets.
#[derive(Default)]
struct Screen {
    calls: Mutex<Vec<String>>,
}

impl Sink for Screen {
    fn text(&self, name: Which, text: &str, whole: bool) {
        self.calls
            .lock()
            .unwrap()
            .push(format!("text {name:?} {text:?} {whole}"));
    }
    fn started(&self, row: Started) {
        let line = format!("started {} {} {} {:?}", row.call_id, row.id, row.text, row.ts);
        self.calls.lock().unwrap().push(line);
    }
    fn take(&self, call_id: &str) -> Option<Slot> {
        self.calls.lock().unwrap().push(format!("take {call_id}"));
        Some(Slot {
            id: 9,
            ts: None,
            replace: Box::new(|_| true),
        })
    }
}

#[test]
fn a_screen_takes_every_row_until_it_is_detached() {
    let w = world(plain(), plain());
    let view = w.rows.stream(Which::Stdout);
    assert!(!w.rows.is_terminal(Which::Stdout));
    let screen = Arc::new(Screen::default());
    w.rows.attach(screen.clone());
    assert!(w.rows.is_terminal(Which::Stdout) && w.rows.is_terminal(Which::Stderr));
    assert!(view.is_tty());
    assert_eq!(view.columns(), Some(100_000));
    view.write("line\n").unwrap();
    w.rows.text(Which::Stderr, "whole\n");
    w.rows.started(Which::Stdout, call("c1", 3));
    assert_eq!(w.rows.take("c1").unwrap().id, 9);
    let wanted = [
        r#"text Stdout "line\n" false"#,
        r#"text Stderr "whole\n" true"#,
        r#"started c1 3 STARTED c1 Some("2026-12-14T19:00:59.000Z")"#,
        "take c1",
    ];
    assert_eq!(*screen.calls.lock().unwrap(), wanted);
    assert_eq!(w.out.text() + &w.err.text(), "");
    w.rows.detach();
    assert!(!w.rows.is_terminal(Which::Stdout) && !view.is_tty());
    assert_eq!(view.columns(), None);
    view.write("back\n").unwrap();
    assert_eq!(w.out.text(), "back\n");
}

#[test]
fn the_rows_that_wait_are_final_once_a_screen_opened() {
    let w = usual();
    start_out(&w.rows, "c1");
    w.rows.attach(Arc::new(Screen::default()));
    w.rows.detach();
    assert!(w.rows.take("c1").is_none());
    start_out(&w.rows, "c2");
    assert!(replace(&w.rows, "c2", "R"));
}

#[test]
fn record_tells_the_observer_and_does_nothing_without_one() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let keep = seen.clone();
    let observe: Observe = Arc::new(move |row: RowInfo| keep.lock().unwrap().push(row.id));
    let w = world_with(Tty::default(), Tty::default(), &[], Some(observe));
    let row = |id| RowInfo {
        id: Some(id),
        entry: None,
        said: None,
        project: None,
        stream: Which::Stderr,
    };
    w.rows.record(row(1));
    assert_eq!(*seen.lock().unwrap(), [Some(1)]);
    usual().rows.record(row(2));
}

// A row that was taken before a screen opened is final too: the screen painted over it.
#[test]
fn a_row_taken_before_a_screen_opened_is_not_rewritten_after_it() {
    let w = usual();
    start_out(&w.rows, "c1");
    let slot = w.rows.take("c1").expect("the row");
    w.rows.attach(Arc::new(Screen::default()));
    w.rows.detach();
    assert!(!(slot.replace)("R"));
}
