// test/terminal.test.js, the cases of test/vault-access.test.js with the real terminal, and random typing against Node
// (tests/cases/terminal.mjs).

use super::own::{Own, Reader};
use super::*;
use crate::fakes;
use crate::temp::Temp;
use crate::vault_access::{
    ASK_AGAIN, ASK_NEW_PASSPHRASE, ASK_PASSPHRASE, LOCKED, Numbers, Settings, VaultAccess, WRONG_PASSPHRASE,
};
use ksp_base::js;
use ksp_base::traits::StoreRead;
use serde_json::{Value, json};
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::sync::atomic::AtomicUsize;
use std::time::{Duration, Instant};
use tokio::sync::{Notify, mpsc};

const PROMPT: &str = "NAME for shop (hidden, Enter to skip): ";

type Events = Arc<Mutex<Vec<String>>>;

// Streams that record, in order, what happens to the terminal. "pause" is the end of the reading.
struct FakeConsole {
    events: Events,
    typed: Arc<tokio::sync::Mutex<mpsc::UnboundedReceiver<Vec<u8>>>>,
    hang_up: Notify,
    no_raw: bool,
    // Called once raw mode is off.
    given_back: Arc<Mutex<Option<Call>>>,
    // Called when a question asks for the hang-up, which is just before its prompt.
    before_prompt: Mutex<Option<Call>>,
}

struct RawOff(Events, Arc<Mutex<Option<Call>>>);

impl Drop for RawOff {
    fn drop(&mut self) {
        lock(&self.0).push("raw false".to_owned());
        if let Some(call) = lock(&self.1).clone() {
            call();
        }
    }
}

struct FakeKeys(Events, Arc<tokio::sync::Mutex<mpsc::UnboundedReceiver<Vec<u8>>>>);

impl Keys for FakeKeys {
    fn next(&mut self) -> Boxed<'_, io::Result<Cleared>> {
        Box::pin(async {
            match self.1.lock().await.recv().await {
                Some(piece) if piece == b"error" => Err(io::ErrorKind::BrokenPipe.into()),
                piece => Ok(Cleared::new(piece.unwrap_or_default())),
            }
        })
    }

    fn end(&mut self) -> Vec<Cleared> {
        lock(&self.0).push("pause".to_owned());
        let mut typed = self.1.try_lock().expect("one reader");
        std::iter::from_fn(|| typed.try_recv().ok()).map(Cleared::new).collect()
    }
}

impl Console for FakeConsole {
    fn is_terminal(&self) -> bool {
        true
    }
    fn raw(&self) -> io::Result<Box<dyn Any + Send>> {
        lock(&self.events).push("raw true".to_owned());
        if self.no_raw {
            return Err(io::ErrorKind::NotConnected.into());
        }
        Ok(Box::new(RawOff(self.events.clone(), self.given_back.clone())))
    }
    fn keys(&self) -> io::Result<Box<dyn Keys>> {
        lock(&self.events).push("resume".to_owned());
        Ok(Box::new(FakeKeys(self.events.clone(), self.typed.clone())))
    }
    fn write(&self, text: &str) {
        lock(&self.events).push(if text == "\n" {
            "new line".to_owned()
        } else {
            format!("write {text}")
        });
    }
    fn interrupt(&self) {
        lock(&self.events).push("SIGINT".to_owned());
    }
    fn hung_up(&self) -> Boxed<'_, ()> {
        let call = lock(&self.before_prompt).clone();
        if let Some(call) = call {
            call();
        }
        Box::pin(self.hang_up.notified())
    }
}

struct Fake {
    console: Arc<FakeConsole>,
    terminal: Arc<Terminal>,
    typed: Option<mpsc::UnboundedSender<Vec<u8>>>,
}

impl Fake {
    fn new() -> Self {
        Self::made(false)
    }

    fn made(no_raw: bool) -> Self {
        let (send, receive) = mpsc::unbounded_channel();
        let console = Arc::new(FakeConsole {
            events: Events::default(),
            typed: Arc::new(tokio::sync::Mutex::new(receive)),
            hang_up: Notify::new(),
            no_raw,
            given_back: Arc::default(),
            before_prompt: Mutex::default(),
        });
        Fake {
            terminal: Arc::new(Terminal::with(console.clone())),
            console,
            typed: Some(send),
        }
    }

    fn put(&self, text: impl AsRef<[u8]>) {
        self.typed.as_ref().unwrap().send(text.as_ref().to_vec()).unwrap();
    }

    fn events(&self) -> Vec<String> {
        lock(&self.console.events).clone()
    }

    fn count(&self, event: &str) -> usize {
        self.events().iter().filter(|one| *one == event).count()
    }

    // Waits until an event was seen this many times.
    async fn seen(&self, event: &str, times: usize) {
        let started = Instant::now();
        while self.count(event) < times {
            assert!(
                started.elapsed() < Duration::from_secs(30),
                "{event}: {:?}",
                self.events()
            );
            tokio::task::yield_now().await;
        }
    }
}

fn text(text: &str) -> Typed {
    Typed::Text(text.to_owned())
}

// A question on its own.
async fn ask(terminal: &Terminal, stop: Option<Stop>) -> Typed {
    terminal.exclusive(false).await.ask(PROMPT, stop).await
}

fn prompt() -> String {
    format!("write {PROMPT}")
}

const WRONG: &str = "write wrong passphrase\n";

// `ctrl_c_cancels` with a result.
async fn in_scope<T: Send>(
    terminal: &Terminal,
    stop: Option<Stop>,
    before: Option<Call>,
    work: impl Future<Output = T> + Send,
) -> T {
    let mut got = None;
    let work = Box::pin(async { got = Some(work.await) });
    terminal.ctrl_c_cancels(stop, before, work).await;
    got.unwrap()
}

#[tokio::test]
async fn random_typing_is_read_as_in_node() {
    let kept = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/cases/terminal.jsonl.gz").to_owned();
    // KSPROXY_TERMINAL_CASES: a larger file of the same script, which is not kept.
    let file = File::open(std::env::var("KSPROXY_TERMINAL_CASES").unwrap_or(kept)).unwrap();
    let as_json = |answer: &Typed| match answer {
        Typed::Text(text) => json!({"value": text}),
        Typed::TooLong => json!({"value": "", "tooLong": true}),
        Typed::Cancelled => json!({"cancelled": true}),
    };
    let mut counts = [0; 2];
    for line in BufReader::new(flate2::read::GzDecoder::new(file)).lines() {
        let case = js::parse(&line.unwrap()).unwrap();
        let pieces = case["typed"].as_array().unwrap().iter();
        let pieces: Vec<Vec<u8>> = pieces.map(|piece| js::base64_decode(piece.as_str().unwrap())).collect();
        if case["t"] == "one" {
            counts[0] += 1;
            let mut typing = Typing::new(usize::try_from(case["maxBytes"].as_u64().unwrap()).unwrap());
            let end = pieces.iter().find_map(|piece| typing.take(piece));
            let got = match end {
                Some(End::Enter) if typing.over => Typed::TooLong,
                Some(End::Enter) => Typed::Text(typing.text.clone()),
                _ => Typed::Cancelled,
            };
            assert_eq!(as_json(&got), case["got"], "{case}");
            assert_eq!(case["interrupts"], u32::from(end == Some(End::CtrlC)), "{case}");
            continue;
        }
        counts[1] += 1;
        let mut fake = Fake::new();
        for piece in pieces {
            fake.put(piece);
        }
        fake.typed = None;
        let mut turn = fake.terminal.exclusive(true).await;
        let mut answers = Vec::new();
        for _ in 0..case["questions"].as_u64().unwrap() {
            answers.push(as_json(&turn.ask("", None).await));
        }
        drop(turn);
        assert_eq!(Value::from(answers), case["answers"], "{case}");
        assert_eq!(case["interrupts"], fake.count("SIGINT"), "{case}");
    }
    assert!(counts[0] >= 4000 && counts[1] >= 1500, "{counts:?}");
}

