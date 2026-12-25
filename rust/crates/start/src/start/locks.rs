//! **No call leaves `start` while it holds a lock of its state**: not to the full screen, a tunnel, a kind or the web
//! page, and no line is written. Each of them can come back to `start`, on the same thread too: the screen asks for the
//! item of a target, the text of a tunnel through a cluster asks whether that cluster is a target of the run. A lock
//! that is taken again by its own thread waits for itself for ever.
//!
//! What may be held: `Output::writing` while a line is made and written (a failed write is told after it), and the lock
//! of the one writer of the session record, which only that writer takes. The fixed facts of a kind (`names`,
//! `brokered`, `tunnel_way`) are no calls.
//!
//! The test: a kind, a screen and two streams that look at each of the locks from inside every call.

mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, TryLockError, Weak};
use std::time::Duration;

use ksp_base::checks::Checked;
use ksp_base::stand_ins::EchoKind;
use ksp_base::traits::{
    Boxed, CheckCtx, Checkup, CloseLimit, Decided, Kind, Kinds, Names, OpenCtx, OpenFailed, Opened, RecordCtx,
    SessionFile, Tool, ValidateCtx,
};
use ksp_base::{Env, Object, js};
use ksp_kube::routes::{Cluster, ClusterOf};
use serde_json::{Value, json};

use super::output::lock;
use super::state::Run;
use super::{Host, StartOptions, start};
use crate::io::{Io, Stream};
use crate::routes::{RoutesSetup, route_masters};
use crate::screen_host::{Connect, Registered, ScreenHost};
use crate::signals::ProcessSignals;
use crate::table::ChosenName;
use crate::tunnel::TunnelState;

/// The run that is looked at, and what was held at a call.
#[derive(Default)]
struct Looks {
    run: OnceLock<Weak<Run>>,
    found: Mutex<Vec<String>>,
    calls: Mutex<Vec<&'static str>>,
}

impl Looks {
    // A call out of `start`: every lock of its state is free. `writing`: the lock of the lines too.
    fn at(&self, call: &'static str, writing: bool) {
        lock(&self.calls).push(call);
        let Some(run) = self.run.get().and_then(Weak::upgrade) else {
            return;
        };
        // Another thread (the follower of the log, a connection) may hold a lock for a moment: its hold ends, one of
        // the caller never does.
        let held = |is_held: &dyn Fn() -> bool| {
            (0..400).all(|_| {
                let held = is_held();
                if held {
                    std::thread::sleep(Duration::from_millis(5));
                }
                held
            })
        };
        macro_rules! free {
            ($($name:ident),*) => {
                $(if held(&|| matches!(run.$name.try_lock(), Err(TryLockError::WouldBlock))) {
                    lock(&self.found).push(format!("{call} under {}", stringify!($name)));
                })*
            };
        }
        free!(slots, calls, review_targets, record, kept, user_names, reviewer_keys);
        if writing && held(&|| run.out.writing_held()) {
            lock(&self.found).push(format!("{call} under writing"));
        }
    }

    fn called(&self, call: &'static str) -> bool {
        lock(&self.calls).contains(&call)
    }
}

struct Prying {
    looks: Arc<Looks>,
    down: AtomicBool,
    /// The next call of this hook for this target panics.
    boom: Mutex<Option<(&'static str, &'static str)>>,
    /// `ctx.on_refused` of each open, by the name of its target.
    refuse: Mutex<std::collections::BTreeMap<String, ksp_base::traits::Hook>>,
    /// The target whose server refuses while its session file is made.
    refused_in_files: Mutex<Option<&'static str>>,
    /// The close of a target never ends and `on_close_timeout` panics at each call.
    stubborn: AtomicBool,
    /// The private file that the open of such a target made.
    placed: Arc<Mutex<Option<String>>>,
    /// Each open takes a moment.
    slow: bool,
    /// A Ctrl-C that comes before the panic of an open.
    stop_first: Mutex<Option<ProcessSignals>>,
}

