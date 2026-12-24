//! Whole sessions of `start` against the stand-in ssh.

#[path = "support/fake.rs"]
mod fake;
#[path = "support/session.rs"]
mod session;
mod support;

use std::sync::Arc;

use ksp_base::traits::Boxed;
use ksp_inventory::select::Item;
use ksp_start::start::StartOptions;
use ksp_start::targets::Picker;
use serde_json::{Value, json};
use session::{World, run};

fn two_servers() -> Value {
    json!({ "targets": { "ssh": [
        { "name": "web1", "host": "web1.example.com", "allow": ["uptime"], "description": "the front" },
        { "name": "web2", "host": "web2.example.com", "allow": ["uptime", "df -h"] }
    ] } })
}

fn all() -> StartOptions {
    StartOptions {
        all: true,
        ..StartOptions::default()
    }
}

fn events(log: &[Value]) -> Vec<String> {
    log.iter()
        .map(|entry| {
            let text = |key: &str| entry[key].as_str().unwrap_or_default().to_owned();
            format!("{} {}", text("event"), text("target"))
                .trim_end_matches(' ')
                .to_owned()
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_start_opens_its_targets_writes_the_session_and_closes_at_a_ctrl_c() {
    let world = World::new(&two_servers());
    let running = run(&world.env, all(), |_| {});
    running.ready().await;
    let session = world.session().expect("a session");
    assert_eq!(session["pid"], u64::from(std::process::id()));
    assert_eq!(session["targets"].as_array().map(Vec::len), Some(2));
    assert_eq!(
        session["selected"],
        json!([{ "kind": "ssh", "name": "web1" }, { "kind": "ssh", "name": "web2" }])
    );
    assert!(
        std::fs::read_to_string(world.state("session/AGENT.md"))
            .expect("the agent file")
            .contains("web2")
    );
    assert!(std::fs::metadata(world.state("session/mcp.json")).is_ok());

    let (code, out, err) = running.stop().await;
    assert_eq!(code, Ok(0), "{err}");
    assert!(out.contains("Session folder: "), "{out}");
    assert!(
        out.contains("Connect your agent (once): ksproxy mcp-template claude"),
        "{out}"
    );
    assert_eq!(
        events(&world.log()),
        [
            "target_opening web1",
            "target_up web1",
            "target_opening web2",
            "target_up web2",
            "session_start",
            "session_closing",
            "session_end"
        ]
    );
    assert!(world.session().is_none(), "the session file is gone");
    let masters = world.folder.read("ssh.log");
    assert!(masters.lines().filter(|line| line.contains("|-O|exit|")).count() >= 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_target_that_does_not_open_is_skipped_and_a_start_with_none_ends_with_1() {
    let mut world = World::new(&two_servers());
    world.env.insert("KSPROXY_FAKE_FAIL".into(), "web2.example.com".into());
    let running = run(&world.env, all(), |_| {});
    running.ready().await;
    assert_eq!(
        world.session().expect("a session")["targets"].as_array().map(Vec::len),
        Some(1)
    );
    let (code, _, err) = running.stop().await;
    assert_eq!(code, Ok(0), "{err}");
    assert!(events(&world.log()).contains(&"target_skipped web2".to_owned()));

    let world = World::new(&two_servers());
    let mut env = world.env.clone();
    env.insert("KSPROXY_SSH".into(), "/usr/bin/false".into());
    let (code, out, err) = run(&env, all(), |_| {}).ended().await;
    assert_eq!(code, Ok(1), "{err}");
    assert!(err.ends_with("nothing could be opened\n"), "{err}");
    assert_eq!(out, "");
}

#[tokio::test(flavor = "multi_thread")]
async fn what_stops_a_start_before_it_opens_anything_is_said_and_gives_1() {
    let world = World::new(&two_servers());
    let (code, _, err) = run(&world.env, StartOptions::default(), |_| {}).ended().await;
    assert_eq!(code, Ok(1));
    assert!(err.starts_with("no targets selected: use --ssh"), "{err}");

    let mut unknown = StartOptions::default();
    unknown.named.kinds.insert("ssh".into(), vec!["web9".into()]);
    let (code, _, err) = run(&world.env, unknown, |_| {}).ended().await;
    assert_eq!(code, Ok(1));
    assert_eq!(err, "unknown ssh target \"web9\"; known ssh targets: web1, web2\n");

    let mut none = StartOptions::default();
    none.named.ports = Some(Vec::new());
    let (code, _, err) = run(&world.env, none, |_| {}).ended().await;
    assert_eq!(code, Ok(1));
    assert_eq!(err, "nothing selected\n");

    let broken = World::new(&json!({ "targets": { "ssh": [{ "name": "web1" }] } }));
    let (code, _, err) = run(&broken.env, all(), |_| {}).ended().await;
    assert_eq!(code, Ok(1));
    assert!(err.contains("web1"), "{err}");

    let mut env = world.env.clone();
    env.insert("KSPROXY_PROJECT".into(), "No Such".into());
    let (code, _, _) = run(&env, all(), |_| {}).ended().await;
    assert!(
        code.expect_err("thrown").starts_with("--project"),
        "a broken project name"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_start_of_the_same_folder_is_refused_and_a_signal_names_the_reason() {
    let world = World::new(&two_servers());
    let running = run(&world.env, all(), |_| {});
    running.ready().await;
    let (code, _, err) = run(&world.env, all(), |_| {}).ended().await;
    assert_eq!(code, Ok(1));
    assert!(err.starts_with("a session is already running (pid "), "{err}");
    running.signals.send(ksp_start::signals::Signal::Terminate);
    let (code, _, err) = running.ended().await;
    assert_eq!(code, Ok(0));
    assert!(err.contains("terminated"), "{err}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_hang_up_stops_with_its_own_reason() {
    let world = World::new(&two_servers());
    let running = run(&world.env, all(), |_| {});
    running.ready().await;
    running.signals.send(ksp_start::signals::Signal::HangUp);
    let (code, _, err) = running.ended().await;
    assert_eq!(code, Ok(0));
    assert!(err.contains("terminal closed"), "{err}");
    assert_eq!(
        world.log().iter().rev().nth(1).expect("closing")["message"],
        "terminal closed"
    );
}

/// Answers each question of the picker with the next of its answers, and keeps what it was asked.
struct Answers(std::sync::Mutex<Vec<Option<Vec<usize>>>>);

impl Picker for Answers {
    fn pick<'a>(&'a self, _: &'a str, _: &'a [Item]) -> Boxed<'a, Result<Option<Vec<usize>>, String>> {
        let answer = self.0.lock().expect("a lock").remove(0);
        Box::pin(async move { Ok(answer) })
    }
}

fn answers(given: Vec<Option<Vec<usize>>>) -> Arc<Answers> {
    Arc::new(Answers(std::sync::Mutex::new(given)))
}

#[tokio::test(flavor = "multi_thread")]
async fn the_answers_of_the_picker_decide_what_opens_and_a_cancel_selects_nothing() {
    let world = World::new(&two_servers());
    let picker = answers(vec![Some(vec![1])]);
    let running = run(&world.env, StartOptions::default(), |host| {
        host.hooks.picker = Some(picker)
    });
    running.ready().await;
    let session = world.session().expect("a session");
    assert_eq!(session["selected"], json!([{ "kind": "ssh", "name": "web2" }]));
    running.stop().await.0.expect("ended");

    let world = World::new(&two_servers());
    let (code, _, err) = run(&world.env, StartOptions::default(), |host| {
        host.hooks.picker = Some(answers(vec![None]));
    })
    .ended()
    .await;
    assert_eq!((code, err.as_str()), (Ok(1), "nothing selected\n"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_missing_inventory_is_reported_and_a_state_folder_that_is_too_long_before_anything_opens() {
    let world = World::new(&two_servers());
    std::fs::remove_file(world.folder.at("c/inventory.json")).expect("removed");
    let (code, _, err) = run(&world.env, all(), |_| {}).ended().await;
    assert_eq!(code, Ok(1));
    assert!(err.contains("inventory") && err.ends_with('\n'), "{err}");

    let world = World::new(&two_servers());
    let mut env = world.env.clone();
    env.insert("KSPROXY_STATE_DIR".into(), world.folder.at(&"x".repeat(120)));
    let (code, _, err) = run(&env, all(), |_| {}).ended().await;
    assert_eq!(code, Ok(1), "{err}");
    assert!(err.contains("socket path"), "{err}");
    assert_eq!(world.folder.read("ssh.log"), "", "nothing opened");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_output_that_fails_stops_the_session() {
    let world = World::new(&two_servers());
    let broken = Arc::new(support::Broken::default());
    let switch = broken.clone();
    let running = run(&world.env, all(), |host| host.io.stdout = broken);
    let started = std::time::Instant::now();
    while world.session().is_none() {
        assert!(started.elapsed().as_secs() < 60, "no session");
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    switch.fail();
    // The next line for stdout, the row of a call, finds it closed.
    let entry = "{\"ts\":\"2026-01-02T03:04:05.000Z\",\"event\":\"call\",\"kind\":\"ssh\",\"target\":\"web1\",\"command\":\"uptime\",\"exitCode\":0}\n";
    while world.log().iter().all(|entry| entry["event"] != "session_start") {
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    let mut log = std::fs::OpenOptions::new()
        .append(true)
        .open(world.state("logs/audit.log"))
        .expect("the log");
    std::io::Write::write_all(&mut log, entry.as_bytes()).expect("written");
    let (code, _, err) = running.ended().await;
    assert_eq!(code, Ok(0), "{err}");
    let log = world.log();
    let closing = log
        .iter()
        .find(|entry| entry["event"] == "session_closing")
        .expect("closing");
    assert_eq!(closing["message"], "output closed");
    assert!(world.session().is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lost_connection_is_reported_down_and_its_return_up() {
    let mut world = World::new(&two_servers());
    world.env.insert("KSPROXY_HEALTH_MS".into(), "200".into());
    let running = run(&world.env, all(), |_| {});
    running.ready().await;
    let socket = std::fs::read_dir(world.state("s"))
        .expect("the sockets")
        .flatten()
        .map(|entry| entry.path())
        .find(|path| {
            path.file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with("ssh-"))
        })
        .expect("a socket");
    let kept = socket.with_extension("kept");
    std::fs::rename(&socket, &kept).expect("lost");
    running.said("DOWN").await;
    std::fs::rename(&kept, &socket).expect("back");
    running.said(" UP\n").await;
    let (code, _, err) = running.stop().await;
    assert_eq!(code, Ok(0), "{err}");
    let downs = events(&world.log());
    assert!(
        downs.iter().any(|line| line.starts_with("target_down web")),
        "{downs:?}"
    );
    assert!(
        downs.iter().any(|line| line.starts_with("target_recovered web")),
        "{downs:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_while_a_target_opens_closes_it_again_and_opens_no_other() {
    let mut world = World::new(&two_servers());
    let wait = world.folder.at("masterwait");
    std::fs::write(&wait, "").expect("the switch");
    world.env.insert("KSPROXY_FAKE_MASTERWAIT".into(), wait.clone());
    world.env.insert("KSPROXY_FAKE_PIDLOG".into(), world.folder.at("pids"));
    let running = run(&world.env, all(), |_| {});
    let started = std::time::Instant::now();
    while world.folder.pids().is_empty() {
        assert!(started.elapsed().as_secs() < 60, "no ssh");
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    running.signals.send(ksp_start::signals::Signal::Interrupt);
    std::fs::remove_file(&wait).expect("the switch");
    let (code, _, err) = running.ended().await;
    assert_eq!(code, Ok(0), "{err}");
    assert!(world.session().is_none());
    let masters = world.folder.read("ssh.log");
    assert_eq!(
        masters.lines().filter(|line| line.starts_with("-M|")).count(),
        1,
        "{masters}"
    );
    let log = events(&world.log());
    assert!(!log.iter().any(|line| line.starts_with("target_up")), "{log:?}");
    assert_eq!(log.last().map(String::as_str), Some("session_end"));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_calls_that_others_write_in_the_log_are_shown_and_counted() {
    let world = World::new(&two_servers());
    let running = run(&world.env, all(), |_| {});
    running.ready().await;
    let file = world.state("logs/audit.log");
    for entry in [
        r#"{"ts":"2026-01-02T03:04:05.000Z","event":"call","kind":"ssh","target":"web1","command":"uptime","exitCode":0,"durationMs":5}"#,
        r#"{"ts":"2026-01-02T03:04:06.000Z","event":"call","kind":"ssh","target":"web1","command":"fail","exitCode":3,"durationMs":5}"#,
        r#"{"ts":"2026-01-02T03:04:07.000Z","event":"call","kind":"ssh","target":"web1","command":"rm x","decision":"refused","reason":"not on allowlist"}"#,
    ] {
        let mut log = std::fs::OpenOptions::new().append(true).open(&file).expect("the log");
        std::io::Write::write_all(&mut log, format!("{entry}\n").as_bytes()).expect("written");
    }
    running.said("DENIED").await;
    let (code, out, err) = running.stop().await;
    assert_eq!(code, Ok(0), "{err}");
    assert!(out.contains("exit 3"), "{out}");
    assert!(err.contains("3 calls: 1 ok, 1 failed, 1 denied"), "{err}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_folder_that_is_a_file_is_reported_at_the_file_that_cannot_be_cleared() {
    let world = World::new(&two_servers());
    std::fs::create_dir_all(world.folder.at("s")).expect("the state folder");
    std::fs::write(world.state("session"), "").expect("a file");
    let (code, _, _) = run(&world.env, all(), |_| {}).ended().await;
    let file = world.state("session/session.json");
    assert_eq!(code, Err(format!("ENOTDIR: not a directory, lstat '{file}'")));
}

// The summary of the table is written when the session is ready, before what comes after it. On one thread, where no
// other task runs in between.
#[tokio::test(flavor = "current_thread")]
async fn the_summary_comes_before_the_line_of_a_control_socket_that_cannot_open() {
    let world = World::new(&two_servers());
    let running = run(&world.env, all(), |host| {
        host.hooks.control = Some(Err("no socket".to_owned()));
    });
    running.ready().await;
    let (code, _, err) = running.stop().await;
    assert_eq!(code, Ok(0), "{err}");
    let summary = err.find("2 targets: 2 up").expect("the summary");
    let off = err.find("reconnect is off").expect("the line");
    assert!(summary < off, "{err}");
}

// A call that waits for its review ends with the review service: the end does not wait for it before that.
#[tokio::test(flavor = "multi_thread")]
async fn a_review_that_is_waited_for_does_not_hold_up_the_end() {
    let mut best = std::time::Duration::MAX;
    // The best of three, so that a busy machine does not fail it.
    for _ in 0..3 {
        // A reviewer that never answers.
        let silent = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("a port");
        let port = silent.local_addr().expect("a port").port();
        let world = World::new(&json!({
            "reviewers": { "r1": { "baseUrl": format!("http://127.0.0.1:{port}/v1"), "model": "made-up",
                "timeoutSeconds": 30 } },
            "targets": { "command": [{ "name": "tool", "program": "/bin/echo", "allow": ["hello"],
                "review": { "reviewer": "r1", "policy": "read only" } }] },
        }));
        let running = run(&world.env, all(), |_| {});
        running.ready().await;
        let socket = ksp_base::paths::call_socket_path(&world.env).expect("a socket");
        let call = tokio::spawn(async move {
            let request = json!({ "kind": "command", "name": "tool", "input": "goodbye", "timeoutSeconds": 30 });
            let wait = std::time::Duration::from_secs(60);
            ksp_wire::broker::ask_call(&socket, &request, wait, Default::default()).await
        });
        // The reviewer is asked: the call waits.
        let asked = tokio::task::spawn_blocking(move || silent.accept().map(|got| (got, silent)));
        let _held = asked.await.expect("a task").expect("the request of the review");
        let began = std::time::Instant::now();
        let (code, _, err) = running.stop().await;
        best = best.min(began.elapsed());
        assert_eq!(code, Ok(0), "{err}");
        call.await.expect("answered");
    }
    assert!(best < std::time::Duration::from_millis(900), "{best:?}");
}

/// A terminal at whose question the owner types Ctrl-C, which only sends the signal, as the terminal that the
/// projects of `start_many` share does.
struct Interrupted {
    signals: ksp_start::signals::ProcessSignals,
    asked: std::sync::atomic::AtomicBool,
}

impl Interrupted {
    fn typed(&self) -> ksp_base::traits::Typed {
        self.asked.store(true, std::sync::atomic::Ordering::SeqCst);
        self.signals.send(ksp_start::signals::Signal::Interrupt);
        ksp_base::traits::Typed::Cancelled
    }
}

struct Asking<'a>(&'a Interrupted);

impl ksp_base::traits::Turn for Asking<'_> {
    fn ask<'a>(&'a mut self, _: &'a str, _: Option<ksp_base::traits::Stop>) -> Boxed<'a, ksp_base::traits::Typed> {
        let typed = self.0.typed();
        Box::pin(async move { typed })
    }
    fn note(&mut self, _: &str) {}
    fn ended(&self) -> bool {
        false
    }
}

impl ksp_base::opening_line::Exclusive for Interrupted {
    fn run<'a>(&'a self, work: Box<dyn FnOnce(bool) + Send + 'a>) -> Boxed<'a, ()> {
        Box::pin(async move { work(false) })
    }
}

impl ksp_base::traits::OwnerTerminal for Interrupted {
    fn can_ask(&self) -> bool {
        true
    }
    fn exclusive(&self, _: bool) -> Boxed<'_, Box<dyn ksp_base::traits::Turn + '_>> {
        Box::pin(async move { Box::new(Asking(self)) as Box<dyn ksp_base::traits::Turn + '_> })
    }
    fn note(&self, _: &str) {}
    fn ctrl_c_cancels<'a>(
        &'a self,
        _: Option<ksp_base::traits::Stop>,
        _: Option<Arc<dyn Fn() + Send + Sync>>,
        work: Boxed<'a, ()>,
    ) -> Boxed<'a, ()> {
        work
    }
    fn stop(&self) {}
    fn stopped(&self) -> bool {
        false
    }
}

// The stop counts for the open that asked, before the task that hears the signals has run.
#[tokio::test(flavor = "current_thread")]
async fn a_ctrl_c_at_a_question_of_an_open_leaves_no_line_of_that_target() {
    let world = World::new(&json!({ "targets": { "ssh": [
        { "name": "web1", "host": "web1.example.com", "allow": ["uptime"], "passwordEnv": "SB" }
    ] } }));
    let terminal: Arc<std::sync::OnceLock<Arc<Interrupted>>> = Arc::default();
    let kept = terminal.clone();
    let running = run(&world.env, all(), |host| {
        let own = Arc::new(Interrupted {
            signals: host.signals.clone(),
            asked: Default::default(),
        });
        let _ = kept.set(own.clone());
        host.terminal = Some(own);
    });
    let (code, _, err) = running.ended().await;
    assert!(
        terminal
            .get()
            .is_some_and(|t| t.asked.load(std::sync::atomic::Ordering::SeqCst)),
        "{err}"
    );
    assert_eq!(code, Ok(0), "{err}");
    assert!(!err.contains("SKIPPED") && !err.contains("is not set"), "{err}");
    let log = events(&world.log());
    assert!(!log.iter().any(|line| line.starts_with("target_skipped")), "{log:?}");
    assert!(err.contains("Ctrl-C"), "{err}");
}