#[tokio::test]
async fn a_question_shows_nothing_and_gives_the_terminal_back() {
    let fake = Fake::new();
    assert!(fake.terminal.can_ask());
    fake.put("s3c\u{1b}[A");
    fake.put("ret\r");
    assert_eq!(ask(&fake.terminal, None).await, text("s3cret"));
    let around = |inside: &[&str]| -> Vec<String> {
        let prompt = prompt();
        let start = ["raw true", "resume", &prompt, "pause", "raw false", "new line"];
        [&start[..], inside]
            .concat()
            .iter()
            .map(|one| (*one).to_owned())
            .collect()
    };
    assert_eq!(fake.events(), around(&[]));
    // A Ctrl-C tells the process once raw mode is off.
    lock(&fake.console.events).clear();
    fake.put("ab\u{3}rest");
    assert_eq!(ask(&fake.terminal, None).await, Typed::Cancelled);
    assert_eq!(fake.events(), around(&["SIGINT"]));
    fake.terminal.note("remembered NAME");
    assert_eq!(fake.events().last().unwrap(), "write remembered NAME\n");
}

// A value of more than 64 KiB is none, and says so.
#[tokio::test]
async fn a_value_that_is_too_long() {
    let fake = Fake::new();
    for (length, want) in [
        (MAX_TYPED_BYTES, text(&"x".repeat(MAX_TYPED_BYTES))),
        (MAX_TYPED_BYTES + 1, Typed::TooLong),
    ] {
        fake.put(format!("{}\r", "x".repeat(length)));
        assert_eq!(ask(&fake.terminal, None).await, want);
    }
}

// The end of input, a failing input, SIGTERM or SIGHUP, the stop of the question, that of the terminal, and a drop.
#[tokio::test]
async fn what_cancels_a_question_quietly() {
    for how in ["end", "error", "signal", "stop", "terminal", "drop"] {
        for hidden in [false, true] {
            let mut fake = Fake::new();
            fake.put("half");
            let shown = prompt();
            let (send, stop) = watch::channel(false);
            let terminal = fake.terminal.clone();
            let mut turn = terminal.exclusive(hidden).await;
            let mut asking = turn.ask(PROMPT, Some(stop));
            tokio::select! {
                got = &mut asking => panic!("{how}: {got:?}"),
                () = fake.seen(&shown, 1) => {}
            }
            match how {
                "end" => fake.typed = None,
                "error" => fake.put("error"),
                "signal" => fake.console.hang_up.notify_one(),
                "stop" => {
                    send.send_replace(true);
                }
                "terminal" => fake.terminal.stop(),
                _ => {}
            }
            if how == "drop" {
                drop(asking);
            } else {
                assert_eq!(asking.await, Typed::Cancelled, "{how}");
            }
            drop(turn);
            let mut ends = ["pause", "raw false", "new line"];
            // `stop` ends the line itself, before the question has given raw mode back.
            if hidden || how == "terminal" {
                ends.rotate_right(1);
            }
            let events = fake.events();
            assert_eq!(events[3..6], ends, "{how}");
            assert!(events[6..].is_empty(), "{how}: no SIGINT");
            assert_eq!(fake.terminal.stopped(), how == "terminal");
        }
    }
}

#[tokio::test]
async fn a_stop_from_before_asks_nothing() {
    let fake = Fake::new();
    let (_send, stop) = watch::channel(true);
    for hidden in [false, true] {
        let mut turn = fake.terminal.exclusive(hidden).await;
        assert_eq!(turn.ask(PROMPT, Some(stop.clone())).await, Typed::Cancelled);
        assert!(!turn.ended(), "the stop of one question is not that of the turn");
        drop(turn);
        let asks = async {
            let mut turn = fake.terminal.exclusive(hidden).await;
            (turn.ask(PROMPT, None).await, turn.ended())
        };
        let got = in_scope(&fake.terminal, Some(stop.clone()), None, asks).await;
        assert_eq!(got, (Typed::Cancelled, true));
    }
    fake.terminal.stop();
    let mut turn = fake.terminal.exclusive(true).await;
    assert_eq!((turn.ask(PROMPT, None).await, turn.ended()), (Typed::Cancelled, true));
    turn.note("not written");
    drop(turn);
    assert!(fake.events().is_empty());
}

// An input that cannot be put into raw mode is not read: what is typed would be shown.
#[tokio::test]
async fn without_raw_mode_nothing_is_read() {
    for hidden in [false, true] {
        let fake = Fake::made(true);
        let mut turn = fake.terminal.exclusive(hidden).await;
        assert_eq!(turn.ask(PROMPT, None).await, Typed::Cancelled);
        assert_eq!(turn.ask(PROMPT, None).await, Typed::Cancelled);
        drop(turn);
        assert_eq!((fake.count("resume"), fake.count(&prompt())), (0, 0));
        assert_eq!(fake.count("raw false"), 0);
    }
}

#[tokio::test]
async fn turns_come_one_after_the_other() {
    let fake = Fake::new();
    let log = Mutex::new(Vec::new());
    let first = fake.terminal.exclusive(false).await;
    let next = |name: &'static str| {
        let (terminal, log) = (&fake.terminal, &log);
        async move {
            let _turn = terminal.exclusive(name == "b").await;
            lock(log).push(name.to_owned());
        }
    };
    let line = fake
        .terminal
        .run(Box::new(|waited| lock(&log).push(format!("line {waited}"))));
    // Each is asked for in this order, and none runs while the first turn lasts.
    let mut all: Vec<Boxed<'_, ()>> = vec![Box::pin(next("a")), Box::pin(next("b")), line];
    for one in &mut all {
        assert!(tokio::time::timeout(Duration::from_millis(5), one).await.is_err());
    }
    assert!(lock(&log).is_empty());
    drop(first);
    // Polled the other way round: the order of the calls counts.
    let (a, rest) = all.split_at_mut(1);
    let (b, line) = rest.split_at_mut(1);
    tokio::join!(&mut line[0], &mut b[0], &mut a[0]);
    assert_eq!(*lock(&log), ["a", "b", "line true"]);
    fake.terminal.run(Box::new(|waited| assert!(!waited))).await;
}