impl Prying {
    fn boom(&self, hook: &str, target: &Object) {
        let name = target.get("name").and_then(Value::as_str).unwrap_or_default();
        let mut boom = lock(&self.boom);
        if boom.is_some_and(|(at, of)| at == hook && of == name) {
            boom.take();
            drop(boom);
            panic!("made to fail in {hook}");
        }
    }
}

impl Kind for Prying {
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
    // With the field of a review, which the stand-in does not know.
    fn validate(&self, entry: &Object, place: &str, ctx: &mut ValidateCtx<'_>) -> Checked<Object> {
        let mut plain = entry.clone();
        let review = plain.shift_remove("review");
        let mut target = EchoKind.validate(&plain, place, ctx)?;
        if let Some(review) = review {
            target.insert("review".into(), review);
        }
        Ok(target)
    }
    fn brokered(&self) -> bool {
        true
    }
    fn secrets(&self, _: &Object) -> ksp_base::traits::Secrets {
        self.looks.at("kind.secrets", true);
        Default::default()
    }
    fn opening_message(&self, _: &Object, _: Option<&str>) -> String {
        self.looks.at("kind.opening_message", true);
        "echo".to_owned()
    }
    fn open<'a>(&'a self, target: &'a Object, ctx: OpenCtx<'a>) -> Boxed<'a, Result<Opened, OpenFailed>> {
        self.looks.at("kind.open", true);
        if let Some(refuse) = ctx.on_refused.clone() {
            let name = target.get("name").and_then(Value::as_str).unwrap_or_default();
            lock(&self.refuse).insert(name.to_owned(), refuse);
        }
        Box::pin(async move {
            if self.slow {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            if self.stubborn.load(Ordering::SeqCst) {
                let name = target.get("name").and_then(Value::as_str).unwrap_or_default();
                let secrets: Env = [("made-up-key-file".to_owned(), "made up".to_owned())]
                    .into_iter()
                    .collect();
                let file = ksp_base::traits::PlaceFile {
                    target: name,
                    key: "identityFile",
                    value: "made-up-key-file",
                    secrets: &secrets,
                    stop: None,
                };
                let path = ctx.files.place(file).await.expect("a private file");
                *lock(&self.placed) = Some(path);
            }
            let stop = lock(&self.stop_first).take();
            if let Some(signals) = stop {
                signals.send(crate::signals::Signal::Interrupt);
                // The stop is taken before the open fails.
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            self.boom("open", target);
            Ok(Opened {
                target: target.clone(),
                warn: Some("careful".to_owned()),
                ..Opened::default()
            })
        })
    }
    fn close_limit(&self) -> Option<CloseLimit> {
        Some(CloseLimit {
            name: "echoCloseMs",
            limit: Duration::from_secs(5),
        })
    }
    fn close<'a>(&'a self, _: &'a Opened, _: &'a Env) -> Boxed<'a, ()> {
        self.looks.at("kind.close", true);
        let stubborn = self.stubborn.load(Ordering::SeqCst);
        Box::pin(async move {
            if stubborn {
                std::future::pending::<()>().await;
            }
        })
    }
    fn on_close_timeout(&self, _: &Opened) {
        self.looks.at("kind.on_close_timeout", true);
        assert!(
            !self.stubborn.load(Ordering::SeqCst),
            "made to fail in on_close_timeout"
        );
    }
    fn record(&self, opened: &Opened, ctx: &RecordCtx<'_>) -> Object {
        self.looks.at("kind.record", true);
        EchoKind.record(opened, ctx)
    }
    fn session_files(&self, _: &[&Opened], _: &Env) -> Vec<SessionFile> {
        self.looks.at("kind.session_files", true);
        Vec::new()
    }
    fn down_message(&self, session_target: &Object, state: &str, opened: &Opened) -> String {
        self.looks.at("kind.down_message", true);
        EchoKind.down_message(session_target, state, opened)
    }
    fn back_message(&self) -> &'static str {
        self.looks.at("kind.back_message", true);
        EchoKind.back_message()
    }
    fn probe<'a>(&'a self, target: &'a Object, _: CheckCtx<'a>) -> Boxed<'a, Option<String>> {
        self.looks.at("kind.probe", true);
        let state = if self.down.load(Ordering::SeqCst) { "down" } else { "up" };
        Box::pin(async move {
            self.boom("probe", target);
            Some(state.to_owned())
        })
    }
    fn doctor<'a>(&'a self, ctx: CheckCtx<'a>) -> Boxed<'a, Checkup> {
        EchoKind.doctor(ctx)
    }
    fn decide(&self, target: &Object, input: &Value, env: &Env) -> Decided {
        EchoKind.decide(target, input, env)
    }
    fn agent_section(&self, session_target: &Object) -> String {
        self.looks.at("kind.agent_section", true);
        let refused = lock(&self.refused_in_files).take();
        if let Some(name) = refused {
            // From another thread, as a connection of the target would tell it: it shows its line at once.
            if let Some(refuse) = lock(&self.refuse).get(name).cloned() {
                std::thread::spawn(move || refuse(ksp_base::mcp_names::TOKEN_REFUSED));
                std::thread::sleep(Duration::from_millis(200));
            }
        }
        EchoKind.agent_section(session_target)
    }
}

