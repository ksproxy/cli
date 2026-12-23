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
        macro_rules! free {
            ($($name:ident),*) => {
                $(if matches!(run.$name.try_lock(), Err(TryLockError::WouldBlock)) {
                    lock(&self.found).push(format!("{call} under {}", stringify!($name)));
                })*
            };
        }
        free!(slots, calls, review_targets, record, kept, user_names, reviewer_keys);
        if writing && run.out.writing_held() {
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
    fn open<'a>(&'a self, target: &'a Object, _: OpenCtx<'a>) -> Boxed<'a, Result<Opened, OpenFailed>> {
        self.looks.at("kind.open", true);
        Box::pin(async move {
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
        Box::pin(async {})
    }
    fn on_close_timeout(&self, _: &Opened) {
        self.looks.at("kind.on_close_timeout", true);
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
    fn probe<'a>(&'a self, _: &'a Object, _: CheckCtx<'a>) -> Boxed<'a, Option<String>> {
        self.looks.at("kind.probe", true);
        let state = if self.down.load(Ordering::SeqCst) { "down" } else { "up" };
        Box::pin(async move { Some(state.to_owned()) })
    }
    fn doctor<'a>(&'a self, ctx: CheckCtx<'a>) -> Boxed<'a, Checkup> {
        EchoKind.doctor(ctx)
    }
    fn decide(&self, target: &Object, input: &Value, env: &Env) -> Decided {
        EchoKind.decide(target, input, env)
    }
    fn agent_section(&self, session_target: &Object) -> String {
        self.looks.at("kind.agent_section", true);
        EchoKind.agent_section(session_target)
    }
}

struct Screen {
    looks: Arc<Looks>,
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
    }
}

struct Lines {
    looks: Arc<Looks>,
    text: Mutex<String>,
    broken: AtomicBool,
}

impl Stream for Lines {
    fn write(&self, text: &str) -> io::Result<()> {
        // A line is written under `writing`, which is what that lock is for.
        self.looks.at("stream.write", false);
        lock(&self.text).push_str(text);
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

// On one thread, so that a lock that is found held is held by the caller.
#[tokio::test(flavor = "current_thread")]
async fn no_call_leaves_start_under_a_lock_of_its_state() {
    let folder = std::path::PathBuf::from(format!("/tmp/ksl-{}", std::process::id()));
    std::fs::remove_dir_all(&folder).ok();
    std::fs::create_dir_all(folder.join("c")).expect("a folder");
    let folder = folder.canonicalize().expect("its real path");
    let at = |name: &str| format!("{}/{name}", folder.display());
    let inventory = json!({
        "reviewers": { "r1": { "baseUrl": "https://example.com/v1", "model": "made-up" } },
        "targets": { "echo": [{ "name": "say1", "allow": ["say *"], "review": { "reviewer": "r1" } }] },
    });
    std::fs::write(at("c/inventory.json"), js::stringify(&inventory)).expect("written");
    let env: Env = [
        ("HOME", at("")),
        ("KSPROXY_CONFIG_DIR", at("c")),
        ("KSPROXY_STATE_DIR", at("s")),
    ]
    .into_iter()
    .map(|(name, value)| (name.to_owned(), value))
    .chain([("KSPROXY_HEALTH_MS".to_owned(), "200".to_owned())])
    .collect();

    let looks = Arc::new(Looks::default());
    let kind = Arc::new(Prying {
        looks: looks.clone(),
        down: AtomicBool::new(false),
    });
    let screen = Arc::new(Screen {
        looks: looks.clone(),
        registered: Mutex::default(),
    });
    let stream = || {
        Arc::new(Lines {
            looks: looks.clone(),
            text: Mutex::default(),
            broken: AtomicBool::new(false),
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
    let made = looks.clone();
    host.hooks.made = Some(Arc::new(move |run: &Arc<Run>| {
        let _ = made.run.set(Arc::downgrade(run));
    }));
    let options = StartOptions {
        all: true,
        ..StartOptions::default()
    };
    let running = tokio::spawn(start(options, env, host));
    let said = |stream: &Lines, wanted: &str| lock(&stream.text).contains(wanted);
    until("the session", || said(&out, "Leave this running")).await;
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
    until("the UP of the route", || said(&err, " UP ")).await;
    lock(&err.text).clear();

    // One that finds the target down, and up again.
    kind.down.store(true, Ordering::SeqCst);
    until("DOWN", || said(&err, "DOWN")).await;
    kind.down.store(false, Ordering::SeqCst);
    until("UP", || said(&err, " UP ")).await;

    // A reconnect from the screen, of a target with a warning, a review and calls that are off.
    let reconnect = lock(&screen.registered).as_ref().map(|r| r.reconnect.clone());
    let reconnect = reconnect.expect("registered");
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
    let code = tokio::time::timeout(Duration::from_secs(60), running)
        .await
        .expect("it ends")
        .expect("no panic");
    assert_eq!(code, Ok(0));
    std::fs::remove_dir_all(&folder).ok();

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