// The tries of a passphrase as the store asks them: a question, then the key is computed (its gate), then the key, or a
// note and the next try.
async fn tries(terminal: &Terminal, gates: &[Notify]) -> &'static str {
    let mut turn = terminal.exclusive(true).await;
    for gate in gates {
        let Typed::Text(answer) = turn.ask(PROMPT, None).await else {
            return "locked";
        };
        // As the store waits for its key.
        let mut computed = std::pin::pin!(gate.notified());
        while tokio::time::timeout(Duration::from_millis(1), &mut computed)
            .await
            .is_err()
        {
            if turn.ended() {
                return "stopped";
            }
        }
        if answer == "pw" {
            return "key";
        }
        turn.note("wrong passphrase");
    }
    "locked"
}

fn gates<const N: usize>() -> [Notify; N] {
    std::array::from_fn(|_| Notify::new())
}

#[tokio::test]
async fn a_block_keeps_raw_mode_to_its_end() {
    let fake = Fake::new();
    let steps = gates::<2>();
    let types = async {
        fake.seen(&prompt(), 1).await;
        fake.put("wrong\r");
        fake.seen("new line", 1).await;
        assert_eq!(
            fake.count("raw false"),
            0,
            "what is typed while the key is computed is not echoed"
        );
        // Typed between two tries: the next answer.
        fake.put("p");
        fake.put("w\r");
        steps[0].notify_one();
        fake.seen("new line", 2).await;
        // Typed after the last answer: dropped.
        fake.put("left-over\r");
        steps[1].notify_one();
    };
    let (got, ()) = tokio::join!(tries(&fake.terminal, &steps), types);
    assert_eq!(got, "key");
    let prompt = prompt();
    let block = [
        "raw true",
        "resume",
        &prompt,
        "new line",
        WRONG,
        &prompt,
        "new line",
        "pause",
        "raw false",
    ];
    assert_eq!(fake.events(), block);
    fake.put("v\r");
    assert_eq!(ask(&fake.terminal, None).await, text("v"));
}

// A Ctrl-C of a block: in a question, between two tries, and after the last answer. Outside `ctrl_c_cancels` the process
// is told once, after raw mode is off; inside it cancels only the question.
#[tokio::test]
async fn a_ctrl_c_in_a_block() {
    for scoped in [false, true] {
        for (first, then, want) in [
            ("p\u{3}", "", "locked"),
            ("wrong\r", "\u{3}", "locked"),
            ("pw\r", "x\u{3}y", "key"),
        ] {
            let fake = Fake::new();
            let steps = gates::<2>();
            let types = async {
                fake.seen(&prompt(), 1).await;
                fake.put(first);
                fake.seen("new line", 1).await;
                if !then.is_empty() {
                    fake.put(then);
                    assert_eq!(fake.count("SIGINT"), 0, "not while the block has raw mode");
                }
                steps[0].notify_one();
            };
            let asks = async {
                match scoped {
                    true => in_scope(&fake.terminal, None, None, tries(&fake.terminal, &steps)).await,
                    false => tries(&fake.terminal, &steps).await,
                }
            };
            let (got, ()) = tokio::join!(asks, types);
            assert_eq!(got, want, "{first:?} {then:?}");
            let ends: &[&str] = if scoped {
                &["pause", "raw false"]
            } else {
                &["pause", "raw false", "SIGINT"]
            };
            let events = fake.events();
            assert_eq!(events[events.len() - ends.len()..], *ends);
            assert_eq!(fake.count("SIGINT"), usize::from(!scoped));
        }
    }
}

// The stop of the terminal and that of a scope end a block while the key is computed: nothing more is read or written.
#[tokio::test]
async fn a_stop_ends_a_block() {
    for how in ["terminal", "scope"] {
        let fake = Fake::new();
        let steps = gates::<2>();
        let (send, stop) = watch::channel(false);
        let types = async {
            fake.seen(&prompt(), 1).await;
            fake.put("wrong\r");
            fake.seen("new line", 1).await;
            // A stop wins over a Ctrl-C that nobody read.
            fake.put("\u{3}");
            if how == "scope" {
                send.send_replace(true);
            } else {
                fake.terminal.stop();
            }
        };
        let asks = async {
            match how {
                "scope" => in_scope(&fake.terminal, Some(stop), None, tries(&fake.terminal, &steps)).await,
                _ => tries(&fake.terminal, &steps).await,
            }
        };
        let (got, ()) = tokio::join!(asks, types);
        assert_eq!(got, "stopped");
        let prompt = prompt();
        assert_eq!(
            fake.events(),
            ["raw true", "resume", &prompt, "new line", "pause", "raw false"]
        );
        assert_eq!(fake.terminal.stopped(), how == "terminal");
    }
}

// The stop gives the terminal back at once, also while the work goes on and still has its turn.
#[tokio::test]
async fn a_stop_does_not_wait_for_the_work() {
    for (how, asking) in [
        ("terminal", false),
        ("terminal", true),
        ("scope", false),
        ("scope", true),
    ] {
        let fake = Fake::new();
        let (send, stop) = watch::channel(false);
        let work = async {
            let mut turn = fake.terminal.exclusive(true).await;
            fake.put("wrong\r");
            assert_eq!(turn.ask(PROMPT, None).await, text("wrong"));
            let stops = async {
                fake.seen(&prompt(), 1 + usize::from(asking)).await;
                assert_eq!(fake.count("raw false"), 0);
                if how == "scope" {
                    send.send_replace(true);
                } else {
                    fake.terminal.stop();
                }
            };
            if asking {
                assert_eq!(tokio::join!(turn.ask(PROMPT, None), stops).0, Typed::Cancelled);
            } else {
                stops.await;
            }
            fake.seen("raw false", 1).await;
            assert!(turn.ended());
            assert_eq!(turn.ask(PROMPT, None).await, Typed::Cancelled);
        };
        in_scope(&fake.terminal, Some(stop), None, work).await;
        let events = fake.events();
        assert_eq!(events[events.len() - 2..], ["pause", "raw false"]);
        assert_eq!(fake.count("raw true"), 1);
    }
}

// A stop also gives the turn free, as `exclusive` of Node does: the next question is asked while the work of the
// stopped block goes on, also a block that never asked anything. That block gets nothing afterwards.
#[tokio::test]
async fn a_stop_gives_the_turn_to_the_next_one() {
    for (how, asks) in [
        ("terminal", 0),
        ("terminal", 1),
        ("terminal", 2),
        ("scope", 0),
        ("scope", 1),
        ("scope", 2),
    ] {
        let fake = Fake::new();
        let (send, stop) = watch::channel(false);
        let next_done = tokio::sync::Notify::new();
        let work = async {
            let mut turn = fake.terminal.exclusive(true).await;
            if asks > 0 {
                fake.put("wrong\r");
                assert_eq!(turn.ask(PROMPT, None).await, text("wrong"));
            }
            let stops = async {
                if asks == 2 {
                    fake.seen(&prompt(), 2).await;
                }
                if how == "scope" {
                    send.send_replace(true);
                } else {
                    fake.terminal.stop();
                }
            };
            if asks == 2 {
                assert_eq!(tokio::join!(turn.ask(PROMPT, None), stops).0, Typed::Cancelled);
            } else {
                stops.await;
            }
            // The work goes on: it ends only after the next one had its turn.
            next_done.notified().await;
            let events = fake.events().len();
            assert_eq!(turn.ask(PROMPT, None).await, Typed::Cancelled);
            turn.note("too late");
            assert!(turn.ended());
            assert_eq!(fake.events().len(), events);
        };
        let next = async {
            let mut turn = fake.terminal.exclusive(true).await;
            // The terminal was given back before the turn: raw mode of the first block is off.
            assert_eq!(fake.count("raw true"), fake.count("raw false"));
            if how == "scope" {
                fake.put("next\r");
                assert_eq!(turn.ask(PROMPT, None).await, text("next"));
            }
            drop(turn);
            next_done.notify_one();
        };
        let both = async { tokio::join!(in_scope(&fake.terminal, Some(stop), None, work), next) };
        let ran = tokio::time::timeout(Duration::from_secs(5), both).await;
        assert!(ran.is_ok(), "{how}, {asks} questions: the turn was kept");
        assert_eq!(fake.count("raw true"), fake.count("raw false"), "{how}, {asks}");
    }
}