struct Screen {
    looks: Arc<Looks>,
    panics: AtomicBool,
    /// How long the first `close` takes, the one that gives the terminal back.
    takes: Mutex<Duration>,
    /// Turns true when the work of the screen fails.
    broken: tokio::sync::watch::Sender<bool>,
    registered: Mutex<Option<Registered>>,
}

impl ScreenHost for Screen {
    fn targets(&self, _: &[ChosenName]) {
        self.looks.at("screen.targets", true);
    }
    fn register(&self, project: Registered) {
        self.looks.at("screen.register", true);
        *lock(&self.registered) = Some(project);
    }
    fn connect(&self, _: Connect) {
        self.looks.at("screen.connect", true);
    }
    fn open(&self) -> Result<(), String> {
        self.looks.at("screen.open", true);
        Ok(())
    }
    fn close(&self) {
        self.looks.at("screen.close", true);
        let takes = std::mem::take(&mut *lock(&self.takes));
        std::thread::sleep(takes);
        assert!(!self.panics.load(Ordering::SeqCst), "made to fail in close");
    }
    fn failed(&self) -> Boxed<'static, String> {
        let mut broken = self.broken.subscribe();
        Box::pin(async move {
            if broken.wait_for(|broken| *broken).await.is_err() {
                std::future::pending::<()>().await;
            }
            "internal error".to_owned()
        })
    }
}

