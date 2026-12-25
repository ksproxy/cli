//! test/command-ping.test.js, the cases of the timer: a kind with `probeEvery` is asked on a timer of its own, one
//! check of a target at a time, and the timer and the probe that runs end with their entry, at a reconnect and at a
//! stop. The kind is a stand-in whose ping the test steers; a hung one is a real program.

mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ksp_base::checks::Checked;
use ksp_base::exec;
use ksp_base::stand_ins::EchoKind;
use ksp_base::traits::{
    Boxed, CheckCtx, Checkup, Decided, Kind, Kinds, Names, OpenCtx, OpenFailed, Opened, ProbeEvery, RecordCtx, Tool,
    ValidateCtx,
};
use ksp_base::{Env, Object, js};
use serde_json::{Value, json};

use super::output::lock;
use super::{Host, StartOptions, start};
use crate::io::{Io, Stream};
use crate::signals::{ProcessSignals, Signal};

/// What the next ping of a target does.
#[derive(Clone, Default)]
enum Ping {
    #[default]
    Up,
    Down(&'static str),
    /// Answers "up" after this many milliseconds.
    Slow(u64),
    /// Starts a program that does not end, as a ping of a command that hangs.
    Hang,
}

#[derive(Default)]
struct Told {
    next: Ping,
    asked: usize,
    running: usize,
    most: usize,
    states: usize,
}

#[derive(Default)]
struct Board {
    targets: Mutex<HashMap<String, Told>>,
    /// The file that a hung ping writes its pid into.
    pids: String,
}

impl Board {
    fn with<T>(&self, name: &str, work: impl FnOnce(&mut Told) -> T) -> T {
        work(lock(&self.targets).entry(name.to_owned()).or_default())
    }

    fn set(&self, name: &str, ping: Ping) {
        self.with(name, |told| told.next = ping);
    }

    fn asked(&self, name: &str) -> usize {
        self.with(name, |told| told.asked)
    }

    fn hung(&self) -> Vec<i32> {
        let text = std::fs::read_to_string(&self.pids).unwrap_or_default();
        text.lines().filter_map(|line| line.parse().ok()).collect()
    }
}

// Counts the ping as ended also when its future is dropped.
struct Running<'a>(&'a Board, String);

impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.0.with(&self.1, |told| told.running -= 1);
    }
}

// The echo kind with a ping: `every` of a target is its interval in seconds, "never", or nothing for the round.
struct Pinger(Arc<Board>);

fn name_of(target: &Object) -> String {
    target
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

impl Kind for Pinger {
    fn names(&self) -> &'static Names {
        EchoKind.names()
    }
    fn tool(&self) -> &'static Tool {
        EchoKind.tool()
    }
    fn definition(&self) -> Value {
        EchoKind.definition()
    }
    fn tool_bullet(&self) -> &'static str {
        EchoKind.tool_bullet()
    }
    fn sample(&self) -> Vec<Object> {
        EchoKind.sample()
    }
    fn validate(&self, entry: &Object, place: &str, ctx: &mut ValidateCtx<'_>) -> Checked<Object> {
        let mut plain = entry.clone();
        plain.shift_remove("every");
        let mut target = EchoKind.validate(&plain, place, ctx)?;
        if let Some(every) = entry.get("every") {
            target.insert("every".into(), every.clone());
        }
        Ok(target)
    }
    fn opening_message(&self, _: &Object, _: Option<&str>) -> String {
        "echo".to_owned()
    }
    fn open<'a>(&'a self, target: &'a Object, _: OpenCtx<'a>) -> Boxed<'a, Result<Opened, OpenFailed>> {
        Box::pin(async move {
            Ok(Opened {
                target: target.clone(),
                ..Opened::default()
            })
        })
    }
    fn record(&self, opened: &Opened, ctx: &RecordCtx<'_>) -> Object {
        EchoKind.record(opened, ctx)
    }
    fn state<'a>(&'a self, record: &'a Object, _: &'a Env) -> Boxed<'a, String> {
        self.0.with(&name_of(record), |told| told.states += 1);
        Box::pin(async { "up".to_owned() })
    }
    fn down_message(&self, _: &Object, state: &str, _: &Opened) -> String {
        state.to_owned()
    }
    fn back_message(&self) -> &'static str {
        "echo is back"
    }
    fn up_message(&self, _: &Opened) -> Option<String> {
        Some("the ping passed".to_owned())
    }
    fn probe_every(&self, opened: &Opened) -> ProbeEvery {
        match opened.target.get("every") {
            None => ProbeEvery::Round,
            Some(every) => every.as_u64().map_or(ProbeEvery::Never, ProbeEvery::Seconds),
        }
    }
    fn probe<'a>(&'a self, target: &'a Object, ctx: CheckCtx<'a>) -> Boxed<'a, Option<String>> {
        let name = name_of(target);
        Box::pin(async move {
            let next = self.0.with(&name, |told| {
                told.asked += 1;
                told.running += 1;
                told.most = told.most.max(told.running);
                told.next.clone()
            });
            let _running = Running(&self.0, name);
            match next {
                Ping::Up => Some("up".to_owned()),
                Ping::Down(why) => Some(why.to_owned()),
                Ping::Slow(ms) => {
                    tokio::time::sleep(Duration::from_millis(ms)).await;
                    Some("up".to_owned())
                }
                Ping::Hang => {
                    let script = format!("echo $$ >> '{}'; exec sleep 300", self.0.pids);
                    let mut options = exec::Options::new(ctx.env);
                    options.timeout = Duration::from_secs(300);
                    options.stop = Some(ctx.stop);
                    exec::run("/bin/sh", &["-c", &script], options).await;
                    Some("the ping was ended".to_owned())
                }
            }
        })
    }
    fn doctor<'a>(&'a self, ctx: CheckCtx<'a>) -> Boxed<'a, Checkup> {
        EchoKind.doctor(ctx)
    }
    fn decide(&self, target: &Object, input: &Value, env: &Env) -> Decided {
        EchoKind.decide(target, input, env)
    }
    fn agent_section(&self, record: &Object) -> String {
        EchoKind.agent_section(record)
    }
}