// The next turn begins only once the terminal was given back: also at a stop, with and without a question open.
#[tokio::test]
async fn the_terminal_is_given_back_before_the_turn() {
    for how in ["end", "stop", "stop in a question"] {
        let fake = Fake::new();
        let (events, terminal) = (fake.console.events.clone(), fake.terminal.clone());
        // What the turn is at the moment at which raw mode goes off.
        let again = move || {
            let held = terminal.turn.try_lock().is_err();
            lock(&events).push(format!("given back, turn held: {held}"));
        };
        *lock(&fake.console.given_back) = Some(Arc::new(again));
        let mut turn = fake.terminal.exclusive(true).await;
        fake.put("v\r");
        assert_eq!(turn.ask(PROMPT, None).await, text("v"));
        match how {
            "end" => drop(turn),
            "stop" => {
                fake.terminal.stop();
                fake.seen("raw false", 1).await;
            }
            _ => {
                let stops = async {
                    fake.seen(&prompt(), 2).await;
                    fake.terminal.stop();
                };
                assert_eq!(tokio::join!(turn.ask(PROMPT, None), stops).0, Typed::Cancelled);
            }
        }
        assert_eq!(
            fake.count("given back, turn held: true"),
            1,
            "{how}: {:?}",
            fake.events()
        );
    }
}

// A block that a stop of its scope ended stays ended, also for a turn that the work gave on: a later question would
// take the terminal without a turn.
#[tokio::test]
async fn a_block_that_a_stop_ended_stays_ended_after_its_scope() {
    // 3: the question is dropped as the stop comes, before anything else could run.
    for asks in [0, 1, 2, 3] {
        let fake = Fake::new();
        let (send, stop) = watch::channel(false);
        let mut turn = in_scope(&fake.terminal, Some(stop), None, async {
            let mut turn = fake.terminal.exclusive(true).await;
            if asks > 0 {
                fake.put("v\r");
                assert_eq!(turn.ask(PROMPT, None).await, text("v"));
            }
            let stops = async {
                if asks == 2 {
                    fake.seen(&prompt(), 2).await;
                }
                send.send_replace(true);
            };
            if asks == 3 {
                let mut question = turn.ask(PROMPT, None);
                std::future::poll_fn(|cx| {
                    assert!(question.as_mut().poll(cx).is_pending());
                    std::task::Poll::Ready(())
                })
                .await;
                send.send_replace(true);
                drop(question);
                return turn;
            }
            if asks == 2 {
                assert_eq!(tokio::join!(turn.ask(PROMPT, None), stops).0, Typed::Cancelled);
            } else {
                stops.await;
            }
            // The next turn: the stop has been seen to.
            drop(fake.terminal.exclusive(false).await);
            turn
        })
        .await;
        let events = fake.events();
        assert!(turn.ended(), "{asks}");
        fake.put("late\r");
        assert_eq!(turn.ask(PROMPT, None).await, Typed::Cancelled, "{asks}");
        turn.note("late");
        assert_eq!(fake.events(), events, "{asks}");
    }
}

// The end of a turn frees it at once and leaves no task behind.
#[tokio::test]
async fn a_turn_that_ends_is_free_at_once_and_leaves_no_task() {
    let fake = Fake::new();
    let tasks = || tokio::runtime::Handle::current().metrics().num_alive_tasks();
    let before = tasks();
    for _ in 0..3 {
        let mut turn = fake.terminal.exclusive(true).await;
        fake.put("v\r");
        assert_eq!(turn.ask(PROMPT, None).await, text("v"));
        drop(turn);
        assert!(fake.terminal.turn.try_lock().is_ok(), "the turn is still taken");
    }
    for _ in 0..10 {
        tokio::task::yield_now().await;
    }
    assert_eq!(tasks(), before);
}

// A question of a block that is dropped leaves the block as it was: raw mode stays for the next one.
#[tokio::test]
async fn a_dropped_question_of_a_block() {
    let fake = Fake::new();
    let mut turn = fake.terminal.exclusive(true).await;
    assert!(
        tokio::time::timeout(Duration::from_millis(20), turn.ask(PROMPT, None))
            .await
            .is_err()
    );
    assert_eq!(fake.count("raw false"), 0);
    fake.put("v\r");
    assert_eq!(turn.ask(PROMPT, None).await, text("v"));
    drop(turn);
    assert_eq!((fake.count("raw true"), fake.count("raw false")), (1, 1));
}

// A stop of a scope counts only while its work runs, also for a turn that the work gave on.
#[tokio::test]
async fn the_stop_of_a_scope_after_its_work() {
    let fake = Fake::new();
    let (send, stop) = watch::channel(false);
    for hidden in [false, true] {
        send.send_replace(false);
        let mut turn = in_scope(
            &fake.terminal,
            Some(stop.clone()),
            None,
            fake.terminal.exclusive(hidden),
        )
        .await;
        send.send_replace(true);
        assert!(!turn.ended());
        fake.put("v\r");
        assert_eq!(turn.ask(PROMPT, None).await, text("v"));
        // Nor does it take the block back later.
        tokio::time::sleep(Duration::from_millis(5)).await;
        assert_eq!(fake.count("raw true") - fake.count("raw false"), usize::from(hidden));
    }
}

// A scope counts for what its work asks, while it runs: not for another question meanwhile, nor for one after it, nor
// for a task that it spawned.
#[tokio::test]
async fn a_ctrl_c_in_a_scope_cancels_only_its_question() {
    let fake = Fake::new();
    let (send, stop) = watch::channel(false);
    fake.put("half\u{3}");
    let scope = Some(stop.clone());
    assert_eq!(
        in_scope(&fake.terminal, scope, None, ask(&fake.terminal, None)).await,
        Typed::Cancelled
    );
    assert_eq!((fake.count("SIGINT"), fake.count("raw false")), (0, 1));
    fake.put("v1\r");
    let scope = Some(stop.clone());
    assert_eq!(
        in_scope(&fake.terminal, scope, None, ask(&fake.terminal, None)).await,
        text("v1")
    );
    // Another question while the work runs.
    let release = Notify::new();
    let outside = async {
        fake.put("\u{3}");
        let got = ask(&fake.terminal, None).await;
        release.notify_one();
        got
    };
    let ((), got) = tokio::join!(in_scope(&fake.terminal, None, None, release.notified()), outside);
    assert_eq!((got, fake.count("SIGINT")), (Typed::Cancelled, 1));
    // A task that the work spawned sees neither the stop of the scope nor its rule for Ctrl-C.
    let terminal = fake.terminal.clone();
    let mut spawned = None;
    let work = async { spawned = Some(tokio::spawn(async move { ask(&terminal, None).await })) };
    in_scope(&fake.terminal, Some(stop), None, work).await;
    let left = spawned.unwrap();
    send.send_replace(true);
    fake.seen(&prompt(), 4).await;
    fake.put("\u{3}");
    assert_eq!((left.await.unwrap(), fake.count("SIGINT")), (Typed::Cancelled, 2));
}