// A text and what runs at the first write that holds it.
type Once = (&'static str, Box<dyn FnOnce() + Send>);

struct Lines {
    looks: Arc<Looks>,
    text: Mutex<String>,
    broken: AtomicBool,
    once: Mutex<Option<Once>>,
}

impl Stream for Lines {
    fn write(&self, text: &str) -> io::Result<()> {
        // A line is written under `writing`, which is what that lock is for.
        self.looks.at("stream.write", false);
        lock(&self.text).push_str(text);
        let due = {
            let mut once = lock(&self.once);
            let due = once.as_ref().is_some_and(|(wanted, _)| text.contains(wanted));
            if due { once.take() } else { None }
        };
        if let Some((_, then)) = due {
            then();
        }
        if self.broken.load(Ordering::SeqCst) {
            return Err(io::Error::from(io::ErrorKind::BrokenPipe));
        }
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
    let started = std::time::Instant::now();
    while !done() {
        assert!(started.elapsed() < Duration::from_secs(60), "waited for {what}");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// One `start` with the stand-ins, each in a folder of its own.
struct Session {
    folder: std::path::PathBuf,
    looks: Arc<Looks>,
    kind: Arc<Prying>,
    screen: Arc<Screen>,
    out: Arc<Lines>,
    err: Arc<Lines>,
    signals: ProcessSignals,
    running: tokio::task::JoinHandle<Result<i32, String>>,
    _input: std::fs::File,
}

fn said(stream: &Lines, wanted: &str) -> bool {
    lock(&stream.text).contains(wanted)
}

impl Session {
    fn at(&self, name: &str) -> String {
        format!("{}/{name}", self.folder.display())
    }

    /// Starts over the targets `names`; `boom` is what panics.
    fn begin(test: &str, names: &[&str], boom: Option<(&'static str, &'static str)>) -> Session {
        let folder = std::path::PathBuf::from(format!("/tmp/ksl-{}-{test}", tmp_names::tag()));
        std::fs::remove_dir_all(&folder).ok();
        std::fs::create_dir_all(folder.join("c")).expect("a folder");
        let folder = folder.canonicalize().expect("its real path");
        let at = |name: &str| format!("{}/{name}", folder.display());
        let targets: Vec<Value> = names
            .iter()
            .map(|name| json!({ "name": name, "allow": ["say *"], "review": { "reviewer": "r1" } }))
            .collect();
        let inventory = json!({
            "reviewers": { "r1": { "baseUrl": "https://example.com/v1", "model": "made-up", "keyEnv": "RKEY" } },
            "targets": { "echo": targets },
        });
        std::fs::write(at("c/inventory.json"), js::stringify(&inventory)).expect("written");
        let env: Env = [
            ("HOME", at("")),
            ("KSPROXY_CONFIG_DIR", at("c")),
            ("KSPROXY_STATE_DIR", at("s")),
        ]
        .into_iter()
        .map(|(name, value)| (name.to_owned(), value))
        .chain([
            ("KSPROXY_HEALTH_MS".to_owned(), "200".to_owned()),
            ("RKEY".to_owned(), "made-up-key".to_owned()),
        ])
        .collect();

        let looks = Arc::new(Looks::default());
        let kind = Arc::new(Prying {
            looks: looks.clone(),
            down: AtomicBool::new(false),
            boom: Mutex::new(boom),
            stop_first: Mutex::default(),
            refuse: Mutex::default(),
            refused_in_files: Mutex::default(),
            stubborn: AtomicBool::new(boom.is_some_and(|(at, _)| at == "on_close_timeout")),
            placed: Arc::default(),
            slow: boom.is_some_and(|(at, _)| at == "slow_close"),
        });
        let screen = Arc::new(Screen {
            looks: looks.clone(),
            broken: Default::default(),
            panics: Default::default(),
            takes: Mutex::new(Duration::from_millis(boom.map_or(0, |(at, of)| {
                if at == "slow_close" {
                    of.parse().expect("milliseconds")
                } else {
                    0
                }
            }))),
            registered: Mutex::default(),
        });
        let stream = || {
            Arc::new(Lines {
                looks: looks.clone(),
                text: Mutex::default(),
                broken: AtomicBool::new(false),
                once: Mutex::default(),
            })
        };
        let (out, err) = (stream(), stream());
        let mut io = Io::own();
        io.stdout = out.clone();
        io.stderr = err.clone();
        let signals = ProcessSignals::listen().expect("listen");
        let input = std::fs::File::open("/dev/null").expect("no input");
        let kinds = Arc::new(Kinds(vec![kind.clone()]));
        let input_fd = std::os::fd::AsRawFd::as_raw_fd(&input);
        let mut host = Host::new(kinds, io, crate::input::Input::from_fd(input_fd), signals.clone());
        host.screen = Some(screen.clone());
        host.hooks.control = Some(Ok(()));
        host.hooks.fail_calls = Some("no call socket".to_owned());
        if kind.stubborn.load(Ordering::SeqCst) {
            host.limits
                .close
                .insert("echoCloseMs".to_owned(), Duration::from_millis(50));
        }
        let made = looks.clone();
        host.hooks.made = Some(Arc::new(move |run: &Arc<Run>| {
            let _ = made.run.set(Arc::downgrade(run));
        }));
        let options = StartOptions {
            all: true,
            ..StartOptions::default()
        };
        let running = tokio::spawn(start(options, env, host));
        Session {
            folder,
            looks,
            kind,
            screen,
            out,
            err,
            signals,
            running,
            _input: input,
        }
    }

    async fn ready(&self) {
        until("the session", || said(&self.out, "Leave this running")).await;
    }

    fn reconnect(&self) -> crate::screen_host::Reconnect {
        let reconnect = lock(&self.screen.registered).as_ref().map(|r| r.reconnect.clone());
        reconnect.expect("registered")
    }

    async fn ended(self) -> Result<i32, String> {
        let code = tokio::time::timeout(Duration::from_secs(60), self.running)
            .await
            .expect("it ends")
            .expect("no panic");
        std::fs::remove_dir_all(&self.folder).ok();
        code
    }
}

// On one thread, so that a lock that is found held is held by the caller.
#[tokio::test(flavor = "current_thread")]
async fn no_call_leaves_start_under_a_lock_of_its_state() {
    let session = Session::begin("locks", &["say1"], None);
    session.ready().await;
    let (looks, kind, out, err) = (
        session.looks.clone(),
        session.kind.clone(),
        session.out.clone(),
        session.err.clone(),
    );
    let at = |name: &str| session.at(name);
    let run = looks.run.get().and_then(Weak::upgrade).expect("the run");

    // A health round that finds the route through a cluster gone: the text asks for the cluster, which asks `start`.
    let asked = looks.clone();
    let cluster: ClusterOf = Arc::new(move |_, _| {
        asked.at("cluster_of", true);
        Cluster {
            target: Object::new(),
            open: false,
            own: false,
            problem: None,
        }
    });
    let masters = Arc::new(route_masters(RoutesSetup {
        env: Env::new(),
        session_dir: at("s/session"),
        logins: None,
        routes: Vec::new(),
        cluster,
        stop: None,
        own_tunnel: false,
        start_ms: None,
    }));
    let tunnel = |state| {
        for slot in lock(&run.slots).iter_mut() {
            if let Some(item) = &mut slot.item {
                item.tunnel = Clone::clone(&state);
            }
        }
    };
    let host = format!("{}lab", ksp_base::checks::CLUSTER_HOST);
    tunnel(Some(TunnelState::through(&host, &masters)));
    until("the DOWN of the route", || said(&err, "DOWN")).await;
    tunnel(None);
    until("the UP of the route", || said(&err, " UP\n")).await;
    lock(&err.text).clear();

    // One that finds the target down, and up again.
    kind.down.store(true, Ordering::SeqCst);
    until("DOWN", || said(&err, "DOWN")).await;
    kind.down.store(false, Ordering::SeqCst);
    until("UP", || said(&err, " UP\n")).await;

    // A reconnect from the screen, of a target with a warning, a review and calls that are off.
    let reconnect = session.reconnect();
    lock(&err.text).clear();
    assert!(reconnect("say1".to_owned(), Arc::new(|_| true)).await);
    for wanted in ["REVIEW", "calls are off", "careful"] {
        assert!(said(&err, wanted), "{wanted}: {}", lock(&err.text));
    }

    // A line that cannot be written stops the run, which closes the screen.
    out.broken.store(true, Ordering::SeqCst);
    let entry = json!({ "ts": "2026-01-02T03:04:05.000Z", "event": "call", "kind": "echo", "target": "say1",
        "command": "say x", "exitCode": 0 });
    let mut log = std::fs::OpenOptions::new()
        .append(true)
        .open(at("s/logs/audit.log"))
        .expect("the log");
    io::Write::write_all(&mut log, format!("{}\n", js::stringify(&entry)).as_bytes()).expect("written");
    drop(run);
    assert_eq!(session.ended().await, Ok(0));

    for call in [
        "kind.record",
        "kind.down_message",
        "kind.back_message",
        "kind.session_files",
        "kind.secrets",
        "cluster_of",
        "screen.register",
        "screen.close",
        "stream.write",
    ] {
        assert!(looks.called(call), "{call} was not looked at");
    }
    let mut found = lock(&looks.found).clone();
    found.sort();
    found.dedup();
    assert_eq!(found, Vec::<String>::new());
}

// onFatal: a panic of an open ends the run as an error does, with everything closed.
#[tokio::test(flavor = "current_thread")]
async fn a_panic_while_a_target_opens_closes_everything_and_says_the_error() {
    let session = Session::begin("open", &["say1", "say2"], Some(("open", "say2")));
    let err = session.err.clone();
    let (looks, file) = (session.looks.clone(), session.at("s/session/session.json"));
    assert_eq!(session.ended().await, Ok(1));
    let text = lock(&err.text).clone();
    assert!(text.contains("error: internal error"), "{text}");
    assert!(!text.contains("made to fail"), "{text}");
    assert!(text.contains("CLOSED"), "{text}");
    assert!(looks.called("kind.close"), "say1 is closed");
    assert!(!std::path::Path::new(&file).exists());
}

#[tokio::test(flavor = "current_thread")]
async fn an_error_after_a_stop_is_the_reason_of_the_end() {
    let session = Session::begin("after-stop", &["say1"], Some(("open", "say1")));
    *lock(&session.kind.stop_first) = Some(session.signals.clone());
    let err = session.err.clone();
    assert_eq!(session.ended().await, Ok(1));
    let text = lock(&err.text).clone();
    assert!(
        text.contains("error: internal error") && !text.contains("Ctrl-C"),
        "{text}"
    );
}

// A second panic while the first unwinds would end the process by a signal: the case runs in a process of its own.
#[tokio::test(flavor = "current_thread")]
async fn a_close_that_panics_twice_still_ends_start_and_removes_its_files() {
    const NAME: &str = "start::locks::a_close_that_panics_twice_still_ends_start_and_removes_its_files";
    if std::env::var_os("KSP_TEST_TWICE").is_none() {
        let mut env: Env = std::env::vars().collect();
        env.insert("KSP_TEST_TWICE".into(), "1".into());
        let exe = std::env::current_exe().expect("this program");
        let ran = ksp_base::exec::command(exe.to_str().expect("UTF-8"), &env)
            .args(["--exact", NAME, "--nocapture"])
            .output()
            .expect("it runs");
        let said = String::from_utf8_lossy(&ran.stdout);
        assert!(
            ran.status.success() && said.contains("1 passed"),
            "{:?}: {said}{}",
            ran.status,
            String::from_utf8_lossy(&ran.stderr)
        );
        return;
    }
    let session = Session::begin("twice", &["say1"], Some(("on_close_timeout", "say1")));
    session.ready().await;
    let placed = lock(&session.kind.placed).clone().expect("a private file");
    assert!(std::path::Path::new(&placed).exists());
    let file = session.at("s/session/session.json");
    session.signals.send(crate::signals::Signal::Interrupt);
    assert_eq!(session.ended().await, Ok(1));
    assert!(!std::path::Path::new(&placed).exists(), "{placed}");
    assert!(!std::path::Path::new(&file).exists());
}

// failedInside: the slot does not stay `connecting`, and the error goes nowhere.
#[tokio::test(flavor = "current_thread")]
async fn a_panic_inside_a_reconnect_skips_the_target_and_the_next_reconnect_opens_it() {
    let session = Session::begin("reconnect", &["say1"], None);
    session.ready().await;
    *lock(&session.kind.boom) = Some(("open", "say1"));
    let got: Arc<Mutex<Vec<String>>> = Arc::default();
    let reply = {
        let got = got.clone();
        Arc::new(move |message: &ksp_wire::control::Message| {
            lock(&got).push(format!("{message:?}"));
            true
        })
    };
    let reconnect = session.reconnect();
    assert!(reconnect("say1".to_owned(), reply.clone()).await);
    let first = lock(&got).join("\n");
    assert!(first.contains("SKIPPED the reconnect failed inside start"), "{first}");
    let record = std::fs::read_to_string(session.at("s/session/session.json")).expect("the record");
    assert!(!record.contains("connecting"), "{record}");
    lock(&got).clear();
    assert!(reconnect("say1".to_owned(), reply).await);
    let second = lock(&got).join("\n");
    assert!(!second.contains("already") && !second.contains("SKIPPED"), "{second}");
    session.signals.send(crate::signals::Signal::Interrupt);
    assert_eq!(session.ended().await, Ok(0));
}

// A round that panics is not the last one.
#[tokio::test(flavor = "current_thread")]
async fn a_panic_in_one_health_round_leaves_the_later_rounds() {
    let session = Session::begin("health", &["say1"], None);
    session.ready().await;
    *lock(&session.kind.boom) = Some(("probe", "say1"));
    let kind = session.kind.clone();
    until("the round that panics", || lock(&kind.boom).is_none()).await;
    session.kind.down.store(true, Ordering::SeqCst);
    let err = session.err.clone();
    until("the DOWN of a later round", || said(&err, "DOWN")).await;
    session.signals.send(crate::signals::Signal::Interrupt);
    assert_eq!(session.ended().await, Ok(0));
}

// A refusal that comes while the last files of the start are written shows its DOWN line once.
#[tokio::test(flavor = "current_thread")]
async fn a_refusal_while_the_session_becomes_live_is_shown_once() {
    let session = Session::begin("twice", &["say1", "say2"], None);
    // At the summary of the table say1 is refused, so that the session file is written again; while that is made, say2.
    let kind = session.kind.clone();
    *lock(&session.err.once) = Some((
        "2 targets",
        Box::new(move || {
            let refuse = lock(&kind.refuse).get("say1").cloned();
            refuse.expect("say1 is open")(ksp_base::mcp_names::TOKEN_REFUSED);
            *lock(&kind.refused_in_files) = Some("say2");
        }),
    ));
    session.ready().await;
    let err = session.err.clone();
    until("both DOWN lines", || lock(&err.text).matches("DOWN").count() >= 2).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let text = lock(&err.text).clone();
    let downs = |name: &str| {
        text.lines()
            .filter(|line| line.contains("DOWN") && line.contains(name))
            .count()
    };
    assert_eq!((downs("say1"), downs("say2")), (1, 1), "{text}");
    session.signals.send(crate::signals::Signal::Interrupt);
    assert_eq!(session.ended().await, Ok(0));
}

#[tokio::test(flavor = "current_thread")]
async fn a_screen_whose_work_fails_ends_the_start_as_an_error_does() {
    let session = Session::begin("screen", &["say1"], None);
    session.ready().await;
    let (err, file) = (session.err.clone(), session.at("s/session/session.json"));
    session.screen.broken.send_replace(true);
    assert_eq!(session.ended().await, Ok(1));
    let text = lock(&err.text).clone();
    assert!(
        text.contains("error: internal error") && text.contains("CLOSED"),
        "{text}"
    );
    assert!(!std::path::Path::new(&file).exists());
}

// `held.clear()`: the values of the variables are gone once the targets are open, and a reconnect has its own.
#[tokio::test(flavor = "current_thread")]
async fn the_values_of_the_variables_are_forgotten_after_the_opens() {
    let session = Session::begin("held", &["say1"], None);
    session.ready().await;
    let run = session.looks.run.get().and_then(Weak::upgrade).expect("the run");
    let sources = run.sources.get().expect("the sources");
    assert!(sources.lookup("RKEY", "the reviewer r1").await.is_err());
    lock(&session.err.text).clear();
    assert!(session.reconnect()("say1".to_owned(), Arc::new(|_| true)).await);
    let text = lock(&session.err.text).clone();
    assert!(
        text.contains("reviewer r1, accepts") && !text.contains("review is off"),
        "{text}"
    );
    drop(run);
    session.signals.send(crate::signals::Signal::Interrupt);
    assert_eq!(session.ended().await, Ok(0));
}

// A refusal that comes while the session is written for the first time is in the file all the same.
#[tokio::test(flavor = "current_thread")]
async fn a_refusal_during_the_first_write_is_in_the_session_file() {
    let session = Session::begin("first", &["say1"], None);
    *lock(&session.kind.refused_in_files) = Some("say1");
    session.ready().await;
    let record = std::fs::read_to_string(session.at("s/session/session.json")).expect("the record");
    let record = js::parse(&record).expect("JSON");
    assert_eq!(record["targets"][0]["state"], "down", "{record}");
    session.signals.send(crate::signals::Signal::Interrupt);
    assert_eq!(session.ended().await, Ok(0));
}

// A screen that panics as it gives the terminal back does not keep the stop from the run.
#[tokio::test(flavor = "current_thread")]
async fn a_panic_of_the_screen_at_its_close_ends_the_session_all_the_same() {
    let session = Session::begin("close", &["say1"], None);
    session.ready().await;
    let file = session.at("s/session/session.json");
    session.screen.panics.store(true, Ordering::SeqCst);
    session.signals.send(crate::signals::Signal::Interrupt);
    let left = std::path::PathBuf::from(&file);
    until("the session file gone", || !left.exists()).await;
    assert_eq!(session.ended().await, Ok(0));
}

// A panic in the clean-up: everything is said all the same, and the exit code is 1.
#[tokio::test(flavor = "current_thread")]
async fn a_panic_in_the_clean_up_of_one_project_gives_1_after_closed() {
    let session = Session::begin("broken", &["say1"], None);
    session.ready().await;
    let run = session.looks.run.get().and_then(Weak::upgrade).expect("the run");
    run.fail_clean_up.store(true, Ordering::SeqCst);
    drop(run);
    let (err, file) = (session.err.clone(), session.at("s/session/session.json"));
    session.signals.send(crate::signals::Signal::Interrupt);
    let left = std::path::PathBuf::from(&file);
    assert_eq!(session.ended().await, Ok(1));
    let text = lock(&err.text).clone();
    assert!(text.contains("CLOSED"), "{text}");
    assert!(!left.exists());
}

// The page passes the word of a stop on before it goes, also when the stop is still being told while the clean-up runs:
// here the screen takes long to give the terminal back, and the open of a target notices the stop meanwhile. Once with a
// close that ends while the clean-up runs, once with one that outlasts it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_page_has_its_time_after_a_stop_that_is_told_while_the_clean_up_runs() {
    for (test, close) in [("slow-close", "60"), ("slower-close", "900")] {
        let session = Session::begin(
            test,
            &["say1", "say2", "say3", "say4", "say5", "say6"],
            Some(("slow_close", close)),
        );
        let looks = session.looks.clone();
        until("the run", || looks.run.get().is_some()).await;
        let run = looks.run.get().and_then(Weak::upgrade).expect("the run");
        let told: Arc<OnceLock<std::time::Instant>> = Arc::default();
        let heard = told.clone();
        let _ = run.page.set(Arc::new(move |line: &Value| {
            if line.get("stopping") == Some(&Value::Bool(true)) {
                let _ = heard.set(std::time::Instant::now());
            }
        }));
        until("an open", || looks.called("kind.open")).await;
        // On a thread of its own: a signal would be taken on a thread that the opens need.
        let stopping = std::thread::spawn(move || run.request_stop(Some("Ctrl-C"), false));
        session.ended().await.expect("an end");
        stopping.join().expect("no panic");
        let told = told.get().expect("the page is told before start ends");
        assert!(told.elapsed() >= super::page::LAST_WORD, "{test}: {:?}", told.elapsed());
    }
}

// A lookup that saw a stop gives its answer only once the stop is complete: the open that asked reads the stop value of
// the run, which another thread may still be on its way to send, here while the screen gives the terminal back.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_lookup_that_saw_a_stop_waits_until_the_stop_is_complete() {
    let session = Session::begin("half-stop", &["say1"], Some(("slow_close", "300")));
    session.ready().await;
    let run = session.looks.run.get().and_then(Weak::upgrade).expect("the run");
    let stopping = {
        let run = run.clone();
        std::thread::spawn(move || run.request_stop(Some("Ctrl-C"), false))
    };
    until("the stop to begin", || run.is_stopping()).await;
    super::opens::heard(&Arc::downgrade(&run), ()).await;
    assert!(*run.stopped().borrow(), "the value that an open reads");
    stopping.join().expect("no panic");
    drop(run);
    session.ended().await.expect("an end");
}