#[derive(Default)]
struct Kept(Mutex<String>);

impl Stream for Kept {
    fn write(&self, text: &str) -> std::io::Result<()> {
        lock(&self.0).push_str(text);
        Ok(())
    }
    fn is_tty(&self) -> bool {
        false
    }
    fn columns(&self) -> Option<u64> {
        None
    }
    fn rows(&self) -> Option<u64> {
        None
    }
    fn device(&self) -> Option<u64> {
        None
    }
}

async fn until(what: &str, done: impl Fn() -> bool) {
    let started = Instant::now();
    while !done() {
        assert!(started.elapsed() < Duration::from_secs(60), "waited for {what}");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

async fn wait(ms: u64) {
    tokio::time::sleep(Duration::from_millis(ms)).await;
}

fn alive(pid: i32) -> bool {
    // SAFETY: signal 0 only asks whether the process is there.
    unsafe { libc::kill(pid, 0) == 0 }
}

struct Session {
    folder: PathBuf,
    board: Arc<Board>,
    out: Arc<Kept>,
    signals: ProcessSignals,
    socket: String,
    running: tokio::task::JoinHandle<Result<i32, String>>,
    _input: std::fs::File,
}

impl Session {
    /// A start of these targets, with a health round every `health` ms and a ping second of `second`.
    async fn begin(test: &str, targets: Value, board: Board, health: u64, second: Duration) -> Session {
        let kinds = |board| Kinds(vec![Arc::new(Pinger(board))]);
        Session::of(test, json!({ "echo": targets }), board, health, second, kinds).await
    }

    async fn of(
        test: &str,
        targets: Value,
        board: Board,
        health: u64,
        second: Duration,
        kinds: impl FnOnce(Arc<Board>) -> Kinds,
    ) -> Session {
        let folder = PathBuf::from(format!("/tmp/kspr-{}-{test}", tmp_names::tag()));
        std::fs::remove_dir_all(&folder).ok();
        std::fs::create_dir_all(folder.join("c")).expect("a folder");
        let folder = folder.canonicalize().expect("its real path");
        let at = |name: &str| format!("{}/{name}", folder.display());
        let mut inventory = json!({ "targets": targets });
        if inventory["targets"].get("shop").is_some() {
            inventory["kinds"] = json!({ "shop": { "program": "/bin/sh", "label": "sh", "description": "the shop" } });
        }
        std::fs::write(at("c/inventory.json"), js::stringify(&inventory)).expect("written");
        let env: Env = [
            ("PATH", std::env::var("PATH").expect("a PATH")),
            ("HOME", at("")),
            ("KSPROXY_CONFIG_DIR", at("c")),
            ("KSPROXY_STATE_DIR", at("s")),
            ("KSPROXY_HEALTH_MS", health.to_string()),
        ]
        .into_iter()
        .map(|(name, value)| (name.to_owned(), value))
        .collect();
        let board = Arc::new(Board {
            pids: at("pids"),
            ..board
        });
        let out = Arc::new(Kept::default());
        let mut io = Io::own();
        io.stdout = out.clone();
        io.stderr = out.clone();
        let signals = ProcessSignals::listen().expect("listen");
        let input = std::fs::File::open("/dev/null").expect("no input");
        let input_fd = std::os::fd::AsRawFd::as_raw_fd(&input);
        let kinds = Arc::new(kinds(board.clone()));
        let mut host = Host::new(kinds, io, crate::input::Input::from_fd(input_fd), signals.clone());
        host.limits.ping_second = second;
        let options = StartOptions {
            all: true,
            verbose: true,
            ..StartOptions::default()
        };
        let running = tokio::spawn(start(options, env, host));
        let session = Session {
            socket: at("s/s/ctl-sock"),
            folder,
            board,
            out,
            signals,
            running,
            _input: input,
        };
        until("the session", || session.text().contains("Leave this running")).await;
        until("the control socket", || std::path::Path::new(&session.socket).exists()).await;
        session
    }

    fn text(&self) -> String {
        lock(&self.out.0).clone()
    }

    /// The lines of a target that hold this word.
    fn lines(&self, name: &str, word: &str) -> Vec<String> {
        let found = |line: &&str| line.contains(&format!(" {name} ")) && line.contains(&format!(" {word}"));
        self.text().lines().filter(found).map(str::to_owned).collect()
    }

    async fn reconnect(&self, name: &str) {
        let ended = ksp_wire::control::ask_control(&self.socket, name, |_| true).await;
        assert!(matches!(ended, ksp_wire::control::Asked::End(true)), "{name}");
    }

    /// Stops the run and gives the time that took.
    async fn stop(&mut self) -> Duration {
        let started = Instant::now();
        self.signals.send(Signal::Interrupt);
        let code = tokio::time::timeout(Duration::from_secs(60), &mut self.running)
            .await
            .expect("it ends")
            .expect("no panic");
        assert_eq!(code, Ok(0));
        started.elapsed()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        for pid in self.board.hung() {
            // SAFETY: a program that this test started.
            unsafe { libc::kill(pid, libc::SIGKILL) };
        }
        std::fs::remove_dir_all(&self.folder).ok();
    }
}

fn target(name: &str, every: Value) -> Value {
    let mut target = json!({ "name": name, "allow": ["say *"] });
    if !every.is_null() {
        target["every"] = every;
    }
    target
}

const HOUR: u64 = 3_600_000;

#[tokio::test]
async fn a_ping_on_its_timer_says_down_once_then_up_once() {
    let targets = json!([target("shop", 1.into())]);
    let mut session = Session::begin("down-up", targets, Board::default(), HOUR, Duration::from_millis(20)).await;
    let board = session.board.clone();
    until("two pings", || board.asked("shop") >= 2).await;
    board.set("shop", Ping::Down("refused here"));
    until("DOWN", || !session.lines("shop", "DOWN").is_empty()).await;
    let asked = board.asked("shop");
    until("more pings", || board.asked("shop") >= asked + 3).await;
    board.set("shop", Ping::Up);
    until("UP", || session.text().contains("the ping passed")).await;
    let asked = board.asked("shop");
    until("more pings", || board.asked("shop") >= asked + 3).await;
    assert_eq!(session.lines("shop", "DOWN").len(), 1, "{}", session.text());
    assert_eq!(session.text().matches("the ping passed").count(), 1);
    assert!(!session.text().contains("echo is back"));
    session.stop().await;
}

#[tokio::test]
async fn a_ping_is_asked_at_its_own_time_one_at_a_time_and_holds_up_no_other_target() {
    let board = Board::default();
    board.set("hung", Ping::Hang);
    board.set("slow", Ping::Slow(100));
    let targets = json!([
        target("hung", 1.into()),
        target("slow", 1.into()),
        target("fast", 1.into()),
        target("round", Value::Null),
        target("none", "never".into()),
    ]);
    let mut session = Session::begin("own-time", targets, board, 1000, Duration::from_millis(20)).await;
    let board = session.board.clone();
    // The round, of a second, and the other timers go on while one ping hangs.
    until("two rounds", || board.asked("round") >= 2).await;
    until("slow pings", || board.asked("slow") >= 3).await;
    assert_eq!(board.asked("hung"), 1);
    assert_eq!(board.with("slow", |told| told.most), 1, "never side by side");
    assert!(board.asked("fast") > 3 * board.asked("round"), "not asked at the round");
    // A kind with probeEvery that gives none has nothing to probe: its state is asked, as of a kind without a probe.
    assert_eq!(board.asked("none"), 0);
    session.stop().await;
}

#[tokio::test]
async fn a_stop_ends_the_ping_that_runs_and_its_program() {
    let board = Board::default();
    board.set("shop", Ping::Hang);
    let targets = json!([target("shop", 1.into())]);
    let mut session = Session::begin("stop", targets, board, HOUR, Duration::from_millis(20)).await;
    let board = session.board.clone();
    until("a hung ping", || !board.hung().is_empty()).await;
    let took = session.stop().await;
    assert!(took < Duration::from_secs(5), "{took:?}");
    let pids = board.hung();
    assert_eq!(pids.len(), 1, "one ping at a time");
    assert!(!alive(pids[0]), "the program of the ping is gone");
    assert_eq!(board.with("shop", |told| told.running), 0);
    let asked = board.asked("shop");
    wait(200).await;
    assert_eq!(board.asked("shop"), asked, "no timer is left");
    assert!(session.lines("shop", "DOWN").is_empty(), "{}", session.text());
}

#[tokio::test]
async fn a_reconnect_ends_the_ping_of_the_old_entry_and_one_timer_goes_on() {
    let board = Board::default();
    board.set("shop", Ping::Hang);
    let targets = json!([target("shop", 1.into())]);
    let mut session = Session::begin("reconnect", targets, board, HOUR, Duration::from_millis(100)).await;
    let board = session.board.clone();
    until("a hung ping", || !board.hung().is_empty()).await;
    let first = board.hung()[0];
    board.set("shop", Ping::Up);
    let started = Instant::now();
    session.reconnect("shop").await;
    assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
    until("the old program to end", || !alive(first)).await;
    session.reconnect("shop").await;
    session.reconnect("shop").await;
    until("the old pings to end", || board.with("shop", |told| told.running) == 0).await;
    let began = Instant::now();
    let before = board.asked("shop");
    wait(1000).await;
    until("a ping", || board.asked("shop") > before).await;
    // One for each 100 ms that went by, which on a busy machine is more than the second asked for.
    let count = board.asked("shop") - before;
    let most = began.elapsed().as_millis() / 100 + 1;
    assert!(
        u128::try_from(count).expect("a count") <= most,
        "one timer, not four: {count}, at most {most}"
    );
    assert_eq!(board.with("shop", |told| told.most), 1);
    // The result of the ping that was ended is of the old entry: it says nothing.
    assert!(session.lines("shop", "DOWN").is_empty(), "{}", session.text());
    session.stop().await;
    let asked = board.asked("shop");
    wait(300).await;
    assert_eq!(board.asked("shop"), asked, "no timer is left");
}

#[tokio::test]
async fn a_stop_soon_after_a_reconnect_with_a_hung_ping_is_quick_and_leaves_none() {
    let board = Board::default();
    board.set("shop", Ping::Hang);
    let targets = json!([target("shop", 1.into())]);
    let mut session = Session::begin("reconnect-stop", targets, board, HOUR, Duration::from_millis(20)).await;
    let board = session.board.clone();
    until("a hung ping", || !board.hung().is_empty()).await;
    session.reconnect("shop").await;
    until("the ping of the new entry", || board.hung().len() >= 2).await;
    let took = session.stop().await;
    assert!(took < Duration::from_secs(5), "{took:?}");
    assert!(board.hung().iter().all(|pid| !alive(*pid)), "{:?}", board.hung());
    assert_eq!(board.with("shop", |told| told.running), 0);
}

// test/own-kinds-start.test.js. The kind of the owner is that of the key `kinds` of the inventory.
fn with_commands(board: Arc<Board>) -> Kinds {
    let all = ksp_kinds::all();
    let command = all.0.into_iter().find(|kind| kind.names().key == "command");
    Kinds(vec![Arc::new(Pinger(board)), command.expect("the command kind")])
}

#[tokio::test]
async fn the_session_file_names_the_own_kinds_of_the_selected_targets() {
    let read = |session: &Session| {
        let file = session.folder.join("s/session/session.json");
        let text = std::fs::read_to_string(file).expect("a session file");
        js::parse(&text).expect("json")
    };
    let targets =
        json!({ "echo": [target("web1", "never".into())], "shop": [{ "name": "shop-eu", "allow": ["orders list"] }] });
    let mut session = Session::of(
        "own-kinds",
        targets,
        Board::default(),
        HOUR,
        Duration::from_secs(1),
        with_commands,
    )
    .await;
    let written = read(&session);
    assert_eq!(written["targets"][1]["kind"], "shop");
    assert_eq!(
        written["kinds"],
        json!([{ "name": "shop", "label": "sh", "description": "the shop" }])
    );
    session.stop().await;

    let targets = json!({ "echo": [target("web1", "never".into())] });
    let mut session = Session::of(
        "no-own-kind",
        targets,
        Board::default(),
        HOUR,
        Duration::from_secs(1),
        with_commands,
    )
    .await;
    assert_eq!(read(&session).get("kinds"), None);
    session.stop().await;
}