// `before_block` is called once before the first prompt of each block of the work, never for a single question.
#[tokio::test]
async fn before_a_block_takes_the_input() {
    let fake = Fake::new();
    let events = fake.console.events.clone();
    let before: Call = Arc::new(move || lock(&events).push("before".to_owned()));
    let types = async {
        for (prompt, answer) in [
            ("single: ", "s\r"),
            ("one: ", "a\r"),
            ("two: ", "b\r"),
            ("three: ", "c\r"),
        ] {
            fake.seen(&format!("write {prompt}"), 1).await;
            fake.put(answer);
        }
    };
    let asks = async {
        let terminal = &fake.terminal;
        let single = terminal.exclusive(false).await.ask("single: ", None).await;
        let mut block = terminal.exclusive(true).await;
        let both = (block.ask("one: ", None).await, block.ask("two: ", None).await);
        drop(block);
        drop(terminal.exclusive(true).await);
        let again = terminal.exclusive(true).await.ask("three: ", None).await;
        [single, both.0, both.1, again]
    };
    let (got, ()) = tokio::join!(in_scope(&fake.terminal, None, Some(before), asks), types);
    assert_eq!(got, ["s", "a", "b", "c"].map(text));
    fake.put("d\r");
    assert_eq!(fake.terminal.exclusive(true).await.ask("four: ", None).await, text("d"));
    let told: Vec<String> = fake
        .events()
        .into_iter()
        .filter(|one| one == "before" || one.starts_with("write"))
        .collect();
    let want = [
        "write single: ",
        "before",
        "write one: ",
        "write two: ",
        "before",
        "write three: ",
        "write four: ",
    ];
    assert_eq!(told, want);
}

// test/vault-access.test.js, the cases with this terminal.

async fn store(fake: &Fake, temp: &Temp) -> VaultAccess {
    let settings = Settings {
        platform: "linux",
        scrypt: Numbers { n: 1024, r: 8, p: 1 },
        ..Settings::default()
    };
    VaultAccess::with(fakes::env(temp, &[]), fake.terminal.clone(), settings).unwrap()
}

fn is_value(got: &StoreRead) -> bool {
    matches!(got, StoreRead::Value { value, .. } if value == "v1")
}

fn is_locked(got: &StoreRead) -> bool {
    matches!(got, StoreRead::Failed { error, .. } if error == LOCKED)
}

#[tokio::test]
async fn the_questions_of_the_store() {
    let temp = Temp::new();
    let fake = Fake::new();
    let clear = || lock(&fake.console.events).clear();
    // Making a store is one block.
    fake.put("pw\r");
    fake.put("pw\r");
    let vault = store(&fake, &temp).await;
    assert_eq!(vault.write("secret", "A_TOKEN", &"v1".into()).await, Ok(()));
    let (new, again) = (format!("write {ASK_NEW_PASSPHRASE}"), format!("write {ASK_AGAIN}"));
    let block = [
        "raw true",
        "resume",
        &new,
        "new line",
        &again,
        "new line",
        "pause",
        "raw false",
    ];
    assert_eq!(fake.events(), block);
    // Wrong, then right: raw mode stays on.
    clear();
    fake.put("wrong\r");
    fake.put("pw\r");
    assert!(is_value(&store(&fake, &temp).await.read("secret", "A_TOKEN").await));
    let (asks, wrong) = (format!("write {ASK_PASSPHRASE}"), format!("write {WRONG_PASSPHRASE}\n"));
    let block = [
        "raw true",
        "resume",
        &asks,
        "new line",
        &wrong,
        &asks,
        "new line",
        "pause",
        "raw false",
    ];
    assert_eq!(fake.events(), block);
    // A Ctrl-C: outside a scope it stops the process; inside, the store is locked, and is asked for again.
    clear();
    fake.put("p\u{3}");
    assert!(is_locked(&store(&fake, &temp).await.read("secret", "A_TOKEN").await));
    assert_eq!(fake.count("SIGINT"), 1);
    clear();
    let vault = store(&fake, &temp).await;
    let read = || in_scope(&fake.terminal, None, None, vault.read("secret", "A_TOKEN"));
    fake.put("wrong\r");
    fake.put("\u{3}");
    assert!(is_locked(&read().await));
    vault.forget_lock();
    fake.put("pw\r");
    assert!(is_value(&read().await));
    assert_eq!(fake.count("SIGINT"), 0);
    // The stop of a scope ends the question at once.
    clear();
    let vault = store(&fake, &temp).await;
    let (send, stop) = watch::channel(false);
    let stops = async {
        fake.seen(&asks, 1).await;
        send.send_replace(true);
    };
    let (got, ()) = tokio::join!(
        in_scope(&fake.terminal, Some(stop), None, vault.read("secret", "A_TOKEN")),
        stops
    );
    assert!(is_locked(&got));
    assert_eq!((fake.count("SIGINT"), fake.count("raw false")), (0, 1));
}

// macOS waits about 600 ms at the close of a terminal with output that nobody read, and a program started meanwhile
// keeps its pipes open as long: so what is unread is dropped before the terminal closes, also in a test that fails.
struct Quiet(OwnedFd);

impl Quiet {
    fn flush(&self) {
        // SAFETY: tcflush only drops what a terminal has queued; for one that is gone it answers -1.
        unsafe { libc::tcflush(self.0.as_raw_fd(), libc::TCIOFLUSH) };
    }
}

impl Drop for Quiet {
    fn drop(&mut self) {
        self.flush();
    }
}

#[cfg(target_os = "macos")]
#[test]
fn a_terminal_of_a_test_closes_with_nothing_unread() {
    let (screen, side, quiet) = open_terminal();
    let mut into = std::fs::File::from(side.try_clone().expect("the terminal"));
    std::io::Write::write_all(&mut into, b"never read\n").expect("written");
    let mut asked = libc::pollfd {
        fd: screen.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: poll reads and writes the one entry, and returns within its time.
    assert_eq!(
        unsafe { libc::poll(&raw mut asked, 1, 10_000) },
        1,
        "the output has come"
    );
    drop(quiet);
    asked.revents = 0;
    // SAFETY: poll reads and writes the one entry, and with a time of 0 it returns at once.
    assert_eq!(unsafe { libc::poll(&raw mut asked, 1, 0) }, 0, "output is left");
}

// The two ends of a new terminal. The third is bound with them, so that it goes first.
fn open_terminal() -> (File, OwnedFd, Quiet) {
    let (mut own, mut other) = (0, 0);
    let null = std::ptr::null_mut();
    // SAFETY: openpty writes the two descriptors, and takes null for a name, modes and a size.
    let failed = unsafe { libc::openpty(&raw mut own, &raw mut other, null, null.cast(), null.cast()) };
    assert_eq!(failed, 0, "a terminal");
    // SAFETY: both are new descriptors that nothing else owns.
    let (screen, side) = unsafe { (File::from_raw_fd(own), OwnedFd::from_raw_fd(other)) };
    let quiet = Quiet(side.try_clone().expect("the terminal"));
    (screen, side, quiet)
}

fn echoes(terminal: &OwnedFd) -> bool {
    // SAFETY: termios is a plain C struct; all zeros is a value of it, and tcgetattr writes into it.
    unsafe {
        let mut modes: libc::termios = std::mem::zeroed();
        assert_eq!(libc::tcgetattr(terminal.as_raw_fd(), &raw mut modes), 0);
        modes.c_lflag & libc::ECHO != 0
    }
}

async fn until(what: &str, check: impl Fn() -> bool) {
    let started = Instant::now();
    while !check() {
        assert!(started.elapsed() < Duration::from_secs(60), "waited for {what}");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

// The streams of the process, on a real terminal. One test: raw mode is one for the whole process.
#[tokio::test(flavor = "multi_thread")]
async fn on_a_real_terminal() {
    let (mut screen, side, _quiet) = open_terminal();
    let shown = Arc::new(Mutex::new(Vec::new()));
    let (mut reader, into) = (screen.try_clone().unwrap(), shown.clone());
    std::thread::spawn(move || {
        let mut piece = [0; 1024];
        while let Ok(length @ 1..) = reader.read(&mut piece) {
            lock(&into).extend_from_slice(&piece[..length]);
        }
    });
    let shows = |text: &str, times: usize| {
        let (shown, text) = (shown.clone(), text.to_owned());
        move || String::from_utf8_lossy(&lock(&shown)).matches(&text).count() >= times
    };
    static INTERRUPTS: AtomicUsize = AtomicUsize::new(0);
    let own = |input| Own {
        input,
        output: side.as_raw_fd(),
        interrupt: Arc::new(|| {
            INTERRUPTS.fetch_add(1, Ordering::SeqCst);
        }),
    };
    let terminal = Terminal::with(Arc::new(own(side.as_raw_fd())));
    assert!(terminal.can_ask() && echoes(&side));

    // One question; a paste that is longer than one read, and a character cut in two.
    let long = "x".repeat(6000);
    let types = async {
        until("the prompt", shows("one: ", 1)).await;
        assert!(!echoes(&side));
        for piece in long.as_bytes().chunks(500) {
            screen.write_all(piece).unwrap();
        }
        screen.write_all(b"\xc3").unwrap();
        tokio::time::sleep(Duration::from_millis(20)).await;
        screen.write_all(b"\xa9\r").unwrap();
    };
    let ask = async { terminal.exclusive(false).await.ask("one: ", None).await };
    let (got, ()) = tokio::join!(ask, types);
    assert_eq!(got, text(&format!("{long}\u{e9}")));
    assert!(echoes(&side));

    // A block: what is typed between its questions is read by the next one, what is typed after the last one is dropped,
    // with its Ctrl-C heard.
    let mut turn = terminal.exclusive(true).await;
    let (got, ()) = tokio::join!(turn.ask("two: ", None), async {
        until("the prompt", shows("two: ", 1)).await;
        screen.write_all(b"first\r").unwrap();
    });
    assert_eq!(got, text("first"));
    assert!(!echoes(&side), "raw mode stays on between two questions");
    screen.write_all(b"second\r").unwrap();
    assert_eq!(turn.ask("three: ", None).await, text("second"));
    screen.write_all(b"left\x03over\r").unwrap();
    // The terminal hands it over in its own time.
    until("the typed text", || {
        let mut waiting: libc::c_int = 0;
        // SAFETY: the ioctl writes one number.
        unsafe { libc::ioctl(side.as_raw_fd(), libc::FIONREAD, &raw mut waiting) };
        waiting == 0
    })
    .await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    drop(turn);
    assert!(echoes(&side));
    assert_eq!(INTERRUPTS.load(Ordering::SeqCst), 1);

    // Dropped in the middle, it gives the terminal back.
    let ask = async { terminal.exclusive(true).await.ask("four: ", None).await };
    tokio::select! {
        got = ask => panic!("{got:?}"),
        () = until("the prompt", shows("four: ", 1)) => {}
    }
    assert!(echoes(&side));

    // SIGTERM and SIGHUP end a question; the process goes on.
    for (times, signal) in (1..).zip([libc::SIGTERM, libc::SIGHUP]) {
        let ask = async { terminal.exclusive(false).await.ask("five: ", None).await };
        let sends = async {
            until("the prompt", shows("five: ", times)).await;
            let own = i32::try_from(std::process::id()).unwrap();
            ksp_base::session::signal(own, signal).unwrap();
        };
        let (got, ()) = tokio::join!(ask, sends);
        assert_eq!((got, echoes(&side)), (Typed::Cancelled, true));
    }

    // Nothing that was typed was ever shown.
    let all = String::from_utf8_lossy(&lock(&shown)).into_owned();
    for typed in ["xx", "first", "second", "left"] {
        assert!(!all.contains(typed), "{typed}");
    }

    after_a_panic_and_a_lost_terminal().await;

    // What is no terminal cannot ask, and is not read when it is asked all the same.
    let (pipe, _writer) = io::pipe().unwrap();
    let none = Terminal::with(Arc::new(own(pipe.as_raw_fd())));
    assert!(!none.can_ask());
    assert_eq!(none.exclusive(false).await.ask("seven: ", None).await, Typed::Cancelled);
    let of_process = Terminal::new(Arc::new(|| {}));
    // SAFETY: isatty only asks about a descriptor.
    assert_eq!(of_process.can_ask(), unsafe { libc::isatty(0) == 1 });
}

// Runs work that is asked something, and which then panics or loses its terminal, on a terminal of its own.
async fn left_behind(panics: bool) {
    let (mut screen, side, quiet) = open_terminal();
    let terminal = Arc::new(Terminal::with(Arc::new(Own {
        input: side.as_raw_fd(),
        output: side.as_raw_fd(),
        interrupt: Arc::new(|| {}),
    })));
    let asks = terminal.clone();
    let work = tokio::spawn(async move {
        let mut turn = asks.exclusive(true).await;
        let answer = turn.ask("asked: ", None).await;
        assert!(!panics, "the work fails while the block has raw mode");
        answer
    });
    // Its own thread: a read of the screen waits.
    let mut shown = [0; 64];
    let length = tokio::task::block_in_place(|| screen.read(&mut shown).unwrap());
    assert!(length > 0 && !echoes(&side));
    if panics {
        screen.write_all(b"v\r").unwrap();
        assert!(work.await.unwrap_err().is_panic());
        assert!(echoes(&side));
    } else {
        quiet.flush();
        drop(screen);
        assert_eq!(work.await.unwrap(), Typed::Cancelled);
    }
    assert!(terminal.turn.try_lock().is_ok(), "the next one may ask");
}

// Raw mode is one for the whole process, so these come after each other in `on_a_real_terminal`.
async fn after_a_panic_and_a_lost_terminal() {
    for panics in [true, false] {
        let done = tokio::time::timeout(Duration::from_secs(60), left_behind(panics)).await;
        assert!(done.is_ok(), "it waited, panics {panics}");
    }
}

// What came after the thread ended is taken too, else it would be a line of the shell.
#[test]
fn nothing_typed_is_left_for_the_shell() {
    let (mut pipe, mut writer) = io::pipe().unwrap();
    let mut reader = Reader::start(pipe.as_raw_fd()).unwrap();
    drop(reader.wake.take());
    while !reader.thread.as_ref().unwrap().is_finished() {
        std::thread::yield_now();
    }
    writer.write_all(b"typed late\r").unwrap();
    let left = reader.end();
    assert_eq!(left.iter().map(|piece| &**piece).collect::<Vec<_>>(), [b"typed late\r"]);
    // The thread is gone: what comes now is for the next reader.
    writer.write_all(b"next").unwrap();
    let mut next = [0; 4];
    pipe.read_exact(&mut next).unwrap();
    assert_eq!(&next, b"next");
}

const CHILD: &str = "KSPROXY_TEST_TERMINAL";

// The program of the test below: ksproxy with its list, which ends the process at SIGTERM unless a part claims it.
#[tokio::test]
async fn child_with_the_list_of_programs() {
    if std::env::var_os(CHILD).is_none() {
        return;
    }
    let _list = ksp_base::started::open_list(&ksp_base::Env::from_process()).unwrap();
    let got = Terminal::new(Arc::new(|| {}))
        .exclusive(true)
        .await
        .ask("asked: ", None)
        .await;
    assert_eq!(got, Typed::Cancelled);
    println!("GOT IT");
}

// A question has the signals for itself: SIGTERM cancels it, and the program goes on.
#[tokio::test(flavor = "multi_thread")]
async fn a_question_claims_the_signals() {
    let temp = Temp::new();
    let (mut screen, side, _quiet) = open_terminal();
    let mut env = ksp_base::Env::from_process();
    env.insert(CHILD.to_owned(), "1".to_owned());
    env.insert("KSPROXY_STATE_DIR".to_owned(), temp.join("state"));
    let program = std::env::current_exe().unwrap();
    let mut command = ksp_base::exec::command(program.to_str().unwrap(), &env);
    command
        .args([
            "--exact",
            "--nocapture",
            "terminal::tests::child_with_the_list_of_programs",
        ])
        .stdin(side.try_clone().unwrap())
        .stderr(side.try_clone().unwrap())
        .stdout(std::process::Stdio::piped());
    let child = ksp_base::started::spawn_alone(|| command.spawn()).unwrap();
    let mut shown = Vec::new();
    let mut piece = [0; 256];
    while !String::from_utf8_lossy(&shown).contains("asked: ") {
        let length = tokio::task::block_in_place(|| screen.read(&mut piece).unwrap());
        shown.extend_from_slice(&piece[..length]);
    }
    ksp_base::session::signal(i32::try_from(child.id()).unwrap(), libc::SIGTERM).unwrap();
    let done = tokio::task::block_in_place(|| child.wait_with_output().unwrap());
    assert!(done.status.success() && String::from_utf8_lossy(&done.stdout).contains("GOT IT"));
    assert!(echoes(&side));
}

// The end of the input, which no terminal in raw mode gives while it is there: a pipe.
#[tokio::test]
async fn the_reader_tells_the_end_of_the_input() {
    let (pipe, mut writer) = io::pipe().unwrap();
    let own = Own {
        input: pipe.as_raw_fd(),
        output: libc::STDERR_FILENO,
        interrupt: Arc::new(|| {}),
    };
    let mut keys = own.keys().unwrap();
    writer.write_all(b"typed").unwrap();
    assert_eq!(&*keys.next().await.unwrap(), b"typed");
    drop(writer);
    assert!(keys.next().await.unwrap().is_empty() && keys.next().await.unwrap().is_empty());
    assert!(keys.end().is_empty() && keys.end().is_empty());
    // A descriptor that is no input.
    let none = Own {
        input: 1_000_000,
        ..own
    };
    let mut keys = none.keys().unwrap();
    assert!(keys.next().await.is_err());
}

// The reader of `Own` beside another reader of the same terminal: who gets a key is by chance, so each case runs many
// times. No end of a reader waits for a key that another one took.
mod rounds {
    use super::*;
    use std::os::fd::RawFd;
    use std::process::Stdio;
    use std::sync::atomic::{AtomicBool, Ordering};

    const ROUNDS: usize = 200;
    /// Far longer than any step takes.
    const LIMIT: Duration = Duration::from_secs(10);

    fn keys_of(side: &OwnedFd) -> Box<dyn Keys> {
        let own = Own {
            input: side.as_raw_fd(),
            output: libc::STDERR_FILENO,
            interrupt: Arc::new(|| {}),
        };
        own.keys().expect("keys")
    }

    /// `end` of each, on a thread of its own, within the limit.
    fn end(mut readers: Vec<Box<dyn Keys>>, what: &str) {
        let (done, over) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for keys in &mut readers {
                keys.end();
            }
            drop(readers);
            done.send(()).ok();
        });
        assert!(over.recv_timeout(LIMIT).is_ok(), "{what}: the end of a reader hangs");
    }

    /// Another program that reads the same descriptor, until it is told to go.
    fn thief(fd: RawFd) -> (Arc<AtomicBool>, std::thread::JoinHandle<()>) {
        let over = Arc::new(AtomicBool::new(false));
        let told = over.clone();
        let thread = std::thread::spawn(move || {
            let mut piece = [0_u8; 64];
            while !told.load(Ordering::SeqCst) {
                let mut wait = libc::pollfd {
                    fd,
                    events: libc::POLLIN,
                    revents: 0,
                };
                // SAFETY: poll reads and writes the one entry; read writes into the piece, of the length given.
                unsafe {
                    if libc::poll(&raw mut wait, 1, 1) == 1 {
                        libc::read(fd, piece.as_mut_ptr().cast(), piece.len());
                    }
                }
            }
        });
        (over, thread)
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_terminal_that_is_not_blocking_is_never_deaf_after_another_reader_took_a_key() {
        let (mut screen, side, _quiet) = open_terminal();
        // SAFETY: fcntl with these two commands takes and gives flags only.
        unsafe {
            let flags = libc::fcntl(side.as_raw_fd(), libc::F_GETFL);
            assert_eq!(
                libc::fcntl(side.as_raw_fd(), libc::F_SETFL, flags | libc::O_NONBLOCK),
                0
            );
        }
        for round in 0..ROUNDS {
            let mut keys = keys_of(&side);
            let (over, other) = thief(side.as_raw_fd());
            screen.write_all(b"a\n").unwrap();
            tokio::time::sleep(Duration::from_millis(3)).await;
            over.store(true, Ordering::SeqCst);
            other.join().expect("the other reader");
            screen.write_all(b"b\n").unwrap();
            let got = tokio::time::timeout(LIMIT, keys.next()).await;
            let piece = got.unwrap_or_else(|_| panic!("round {round}: deaf"));
            assert!(!piece.expect("never an error").is_empty(), "round {round}");
            end(vec![keys], &format!("round {round}"));
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn two_readers_of_one_terminal_both_end() {
        let (mut screen, side, _quiet) = open_terminal();
        for round in 0..ROUNDS {
            let (mut one, mut two) = (keys_of(&side), keys_of(&side));
            screen.write_all(b"x\n").unwrap();
            let got = tokio::time::timeout(LIMIT, async {
                tokio::select! {
                    piece = one.next() => piece,
                    piece = two.next() => piece,
                }
            })
            .await;
            got.unwrap_or_else(|_| panic!("round {round}: deaf")).expect("a piece");
            end(vec![one, two], &format!("round {round}"));
        }
    }

    /// A child of a test, which goes also when the test fails.
    struct Ended(std::process::Child);

    impl Drop for Ended {
        fn drop(&mut self) {
            self.0.kill().ok();
            self.0.wait().ok();
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_reader_ends_beside_a_child_that_reads_the_terminal() {
        let (mut screen, side, _quiet) = open_terminal();
        let _child = Ended(
            ksp_base::exec::command("cat", &ksp_base::Env::from_process())
                .stdin(Stdio::from(side.try_clone().expect("the terminal")))
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .expect("cat"),
        );
        for round in 0..ROUNDS {
            let keys = keys_of(&side);
            screen.write_all(b"x\n").unwrap();
            tokio::time::sleep(Duration::from_millis(1)).await;
            end(vec![keys], &format!("round {round}"));
        }
    }
}

// `spawn_within` is what the AsyncLocalStorage of Node does: the task counts for the scope while its work runs.
#[tokio::test]
async fn a_task_that_is_spawned_within_a_scope_counts_for_it_until_its_work_ends() {
    let fake = Fake::new();
    let (send, stop) = watch::channel(false);
    fake.put("\u{3}");
    let terminal = fake.terminal.clone();
    let work = async move { spawn_within(async move { ask(&terminal, None).await }).await.unwrap() };
    let got = in_scope(&fake.terminal, Some(stop.clone()), None, work).await;
    assert_eq!((got, fake.count("SIGINT")), (Typed::Cancelled, 0));
    // A task that lives longer than the work of the scope: neither its stop nor its rule for Ctrl-C holds any more.
    let terminal = fake.terminal.clone();
    let (ask_now, asked) = tokio::sync::oneshot::channel::<()>();
    let mut spawned = None;
    let work = async {
        spawned = Some(spawn_within(async move {
            asked.await.unwrap();
            ask(&terminal, None).await
        }));
    };
    in_scope(&fake.terminal, Some(stop), None, work).await;
    send.send_replace(true);
    ask_now.send(()).unwrap();
    fake.seen(&prompt(), 2).await;
    fake.put("\u{3}");
    assert_eq!(
        (spawned.unwrap().await.unwrap(), fake.count("SIGINT")),
        (Typed::Cancelled, 1)
    );
    // Without a scope it is a plain spawn.
    let terminal = fake.terminal.clone();
    fake.put("v\r");
    let got = spawn_within(async move { ask(&terminal, None).await }).await.unwrap();
    assert_eq!(got, text("v"));
}

// What is said after `stop` comes on a line of its own, though the task of the question has not run yet: the line of an
// open prompt ends inside `stop`, as in Node, where the question ends before anything else goes on.
#[tokio::test]
async fn stop_ends_the_line_of_an_open_question_itself() {
    for hidden in [false, true] {
        let fake = Fake::new();
        let terminal = fake.terminal.clone();
        let asked = tokio::spawn(async move {
            let mut turn = terminal.exclusive(hidden).await;
            turn.ask(PROMPT, None).await
        });
        fake.seen(&prompt(), 1).await;
        assert_eq!(fake.count("new line"), 0);
        fake.terminal.stop();
        assert_eq!(fake.count("new line"), 1, "hidden {hidden}");
        // And it is not ended a second time.
        assert_eq!(asked.await.unwrap(), Typed::Cancelled);
        fake.terminal.stop();
        assert_eq!(fake.count("new line"), 1, "hidden {hidden}");
    }
}

// A stop that comes after the question has looked at it and before the prompt is written: nothing is written behind what
// the stop says, no prompt and no new line.
#[tokio::test]
async fn a_prompt_is_not_written_after_stop() {
    for hidden in [false, true] {
        let fake = Fake::new();
        let terminal = fake.terminal.clone();
        *lock(&fake.console.before_prompt) = Some(Arc::new(move || terminal.stop()));
        let mut turn = fake.terminal.exclusive(hidden).await;
        assert_eq!(turn.ask(PROMPT, None).await, Typed::Cancelled);
        drop(turn);
        assert_eq!(
            (fake.count(&prompt()), fake.count("new line")),
            (0, 0),
            "hidden {hidden}"
        );
    }
}

// The screen asks its questions itself: it reads the same scope as the terminal.
#[tokio::test]
async fn the_live_scope_gives_its_stop_and_tells_before_block_once() {
    let told = Arc::new(AtomicUsize::new(0));
    let count = told.clone();
    let before: Call = Arc::new(move || {
        count.fetch_add(1, Ordering::SeqCst);
    });
    let (send, stop) = watch::channel(false);
    assert!(cancel_scope().is_none());
    let (ask_later, asked) = tokio::sync::oneshot::channel::<()>();
    let mut later = None;
    let work = Box::pin(async {
        let scope = cancel_scope().expect("a scope");
        let own = scope.stop().expect("its stop");
        send.send_replace(true);
        assert!(*own.borrow());
        scope.tell_before_block();
        cancel_scope().expect("a scope").tell_before_block();
        spawn_within(async { cancel_scope().expect("the same scope").tell_before_block() })
            .await
            .unwrap();
        later = Some(spawn_within(async move {
            asked.await.unwrap();
            cancel_scope().is_none()
        }));
    });
    within_cancel_scope(Some(stop), Some(before), work).await;
    assert_eq!(told.load(Ordering::SeqCst), 1);
    assert!(cancel_scope().is_none());
    ask_later.send(()).unwrap();
    assert!(later.expect("a task").await.unwrap(), "the work of the scope is over");
}

// One scope: that of `ctrl_c_cancels` is read by `cancel_scope`, and that of `within_cancel_scope` ends a question of
// the terminal.
#[tokio::test]
async fn the_terminal_and_the_screen_share_one_scope() {
    let fake = Fake::new();
    let (_send, stop) = watch::channel(false);
    let work = async move {
        let scope = cancel_scope().expect("the scope of the terminal");
        // Without a before_block there is nothing to tell.
        scope.tell_before_block();
        scope.stop().is_some()
    };
    assert!(in_scope(&fake.terminal, Some(stop), None, work).await);
    fake.put("\u{3}");
    let terminal = fake.terminal.clone();
    let mut got = None;
    let work = Box::pin(async { got = Some(ask(&terminal, None).await) });
    within_cancel_scope(None, None, work).await;
    assert_eq!((got, fake.count("SIGINT")), (Some(Typed::Cancelled), 0));
}
