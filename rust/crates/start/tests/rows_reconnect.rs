//! test/reconnect-start.test.js: the slots of start, the one writer of the session record, and reconnect over the control
//! socket, with the test-only kind agn.

#[path = "support/again_kind.rs"]
mod again_kind;
#[path = "support/agent.rs"]
mod agent;
#[path = "support/fake.rs"]
mod fake;
#[path = "support/session.rs"]
mod session;
mod support;
#[path = "support/term.rs"]
mod term;

use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::sync::Arc;
use std::time::{Duration, Instant};

use again_kind::{Again, Control, REFUSED};
use ksp_agent::tools::{CallContext, call_tool};
use ksp_base::broker::Answer;
use ksp_base::traits::{CallOptions, Kinds};
use ksp_base::{Env, js};
use ksp_start::reconnect_cli::{Reconnect, reconnect_command};
use ksp_start::start::{Host, StartOptions};
use ksp_start::targets::Named;
use ksp_wire::broker::ask_call;
use ksp_wire::control::{Asked, Message, ask_control};
use serde_json::{Value, json};
use session::World;
use term::{Term, env_of, launch, plain};

const C12: &str = "the owner asked to connect this target again";
const C13: &str = "this target is being connected again by the owner; try again in a moment";
const TWO: &str = "AGN_TWO_VALUE";

// The file of a socket is there a moment before it takes a connection.
fn listens(socket: &str) -> bool {
    std::os::unix::net::UnixStream::connect(socket).is_ok()
}

fn target(name: &str) -> Value {
    json!({"name": name, "description": format!("the {name} box"), "allow": ["ping"]})
}

fn needing(name: &str) -> Value {
    let mut target = target(name);
    target["tokenEnv"] = TWO.into();
    target["needs"] = true.into();
    target
}

struct Run {
    world: World,
    env: Env,
    control: Arc<Control>,
    term: Term,
}

fn world(targets: Vec<Value>, extra: &[(&str, &str)]) -> (World, Env) {
    let world = World::new(&json!({
        "ssh": [{"name": "web1", "host": "web1.example.com", "description": "web box", "allow": ["uptime", "cat *"]}],
        "agn": targets,
    }));
    let mut env = env_of(&world, &[("KSPROXY_HEALTH_MS", "200")]);
    env.extend(
        extra
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned())),
    );
    (world, env)
}

fn kinds_of(control: &Arc<Control>) -> Arc<Kinds> {
    let mut kinds = ksp_kinds::all();
    kinds.0.push(Arc::new(Again(control.clone())));
    Arc::new(kinds)
}

// A start with everything chosen, or the names given; no OPENING row of a fast open.
fn begin_with(
    world: World,
    env: Env,
    control: Arc<Control>,
    named: Option<Named>,
    adjust: impl FnOnce(&mut Host),
) -> Run {
    let options = StartOptions {
        all: named.is_none(),
        named: named.unwrap_or_default(),
        ..StartOptions::default()
    };
    let kinds = kinds_of(&control);
    let term = launch(&env, options, plain(), move |host, _| {
        host.kinds = kinds;
        host.limits.opening_ms = 600_000;
        adjust(host);
    });
    Run {
        world,
        env,
        control,
        term,
    }
}

fn exists(path: &str) -> bool {
    std::path::Path::new(path).exists()
}

async fn ready(targets: Vec<Value>, extra: &[(&str, &str)]) -> Run {
    let (world, env) = world(targets, extra);
    let run = begin_with(world, env, Arc::default(), None, |_| {});
    run.ready().await;
    run
}

impl Run {
    async fn ready(&self) {
        let socket = self.world.state("s/ctl-sock");
        self.term.shows("Leave this running").await;
        self.term.until("the control socket", |_| listens(&socket)).await;
    }

    async fn wait(&self, what: &str, check: impl Fn() -> bool) {
        self.term.until(what, |_| check()).await;
    }

    fn session(&self) -> Value {
        self.world.session().expect("a session")
    }

    fn file(&self, name: &str) -> String {
        std::fs::read_to_string(self.world.state(&format!("session/{name}"))).unwrap_or_default()
    }

    fn inode(&self, name: &str) -> u64 {
        std::fs::metadata(self.world.state(&format!("session/{name}")))
            .expect(name)
            .ino()
    }

    fn audit(&self) -> Vec<Value> {
        self.world.log()
    }

    fn record(&self, name: &str) -> Value {
        let session = self.session();
        let found = session["targets"]
            .as_array()
            .expect("targets")
            .iter()
            .find(|t| t["name"] == name);
        found.cloned().unwrap_or(Value::Null)
    }

    fn names(&self, key: &str) -> Vec<String> {
        self.session()[key]
            .as_array()
            .expect(key)
            .iter()
            .map(|t| js::to_text(&t["name"]))
            .collect()
    }

    async fn ask(&self, name: &str) -> Answer {
        let request = json!({"kind": "agn", "name": name, "input": "ping", "timeoutSeconds": 5});
        let options = CallOptions {
            word: Some("agn"),
            acks: true,
            leave: None,
        };
        let socket = self.world.state("s/call-sock");
        ask_call(&socket, &request, Duration::from_secs(20), options)
            .await
            .answer
    }

    fn reconnecting(&self, name: &str) -> tokio::task::JoinHandle<(Vec<Message>, Asked)> {
        let socket = self.world.state("s/ctl-sock");
        let name = name.to_owned();
        tokio::spawn(async move {
            let mut messages = Vec::new();
            let result = ask_control(&socket, &name, |message| {
                if !matches!(message, Message::End(_)) {
                    messages.push(message);
                }
                true
            })
            .await;
            (messages, result)
        })
    }

    async fn reconnect(&self, name: &str) -> (Vec<Message>, Asked) {
        self.reconnecting(name).await.expect("no panic")
    }

    fn lines(&self, part: &str) -> usize {
        self.term.err.text().lines().filter(|l| l.ends_with(part)).count()
    }

    async fn stop(self) -> (Result<i32, String>, String, String) {
        self.term.stop().await
    }
}

fn up(name: &str) -> (Vec<Message>, Asked) {
    (vec![Message::Line(format!("agn {name} UP"))], Asked::End(true))
}

fn skipped(name: &str, why: &str) -> (Vec<Message>, Asked) {
    (
        vec![Message::Line(format!("agn {name} SKIPPED {why}"))],
        Asked::End(false),
    )
}

fn reached(name: &str, nonce: &str) -> Answer {
    Answer {
        text: format!("exit code: 0\n--- stdout ---\n{name} reached {nonce}"),
        is_error: false,
    }
}

fn not_open(name: &str) -> Answer {
    Answer {
        text: format!("REFUSED (agn {name}): this target is not open in the session"),
        is_error: true,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn session_json_lists_the_whole_selection_and_a_skipped_target_is_in_no_record() {
    let run = ready(vec![needing("a2"), target("a1"), target("a3")], &[(TWO, "bad-value")]).await;
    let err = run.term.err.text();
    assert!(
        err.lines()
            .any(|l| l.starts_with("agn   SKIPPED  a2") && l.ends_with("the token was refused")),
        "{err}"
    );
    let session = run.session();
    assert_eq!(run.names("selected"), ["web1", "a2", "a1", "a3"]);
    let keys: Vec<&String> = session
        .as_object()
        .expect("an object")
        .keys()
        .filter(|k| *k != "processStartedAt")
        .collect();
    assert_eq!(keys, ["version", "pid", "startedAt", "callGo", "targets", "selected"]);
    assert_eq!(run.names("targets"), ["web1", "a1", "a3"]);
    let started = run
        .audit()
        .into_iter()
        .find(|e| e["event"] == "session_start")
        .expect("the start");
    let names: Vec<String> = started["targets"]
        .as_array()
        .expect("targets")
        .iter()
        .map(|t| js::to_text(&t["name"]))
        .collect();
    assert_eq!(names, ["web1", "a1", "a3"]);
    let md = run.file("AGENT.md");
    assert!(!md.contains("a2") && md.find("`a1`") < md.find("`a3`"), "{md}");
    assert_eq!(run.ask("a2").await, not_open("a2"));
    let nonce = run.control.nonces("a1")[0].clone();
    assert_eq!(run.ask("a1").await, reached("a1", &nonce));
    let control = run.control.clone();
    run.wait("two health rounds", || {
        control.probes_of("a1", None) >= 2 && control.probes_of("a3", None) >= 2
    })
    .await;
    assert_eq!(run.control.probes_of("a2", None), 0);
    assert_eq!(run.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_call_service_starts_when_a_brokered_target_is_selected_also_when_none_opened() {
    let run = ready(vec![needing("a1"), needing("a2")], &[(TWO, "bad-value")]).await;
    let socket = run.world.state("s/call-sock");
    assert!(exists(&socket));
    assert!(!run.term.err.text().contains("calls are off"));
    assert_eq!(run.names("targets"), ["web1"]);
    assert_eq!(run.names("selected"), ["web1", "a1", "a2"]);
    assert_eq!(run.ask("a1").await, not_open("a1"));
    assert_eq!(run.stop().await.0, Ok(0));
    assert!(!exists(&socket));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refusal_writes_the_session_and_agent_md_again_and_not_the_files_of_the_kinds() {
    let run = ready(vec![target("a1"), target("a3")], &[]).await;
    let before = run.session();
    let md = run.file("AGENT.md");
    let (agent, ssh) = (run.inode("AGENT.md"), run.inode("ssh_config"));
    let told = run.control.get().told["a1"].clone();
    told(REFUSED);
    let mut expected = before;
    expected["targets"][1]["state"] = "down".into();
    expected["targets"][1]["reason"] = REFUSED.into();
    assert_eq!(run.session(), expected);
    assert_ne!(run.inode("AGENT.md"), agent, "AGENT.md is written again");
    assert_eq!(run.file("AGENT.md"), md);
    assert_eq!(
        run.inode("ssh_config"),
        ssh,
        "the files of the kinds are not written again"
    );
    let down = run
        .term
        .err
        .text()
        .lines()
        .filter(|l| l.contains(" a1 ") && l.ends_with(" DOWN"))
        .count();
    assert_eq!(down, 1);
    let told: Vec<Value> = run
        .audit()
        .iter()
        .filter(|entry| entry["event"] == "target_down" && entry["target"] == "a1")
        .map(|entry| entry["message"].clone())
        .collect();
    assert_eq!(told, [json!(REFUSED)]);
    assert_eq!(run.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_while_the_session_is_written_leaves_no_record() {
    let (world, env) = world(vec![target("a1")], &[]);
    let run = begin_with(world, env, Arc::default(), None, |host| {
        host.hooks.fail_calls = Some("no socket for you".into());
    });
    // The WARN of the call service cannot be written: the run stops there, before the record.
    run.term.err.on_write(Box::new(|text, _| {
        if text.contains("calls are off") {
            return Err(std::io::ErrorKind::BrokenPipe.into());
        }
        Ok(())
    }));
    let folder = run.world.state("session");
    assert_eq!(run.term.ended().await.0, Ok(0));
    for name in ["session.json", "AGENT.md", "ssh_config"] {
        assert!(!exists(&format!("{folder}/{name}")), "{name}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn reconnect_closes_and_opens_the_target_and_the_record_the_files_and_the_calls_follow() {
    let run = ready(vec![target("a1"), target("a2")], &[]).await;
    // Its mode is set right after it listens; the folder around it is private from the start.
    let socket = run.world.state("s/ctl-sock");
    let private = |_: &Term| std::fs::metadata(&socket).is_ok_and(|m| m.permissions().mode() & 0o777 == 0o600);
    run.term.until("the mode of the control socket", private).await;
    let first = run.control.nonces("a1")[0].clone();
    let before = run.session();
    let ssh = run.inode("ssh_config");
    run.control.get().files_seen.clear();
    let audit = run.audit().len();
    let said = run.term.err.text().len();

    assert_eq!(run.reconnect("a1").await, up("a1"));
    let second = run.control.nonces("a1")[1].clone();
    assert_ne!(first, second);
    assert_eq!(run.control.get().closed, [("a1".to_owned(), first.clone())]);
    let added: Vec<String> = run.audit()[audit..]
        .iter()
        .map(|e| {
            let message = e.get("message").map(js::to_text).unwrap_or_default();
            format!(
                "{} {} {} {message}",
                js::to_text(&e["event"]),
                js::to_text(&e["kind"]),
                js::to_text(&e["target"])
            )
        })
        .collect();
    let wanted = [
        format!("target_reconnect agn a1 {C12}"),
        "target_opening agn a1 a live object".into(),
        "target_up agn a1 ".into(),
    ];
    assert_eq!(added, wanted);
    let said = run.term.err.text()[said..].to_owned();
    let lines: Vec<&str> = said.lines().collect();
    assert!(
        lines.len() == 2 && lines[0].contains("REOPEN") && lines[0].ends_with(C12),
        "{said}"
    );
    assert!(lines[1].ends_with(" UP"), "{said}");
    assert_eq!(run.session(), before);
    assert_eq!(
        run.inode("ssh_config"),
        ssh,
        "only the files of the kind of the target are written again"
    );
    assert_eq!(run.control.get().files_seen, [["a1", "a2"]]);
    assert_eq!(run.ask("a1").await, reached("a1", &second));
    let control = run.control.clone();
    run.wait("a probe of the new entry", || {
        control.probes_of("a1", Some(&second)) >= 1
    })
    .await;
    assert_eq!(run.stop().await.0, Ok(0));
    assert_eq!(control.closed_of("a1"), [first, second]);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_warn_of_an_open_replaces_up_in_the_result_line() {
    let run = ready(vec![target("a1")], &[]).await;
    run.control
        .get()
        .warnings
        .insert("a1".into(), "the server is old".into());
    let wanted = (
        vec![Message::Line("agn a1 WARN the server is old".into())],
        Asked::End(true),
    );
    assert_eq!(run.reconnect("a1").await, wanted);
    assert_eq!(run.lines("the server is old"), 1);
    assert_eq!(run.record("a1")["state"], "up");
    assert_eq!(run.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_target_skipped_at_start_opens_and_a_failed_reconnect_leaves_it_out_again() {
    let run = ready(vec![target("a1"), needing("a2")], &[(TWO, "bad-value")]).await;
    assert_eq!(run.names("targets"), ["web1", "a1"]);
    assert!(!run.file("AGENT.md").contains("a2"));
    assert_eq!(run.ask("a2").await, not_open("a2"));

    run.control.get().good = "bad-value".into();
    assert_eq!(run.reconnect("a2").await, up("a2"));
    let nonce = run.control.nonces("a2")[0].clone();
    assert_eq!(run.names("targets"), ["web1", "a1", "a2"]);
    let md = run.file("AGENT.md");
    assert!(md.contains("`a2`") && md.find("`a1`") < md.find("`a2`"), "{md}");
    assert_eq!(run.file("agn-targets.txt"), "a1\na2\n");
    assert_eq!(run.ask("a2").await, reached("a2", &nonce));
    let control = run.control.clone();
    run.wait("a probe of a2", || control.probes_of("a2", Some(&nonce)) >= 1)
        .await;

    run.control.get().good = "good-value".into();
    assert_eq!(run.reconnect("a2").await, skipped("a2", "the token was refused"));
    assert_eq!(run.control.closed_of("a2"), [nonce]);
    assert_eq!(run.names("targets"), ["web1", "a1"]);
    assert!(!run.file("AGENT.md").contains("a2"));
    assert_eq!(run.file("agn-targets.txt"), "a1\n");
    assert_eq!(run.ask("a2").await, not_open("a2"));
    assert_eq!(run.names("selected"), ["web1", "a1", "a2"]);
    assert_eq!(run.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_open_target_whose_reconnect_fails_leaves_the_record_the_files_the_calls_and_the_health_loop() {
    let run = ready(vec![needing("a1"), target("a3")], &[(TWO, "good-value")]).await;
    let nonce = run.control.nonces("a1")[0].clone();
    assert_eq!(run.file("agn-targets.txt"), "a1\na3\n");
    run.control.get().good = "other-value".into();
    assert_eq!(run.reconnect("a1").await, skipped("a1", "the token was refused"));
    assert_eq!(run.control.closed_of("a1"), [nonce]);
    assert_eq!(run.names("targets"), ["web1", "a3"]);
    assert!(!run.file("AGENT.md").contains("a1"));
    assert_eq!(run.ask("a1").await, not_open("a1"));
    // It is passed over by the health loop.
    let probed = run.control.probes_of("a1", None);
    let rounds = run.control.probes_of("a3", None) + 3;
    let control = run.control.clone();
    run.wait("three health rounds", || control.probes_of("a3", None) >= rounds)
        .await;
    assert_eq!(run.control.probes_of("a1", None), probed);
    // It can be connected again.
    run.control.get().good = "good-value".into();
    assert_eq!(run.reconnect("a1").await, up("a1"));
    assert_eq!(run.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_files_of_a_kind_go_once_none_of_its_targets_is_open() {
    let run = ready(vec![needing("a1")], &[(TWO, "good-value")]).await;
    assert_eq!(run.file("agn-targets.txt"), "a1\n");
    run.control.get().good = "other-value".into();
    assert_eq!(run.reconnect("a1").await, skipped("a1", "the token was refused"));
    assert!(!exists(&run.world.state("session/agn-targets.txt")));
    assert_eq!(run.control.get().files_seen.last(), Some(&Vec::new()));
    assert_eq!(run.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_name_that_is_not_selected_is_refused_and_nothing_is_opened_or_closed() {
    let (world, env) = world(vec![target("a1"), target("a2")], &[]);
    let one = |name: &str| vec![name.to_owned()];
    let named = Named {
        kinds: [("ssh".to_owned(), one("web1")), ("agn".to_owned(), one("a1"))].into(),
        ports: None,
    };
    let run = begin_with(world, env, Arc::default(), Some(named), |_| {});
    run.ready().await;
    assert_eq!(run.names("selected"), ["web1", "a1"]);
    for name in ["a2", "zz", "constructor"] {
        let wanted = vec![Message::Error(format!("{name} is not part of the running session"))];
        assert_eq!(run.reconnect(name).await, (wanted, Asked::End(false)));
    }
    assert_eq!(run.control.get().opened.len(), 1);
    assert!(run.control.get().closed.is_empty());
    assert!(!run.audit().iter().any(|e| e["event"] == "target_reconnect"));
    assert_eq!(run.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_inventory_with_two_targets_of_one_name_does_not_load() {
    let (world, env) = world(vec![target("web1")], &[]);
    let run = begin_with(world, env, Arc::default(), None, |_| {});
    let control = run.control.clone();
    let (code, _, err) = run.term.ended().await;
    assert_eq!(code, Ok(1));
    assert!(
        err.contains("agn \"web1\": name: duplicate name: \"ssh\" already has a target of this name"),
        "{err}"
    );
    assert!(control.get().opened.is_empty());
}

// The open of `name` began and waits.
async fn open_waits(run: &Run, name: &str) {
    let control = run.control.clone();
    let name = name.to_owned();
    run.wait("the open to wait", || !control.get().slow.contains(&name))
        .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_during_a_reconnect_is_refused_at_once() {
    let run = ready(vec![target("a1"), target("a2")], &[]).await;
    let before = run.record("a1");
    run.control.get().slow.insert("a1".into());
    let pending = run.reconnecting("a1");
    open_waits(&run, "a1").await;
    let mut connecting = before.clone();
    connecting["state"] = "connecting".into();
    assert_eq!(run.record("a1"), connecting);
    let starts = run.audit().iter().filter(|e| e["event"] == "call_start").count();
    let refused = Answer {
        text: format!("REFUSED (agn a1): {C13}"),
        is_error: true,
    };
    assert_eq!(run.ask("a1").await, refused);
    let entries: Vec<Value> = run
        .audit()
        .into_iter()
        .filter(|e| e["target"] == "a1" && e.get("decision").is_some())
        .collect();
    assert_eq!(entries.len(), 1, "{entries:?}");
    assert_eq!(entries[0]["decision"], "refused");
    assert_eq!(entries[0]["short"], "target reconnecting");
    assert_eq!(entries[0]["reason"], C13);
    assert_eq!(
        run.audit().iter().filter(|e| e["event"] == "call_start").count(),
        starts
    );
    run.control.let_open();
    assert_eq!(pending.await.expect("no panic"), up("a1"));
    let nonce = run.control.nonces("a1")[1].clone();
    assert_eq!(run.ask("a1").await, reached("a1", &nonce));
    assert_eq!(run.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_health_check_leaves_a_reconnecting_target_alone_then_checks_its_new_entry() {
    let run = ready(vec![target("a1"), target("a2")], &[]).await;
    run.control.get().slow.insert("a1".into());
    let pending = run.reconnecting("a1");
    open_waits(&run, "a1").await;
    let probed = run.control.probes_of("a1", None);
    let rounds = run.control.probes_of("a2", None) + 3;
    let control = run.control.clone();
    run.wait("three health rounds", || control.probes_of("a2", None) >= rounds)
        .await;
    assert_eq!(
        run.control.probes_of("a1", None),
        probed,
        "no probe of a connecting target"
    );
    run.control.let_open();
    assert_eq!(pending.await.expect("no panic").1, Asked::End(true));
    let second = run.control.nonces("a1")[1].clone();
    run.wait("a probe of the new entry", || {
        control.probes_of("a1", Some(&second)) >= 1
    })
    .await;
    run.control.get().probe_down = true;
    let downs = |term: &Term| -> Vec<String> {
        term.err
            .text()
            .lines()
            .filter(|l| l.contains(" a1 ") && l.ends_with(" DOWN"))
            .map(str::to_owned)
            .collect()
    };
    run.term.until("a DOWN line", |term| !downs(term).is_empty()).await;
    let more = run.control.probes_of("a1", Some(&second)) + 2;
    run.wait("two more rounds", || control.probes_of("a1", Some(&second)) >= more)
        .await;
    let said = downs(&run.term);
    assert_eq!(said.len(), 1, "{said:?}");
    let told: Vec<Value> = run
        .audit()
        .iter()
        .filter(|entry| entry["event"] == "target_down" && entry["target"] == "a1")
        .map(|entry| entry["message"].clone())
        .collect();
    assert_eq!(told, [json!("agn target is down")]);
    run.control.get().probe_down = false;
    assert_eq!(run.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_reconnect_of_a_target_is_refused_and_one_of_another_runs_at_the_same_time() {
    let run = ready(vec![target("a1"), target("a2")], &[]).await;
    let before = run.session();
    run.control.get().slow.insert("a1".into());
    let first = run.reconnecting("a1");
    open_waits(&run, "a1").await;
    let refused = vec![Message::Error("a1 is being connected again already".into())];
    assert_eq!(run.reconnect("a1").await, (refused, Asked::End(false)));
    assert_eq!(run.reconnect("a2").await, up("a2"));
    let states: Vec<String> = ["web1", "a1", "a2"]
        .iter()
        .map(|n| js::to_text(&run.record(n)["state"]))
        .collect();
    assert_eq!(states, ["up", "connecting", "up"]);
    run.control.let_open();
    assert_eq!(first.await.expect("no panic"), up("a1"));
    assert_eq!(run.session(), before);
    for name in ["a1", "a2"] {
        let nonces = run.control.nonces(name);
        assert_eq!(nonces.len(), 2);
        assert_eq!(run.ask(name).await, reached(name, &nonces[1]));
    }
    assert_eq!(
        run.audit().iter().filter(|e| e["event"] == "target_reconnect").count(),
        2
    );
    assert_eq!(run.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn no_other_target_is_touched_by_a_reconnect() {
    let run = ready(vec![target("a1"), target("a2")], &[]).await;
    // The ssh runs that open or close the connection of web1: its master, and -O exit.
    let log = run.world.folder.at("ssh.log");
    let opens_and_closes = || {
        let text = std::fs::read_to_string(&log).expect("the log of ssh");
        text.lines()
            .filter(|l| l.contains("|-M|") || l.starts_with("-M|") || l.contains("|exit|"))
            .count()
    };
    let before_count = opens_and_closes();
    assert!(before_count >= 1);
    let before = run.session();
    let a2 = run.control.nonces("a2");
    let audit = run.audit().len();
    let said = run.term.err.text().len();
    assert_eq!(run.reconnect("a1").await.1, Asked::End(true));
    let closed: Vec<String> = run.control.get().closed.iter().map(|c| c.0.clone()).collect();
    assert_eq!(closed, ["a1"]);
    assert_eq!(run.control.nonces("a2"), a2);
    assert_eq!(opens_and_closes(), before_count);
    let since = run.term.err.text()[said..].to_owned();
    let others = |l: &str| l.split(' ').any(|w| w == "a2" || w == "web1");
    assert!(!since.lines().any(others), "{since}");
    assert!(run.audit()[audit..].iter().all(|e| e["target"] == "a1"));
    for index in [0, 2] {
        assert_eq!(run.session()["targets"][index], before["targets"][index]);
    }
    assert_eq!(run.ask("a2").await, reached("a2", &a2[0]));
    assert_eq!(run.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_session_serves_the_same_targets_at_the_same_addresses_after_a_reconnect_of_each() {
    let run = ready(vec![target("a1")], &[]).await;
    let before = run.session();
    let files = || ["ssh_config", "AGENT.md", "mcp.json"].map(|name| run.file(name));
    let texts = files();
    let ssh = run.inode("ssh_config");
    assert_eq!(run.reconnect("a1").await, up("a1"));
    let web = (vec![Message::Line("ssh web1 UP".into())], Asked::End(true));
    assert_eq!(run.reconnect("web1").await, web);
    assert_ne!(run.inode("ssh_config"), ssh, "ssh_config is written again for web1");
    assert_eq!(run.session(), before);
    assert_eq!(files(), texts);
    assert!(
        exists(&js::to_text(&before["targets"][0]["socket"])),
        "open again at the same socket"
    );
    assert_eq!(run.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_connected_again_by_itself_after_a_down_or_a_refused_credential() {
    let run = ready(vec![target("a1"), target("a2")], &[]).await;
    let control = run.control.clone();
    run.control.get().probe_down = true;
    let rounds = run.control.probes_of("a1", None) + 10;
    run.wait("ten health rounds", || control.probes_of("a1", None) >= rounds)
        .await;
    let told = run.control.get().told["a2"].clone();
    told(REFUSED);
    let more = run.control.probes_of("a1", None) + 3;
    run.wait("three more rounds", || control.probes_of("a1", None) >= more)
        .await;
    run.control.get().probe_down = false;
    let opened: Vec<String> = run.control.get().opened.iter().map(|o| o.0.clone()).collect();
    assert_eq!(opened, ["a1", "a2"]);
    assert!(run.control.get().closed.is_empty());
    let audit = run.audit();
    let at = audit
        .iter()
        .position(|e| e["event"] == "session_start")
        .expect("the start");
    let again = |e: &Value| e["event"] == "target_reconnect" || e["event"] == "target_opening";
    assert!(!audit[at..].iter().any(again));
    assert_eq!(run.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refusal_of_an_old_entry_changes_nothing_after_a_reconnect() {
    let run = ready(vec![target("a1"), target("a2")], &[]).await;
    let control = run.control.clone();
    let original = run.record("a1");
    let told = run.control.get().told["a1"].clone();
    told(REFUSED);
    let mut down = original.clone();
    down["state"] = "down".into();
    down["reason"] = REFUSED.into();
    assert_eq!(run.record("a1"), down);
    assert_eq!(run.reconnect("a1").await, up("a1"));
    assert_eq!(run.record("a1"), original);
    let second = run.control.nonces("a1")[1].clone();
    run.wait("the health item checked again", || {
        control.probes_of("a1", Some(&second)) >= 1
    })
    .await;
    let of_second = run.control.get().told["a1"].clone();
    assert_eq!(run.reconnect("a1").await.1, Asked::End(true));
    let third = run.control.nonces("a1")[2].clone();
    let session = run.inode("session.json");
    let said = run.term.err.text().len();
    let audit = run.audit().len();
    of_second(REFUSED);
    assert_eq!(run.term.err.text().len(), said, "no line");
    assert_eq!(run.audit().len(), audit);
    assert_eq!(run.inode("session.json"), session, "no write");
    assert_eq!(run.record("a1"), original);
    let now = run.control.probes_of("a1", Some(&third)) + 2;
    run.wait("the new entry still checked", || {
        control.probes_of("a1", Some(&third)) >= now
    })
    .await;
    assert_eq!(run.ask("a1").await, reached("a1", &third));
    assert_eq!(run.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_call_service_serves_a_target_that_a_reconnect_opens_after_every_one_was_skipped() {
    let run = ready(vec![needing("a1"), needing("a2")], &[(TWO, "bad-value")]).await;
    assert_eq!(run.ask("a1").await, not_open("a1"));
    run.control.get().good = "bad-value".into();
    assert_eq!(run.reconnect("a1").await, up("a1"));
    let nonce = run.control.nonces("a1")[0].clone();
    assert_eq!(run.ask("a1").await, reached("a1", &nonce));
    assert_eq!(run.ask("a2").await, not_open("a2"));
    assert_eq!(run.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_start_with_nothing_opened_opens_no_control_socket() {
    let world = World::new(&json!({"agn": [needing("a1")]}));
    let env = env_of(&world, &[(TWO, "bad-value")]);
    let run = begin_with(world, env, Arc::default(), None, |_| {});
    let socket = run.world.state("s/ctl-sock");
    let (code, _, err) = run.term.ended().await;
    assert_eq!(code, Ok(1));
    assert!(err.ends_with("nothing could be opened\n"), "{err}");
    assert!(!exists(&socket));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reconnect_shaped_line_on_the_call_socket_is_an_unreadable_call() {
    let run = ready(vec![target("a1")], &[]).await;
    let socket = run.world.state("s/call-sock");
    let answer = tokio::task::spawn_blocking(move || {
        use std::io::{Read, Write};
        let mut connection = std::os::unix::net::UnixStream::connect(socket).expect("the call socket");
        connection.write_all(b"{\"reconnect\":\"a1\"}\n").expect("written");
        let mut text = String::new();
        connection.read_to_string(&mut text).ok();
        text
    })
    .await
    .expect("no panic");
    let last = answer.lines().last().expect("an answer");
    assert_eq!(
        js::parse(last).expect("JSON"),
        json!({"text": "REFUSED: the call could not be read", "isError": true})
    );
    assert_eq!(run.control.get().opened.len(), 1);
    assert!(run.control.get().closed.is_empty());
    assert!(!run.audit().iter().any(|e| e["event"] == "target_reconnect"));
    assert_eq!(run.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_control_socket_that_cannot_be_opened_is_said_after_ready_and_start_runs_on() {
    let (world, env) = world(vec![target("a1")], &[]);
    let run = begin_with(world, env, Arc::default(), None, |host| {
        host.hooks.control = Some(Err("no socket here".into()));
    });
    let off = "reconnect is off: the control socket could not be opened";
    run.term.until(off, |term| term.err.text().contains(off)).await;
    assert_eq!(run.term.err.text().matches("reconnect is off").count(), 1);
    assert!(!run.term.err.text().contains("no socket here"));
    let nonce = run.control.nonces("a1")[0].clone();
    assert_eq!(run.ask("a1").await, reached("a1", &nonce));
    assert!(!exists(&run.world.state("s/ctl-sock")));
    assert_eq!(run.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reconnect_takes_the_value_of_a_variable_again_and_runs_the_command_of_another_value_again() {
    const VALUE: &str = "good-value";
    let folder = World::new(&json!({}));
    let ran = folder.folder.at("command-ran");
    let program = folder
        .folder
        .script("secret", &format!("#!/bin/sh\n: > '{ran}'\nprintf %s {VALUE}\n"));
    let mut a2 = needing("a2");
    a2["tokenEnv"] = "AGN_CMD_VALUE".into();
    let world = World::new(&json!({
        "ssh": [{"name": "web1", "host": "web1.example.com", "allow": ["uptime"]}],
        "agn": [needing("a1"), a2],
        "secrets": {"AGN_CMD_VALUE": {"command": [program]}},
    }));
    let env = env_of(&world, &[(TWO, VALUE)]);
    let run = begin_with(world, env, Arc::default(), None, |_| {});
    run.ready().await;
    assert_eq!(run.names("targets"), ["web1", "a1", "a2"]);
    assert!(exists(&ran), "the command ran at start");
    std::fs::remove_file(&ran).expect("removed");
    let first = run.reconnect("a1").await;
    assert!(!exists(&ran), "the reconnect of a1 ran no command");
    let second = run.reconnect("a2").await;
    assert_eq!((first, second), (up("a1"), up("a2")));
    assert!(exists(&ran), "the reconnect of a2 ran the command again");
    let folder_of_session = run.world.state("session");
    let audit_file = run.world.state("logs/audit.log");
    // The folders of the test stay until the end of it.
    let Run {
        world: _world, term, ..
    } = run;
    let (code, out, err) = term.stop().await;
    assert_eq!(code, Ok(0));
    let mut seen = vec![out, err, std::fs::read_to_string(audit_file).expect("the log")];
    for entry in std::fs::read_dir(folder_of_session).expect("the session folder") {
        seen.push(std::fs::read_to_string(entry.expect("an entry").path()).unwrap_or_default());
    }
    assert!(seen.iter().all(|text| !text.contains(VALUE)), "{seen:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_tools_file_of_mcp_goes_when_the_only_mcp_target_fails_its_reconnect() {
    let folder = World::new(&json!({}));
    let server = folder.folder.script("server", agent::MCP);
    let world = World::new(&json!({
        "ssh": [{"name": "web1", "host": "web1.example.com", "allow": ["uptime"]}],
        "agn": [target("a1")],
        "mcp": [{"name": "m1", "command": [server], "description": "m1 server", "allow": ["get_issue"]}],
    }));
    let env = env_of(&world, &[]);
    let run = begin_with(world, env, Arc::default(), None, |_| {});
    run.ready().await;
    let tools = run.world.state("session/mcp-tools.json");
    assert!(exists(&tools), "{}", run.term.err.text());
    std::fs::write(&server, "#!/bin/sh\nexit 1\n").expect("written");
    let (messages, result) = run.reconnect("m1").await;
    assert_eq!(result, Asked::End(false));
    let wanted = "mcp m1 SKIPPED the MCP server failed; its last lines are in the start terminal";
    assert_eq!(messages, [Message::Line(wanted.into())]);
    assert!(!exists(&tools));
    assert_eq!(run.names("targets"), ["web1", "a1"]);
    assert_eq!(run.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_result_line_is_clipped_to_2000_characters_and_the_end_follows() {
    let run = ready(vec![target("a1")], &[]).await;
    run.control.get().faults.insert("long");
    let (messages, result) = run.reconnect("a1").await;
    assert_eq!(result, Asked::End(false));
    let [Message::Line(line)] = &messages[..] else {
        panic!("one line: {messages:?}");
    };
    assert_eq!(line.encode_utf16().count(), 2000);
    assert!(line.starts_with("agn a1 SKIPPED xxx") && line.ends_with('…'), "{line}");
    assert_eq!(run.stop().await.0, Ok(0));
}

const C21: &str = "the reconnect failed inside start";
const C14: &str = "the target was connected again during the call";

fn failed_in_call(name: &str) -> Answer {
    Answer {
        text: format!("REFUSED (agn {name}): the call failed inside the session"),
        is_error: true,
    }
}

// Puts a folder where session.json goes, so that it cannot be written, also by root; gives what undoes it.
fn block_record(run: &Run) -> impl FnOnce() {
    let file = run.world.state("session/session.json");
    let kept = std::fs::read(&file).expect("session.json");
    std::fs::remove_file(&file).expect("removed");
    std::fs::create_dir_all(format!("{file}/x")).expect("the folder");
    move || {
        std::fs::remove_dir_all(&file).expect("removed");
        std::fs::write(&file, kept).expect("written");
    }
}

fn sorted(entries: &[(String, String)]) -> Vec<String> {
    let mut nonces: Vec<String> = entries.iter().map(|e| e.1.clone()).collect();
    nonces.sort();
    nonces
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reconnect_whose_write_of_the_session_record_fails_ends_skipped_and_closes_its_entries() {
    let run = ready(vec![target("a1")], &[]).await;
    let undo = block_record(&run);
    let answer = run.reconnect("a1").await;
    undo();
    assert_eq!(answer, skipped("a1", C21));
    assert_eq!(run.control.closed_of("a1"), run.control.nonces("a1"));
    assert_eq!(run.lines(C21), 1);
    assert!(
        run.audit()
            .iter()
            .any(|e| e["event"] == "target_skipped" && e["target"] == "a1" && e["message"] == C21)
    );
    assert_eq!(run.ask("a1").await, not_open("a1"));
    assert_eq!(run.reconnect("a1").await, up("a1"));
    let control = run.control.clone();
    let audit_file = run.world.state("logs/audit.log");
    let Run {
        world: _world, term, ..
    } = run;
    let (code, out, err) = term.stop().await;
    assert_eq!(code, Ok(0));
    let audit = std::fs::read_to_string(audit_file).expect("the log");
    // The text of the error of the system is shown nowhere.
    for text in [&out, &err, &audit] {
        assert!(!text.contains("EISDIR") && !text.contains("directory"), "{text}");
    }
    let closed = sorted(&control.get().closed);
    let opened = sorted(&control.get().opened);
    assert_eq!(closed, opened, "every entry opened was closed");
}

fn limits(host: &mut Host) {
    host.limits.call_wait = Duration::from_millis(200);
    host.limits.reconnect_stop = Duration::from_millis(5000);
}

async fn ready_with(targets: Vec<Value>, adjust: impl FnOnce(&mut Host)) -> Run {
    let (world, env) = world(targets, &[]);
    let run = begin_with(world, env, Arc::default(), None, adjust);
    run.ready().await;
    run
}

// A call of the target that runs: its answer comes later.
async fn held_call(run: &Run, name: &str) -> tokio::task::JoinHandle<Answer> {
    run.control.hold_calls(true);
    let request = json!({"kind": "agn", "name": name, "input": "ping", "timeoutSeconds": 30});
    let socket = run.world.state("s/call-sock");
    let call = tokio::spawn(async move {
        let options = CallOptions {
            word: Some("agn"),
            acks: true,
            leave: None,
        };
        ask_call(&socket, &request, Duration::from_secs(40), options)
            .await
            .answer
    });
    let control = run.control.clone();
    let name = name.to_owned();
    run.wait("a call to run", || control.get().calls.iter().any(|c| c.0 == name))
        .await;
    call
}

fn calls_of(run: &Run, name: &str, event: &str) -> Vec<Value> {
    run.audit()
        .into_iter()
        .filter(|e| e["target"] == name && e["event"] == event)
        .collect()
}

fn ended_calls(run: &Run, name: &str) -> Vec<Value> {
    run.audit()
        .into_iter()
        .filter(|e| e["target"] == name && e.get("decision").is_some() && e["event"] != "call_start")
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_running_call_gets_a_short_wait_then_fails_and_the_close_comes_after_it_ended() {
    let run = ready_with(vec![target("a1"), target("a2")], limits).await;
    let first = run.control.nonces("a1")[0].clone();
    let call = held_call(&run, "a1").await;
    let from = Instant::now();
    assert_eq!(run.reconnect("a1").await, up("a1"));
    assert!(
        from.elapsed() >= Duration::from_millis(200),
        "the reconnect waited for the call"
    );
    assert_eq!(call.await.expect("no panic"), failed_in_call("a1"));
    assert_eq!(run.control.get().cut_calls, ["a1"]);
    assert_eq!(run.control.get().events, ["call a1", "close a1"]);
    assert_eq!(run.control.closed_of("a1"), [first]);
    let started = calls_of(&run, "a1", "call_start");
    let ended = ended_calls(&run, "a1");
    assert_eq!((started.len(), ended.len()), (1, 1));
    assert_eq!(ended[0]["callId"], started[0]["callId"]);
    assert_eq!(ended[0]["decision"], "refused");
    assert_eq!(ended[0]["reason"], C14);
    assert_eq!(ended[0]["short"], "target reconnected");
    run.control.hold_calls(false);
    let second = run.control.nonces("a1")[1].clone();
    assert_eq!(run.ask("a1").await, reached("a1", &second));
    assert_eq!(run.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_running_call_that_does_not_see_its_stop_is_left_behind_after_two_waits() {
    let run = ready_with(vec![target("a1")], limits).await;
    let first = run.control.nonces("a1")[0].clone();
    run.control.get().faults.insert("deafCall");
    let call = held_call(&run, "a1").await;
    let from = Instant::now();
    assert_eq!(run.reconnect("a1").await, up("a1"));
    assert!(from.elapsed() >= Duration::from_millis(400), "{:?}", from.elapsed());
    // The second wait ended at its limit: the old entry was closed while the call still ran.
    assert_eq!(run.control.closed_of("a1"), [first]);
    assert_eq!(run.control.get().events, ["close a1"]);
    assert!(run.control.get().cut_calls.is_empty());
    run.control.get().faults.remove("deafCall");
    run.control.hold_calls(false);
    assert_eq!(call.await.expect("no panic"), failed_in_call("a1"));
    assert_eq!(run.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reconnect_whose_write_fails_cuts_a_running_call_before_it_closes_the_old_entry() {
    let run = ready_with(vec![target("a1")], limits).await;
    let first = run.control.nonces("a1")[0].clone();
    let call = held_call(&run, "a1").await;
    let undo = block_record(&run);
    let answer = run.reconnect("a1").await;
    undo();
    assert_eq!(answer, skipped("a1", C21));
    assert_eq!(run.control.get().events, ["call a1", "close a1"]);
    assert_eq!(run.control.get().cut_calls, ["a1"]);
    assert_eq!(run.control.closed_of("a1"), [first]);
    assert_eq!(call.await.expect("no panic"), failed_in_call("a1"));
    let ended = ended_calls(&run, "a1");
    let last = ended.last().expect("an entry");
    assert_eq!(
        (last["reason"].as_str(), last["short"].as_str()),
        (Some(C14), Some("target reconnected"))
    );
    assert_eq!(run.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_that_ends_within_the_wait_is_answered_and_another_target_is_called_meanwhile() {
    let run = ready_with(vec![target("a1"), target("a2")], |host| {
        host.limits.call_wait = Duration::from_secs(20);
    })
    .await;
    let first = run.control.nonces("a1")[0].clone();
    let call = held_call(&run, "a1").await;
    let pending = run.reconnecting("a1");
    run.wait("connecting", || run.record("a1")["state"] == "connecting")
        .await;
    assert!(
        run.control.closed_of("a1").is_empty(),
        "the old entry stays open while its call runs"
    );
    run.control.hold_calls(false);
    let a2 = run.control.nonces("a2")[0].clone();
    assert_eq!(run.ask("a2").await, reached("a2", &a2));
    assert_eq!(call.await.expect("no panic"), reached("a1", &first));
    assert_eq!(pending.await.expect("no panic"), up("a1"));
    assert!(run.control.get().cut_calls.is_empty());
    let of_a1: Vec<String> = run
        .control
        .get()
        .events
        .iter()
        .filter(|e| e.ends_with(" a1"))
        .cloned()
        .collect();
    assert_eq!(of_a1, ["call a1", "close a1"]);
    let ended = ended_calls(&run, "a1");
    assert_eq!(ended.len(), 1);
    assert_eq!(
        (ended[0]["decision"].as_str(), &ended[0]["exitCode"]),
        (Some("allowed"), &json!(0))
    );
    assert_eq!(run.stop().await.0, Ok(0));
}

// The stop waits for the health round that runs, and what that round finds meanwhile is not said.
#[tokio::test(flavor = "multi_thread")]
async fn a_probe_that_answers_down_after_the_stop_says_no_down_line() {
    let run = ready(vec![target("a1")], &[]).await;
    let control = run.control.clone();
    let earlier = control.probes_of("a1", None);
    control.hold_probes(true);
    control.get().probe_down = true;
    run.wait("a held probe", || control.probes_of("a1", None) > earlier)
        .await;
    run.term.signals.send(ksp_start::signals::Signal::Interrupt);
    run.wait("the end of the screen", || run.term.err.text().contains("CLOSING"))
        .await;
    control.hold_probes(false);
    let (code, out, err) = run.term.ended().await;
    assert_eq!(code, Ok(0), "{err}");
    assert!(!err.contains("DOWN") && !out.contains("DOWN"), "{err}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_health_check_drops_the_result_of_a_probe_of_the_old_entry() {
    let run = ready(vec![target("a1"), target("a2")], &[]).await;
    let control = run.control.clone();
    let first = control.nonces("a1")[0].clone();
    let earlier = control.probes_of("a1", Some(&first));
    control.hold_probes(true);
    control.get().probe_down = true;
    run.wait("a held probe of a1", || control.probes_of("a1", Some(&first)) > earlier)
        .await;
    let held = control.probes_of("a1", Some(&first));
    assert_eq!(run.reconnect("a1").await, up("a1"));
    let second = control.nonces("a1")[1].clone();
    // The held probe answers down for the old entry; the same round then probes a2.
    let a2 = control.probes_of("a2", None);
    control.get().probe_down = false;
    control.hold_probes(false);
    run.wait("the round to go on to a2", || control.probes_of("a2", None) > a2)
        .await;
    assert_eq!(
        control.probes_of("a1", Some(&first)),
        held,
        "no probe of the old entry after the reconnect"
    );
    run.wait("two probes of the new entry", || {
        control.probes_of("a1", Some(&second)) >= 2
    })
    .await;
    let of_a1 = |term: &Term| -> Vec<String> {
        term.err
            .text()
            .lines()
            .filter(|l| l.contains("agn   a1 ") || l.contains("agn  a1 "))
            .filter_map(|l| {
                l.split(' ')
                    .filter(|w| !w.is_empty())
                    .skip(3)
                    .find(|w| *w == "UP" || *w == "DOWN")
            })
            .map(str::to_owned)
            .collect()
    };
    let said: Vec<String> = of_a1(&run.term);
    assert!(said.iter().all(|w| w == "UP"), "{said:?}");
    let changed = |e: &Value| e["target"] == "a1" && (e["event"] == "target_down" || e["event"] == "target_recovered");
    assert!(!run.audit().iter().any(changed));
    control.get().probe_down = true;
    run.wait("a DOWN of the new entry", || run.audit().iter().any(changed))
        .await;
    assert_eq!(run.audit().iter().filter(|e| changed(e)).count(), 1);
    control.get().probe_down = false;
    assert_eq!(run.stop().await.0, Ok(0));
}

// What a stop must leave: every entry opened was closed, no file in the socket folder, and nothing written after the end
// of the session.
struct Left {
    control: Arc<Control>,
    world: World,
}

impl Left {
    fn nothing(&self, err: &str) {
        let closed = sorted(&self.control.get().closed);
        let opened = sorted(&self.control.get().opened);
        assert_eq!(closed, opened, "every entry opened was closed");
        let sockets: Vec<_> = std::fs::read_dir(self.world.state("s")).expect("the folder").collect();
        assert!(sockets.is_empty(), "{sockets:?}");
        assert_eq!(self.world.log().last().expect("entries")["event"], "session_end");
        assert!(err.lines().last().expect("lines").contains(" CLOSED "), "{err}");
    }

    // The lines of the terminal and the entries about the target since the stop began.
    fn after_closing(&self, err: &str, name: &str) -> (Vec<String>, Vec<Value>) {
        let since = &err[err.find("CLOSING").expect("CLOSING")..];
        let lines = since
            .lines()
            .filter(|l| l.split(' ').any(|w| w == name))
            .map(str::to_owned)
            .collect();
        let log = self.world.log();
        let at = log
            .iter()
            .position(|e| e["event"] == "session_closing")
            .expect("closing");
        (
            lines,
            log[at..].iter().filter(|e| e["target"] == name).cloned().collect(),
        )
    }
}

// Ctrl-C, and the end of the run, with its folders kept.
async fn stopped(run: Run) -> (Left, i32, String) {
    let Run {
        world, control, term, ..
    } = run;
    let (code, _, err) = term.stop().await;
    (Left { control, world }, code.expect("no error"), err)
}

fn closed_without_an_answer() -> (Vec<Message>, Asked) {
    (Vec::new(), Asked::Closed)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_during_the_open_of_a_reconnect_ends_it_and_leaves_nothing_open() {
    let run = ready_with(vec![target("a1"), target("a2")], limits).await;
    run.control.get().slow.insert("a1".into());
    let pending = run.reconnecting("a1");
    open_waits(&run, "a1").await;
    let from = Instant::now();
    let (left, code, err) = stopped(run).await;
    assert_eq!(code, 0);
    assert!(from.elapsed() < Duration::from_secs(4), "{:?}", from.elapsed());
    assert_eq!(left.control.get().aborted, ["a1"]);
    assert_eq!(pending.await.expect("no panic"), closed_without_an_answer());
    assert_eq!(left.control.nonces("a1").len(), 1, "the reconnect opened nothing");
    // The open that the stop ended counts as late: no line and no entry after CLOSING.
    assert_eq!(left.after_closing(&err, "a1"), (Vec::new(), Vec::new()));
    left.nothing(&err);
}

#[tokio::test(flavor = "multi_thread")]
async fn at_the_begin_an_open_that_a_stop_ends_is_skipped_stopped() {
    let (world, env) = world(vec![target("a1"), target("a2")], &[]);
    let control: Arc<Control> = Arc::default();
    control.get().slow.insert("a1".into());
    let run = begin_with(world, env, control, None, |_| {});
    open_waits(&run, "a1").await;
    let (left, code, err) = stopped(run).await;
    assert_eq!(code, 0);
    assert_eq!(left.control.get().aborted, ["a1"]);
    let skipped = |l: &&str| l.contains(" a1 ") && l.contains("SKIPPED") && l.ends_with(" stopped");
    assert_eq!(err.lines().filter(skipped).count(), 1, "{err}");
    let of_a1: Vec<String> = left
        .world
        .log()
        .iter()
        .filter(|e| e["target"] == "a1")
        .map(|e| format!("{} {}", js::to_text(&e["event"]), js::to_text(&e["message"])))
        .collect();
    assert_eq!(of_a1, ["target_opening a live object", "target_skipped stopped"]);
    assert!(
        !left.world.log().iter().any(|e| e["target"] == "a2"),
        "nothing is opened after the stop"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_during_the_close_of_the_old_entry_waits_for_it_and_nothing_listens_any_more() {
    let run = ready_with(vec![target("a1"), target("a2")], limits).await;
    let control = run.control.clone();
    control.get().faults.insert("slowClose");
    let pending = run.reconnecting("a1");
    run.wait("the close of a1 to wait", || control.close.receiver_count() > 0)
        .await;
    let socket = run.world.state("s/ctl-sock");
    let (call_socket, session) = (run.world.state("s/call-sock"), run.world.state("session/session.json"));
    let other = run.world.state("s/ctl-sock");
    let Run { world, term, .. } = run;
    term.signals.send(ksp_start::signals::Signal::Interrupt);
    term.until("the control socket to go", |_| !exists(&socket)).await;
    let refused = ask_control(&other, "a2", |_| true).await;
    assert_eq!(refused, Asked::Refused);
    assert_eq!(pending.await.expect("no panic"), closed_without_an_answer());
    // Nothing can be waited on for a step that must not come: give the clean-up a moment, then see that it still waits.
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(
        !term.err.text().contains(" CLOSED "),
        "start waits for the close of the reconnect"
    );
    assert!(
        !exists(&call_socket),
        "the call service is closed before the wait for the reconnect"
    );
    assert!(exists(&session));
    control.close.send_modify(|n| *n += 1);
    let (code, _, err) = term.ended().await;
    assert_eq!(code, Ok(0));
    let left = Left { control, world };
    assert_eq!(
        left.control.nonces("a1").len(),
        1,
        "nothing is opened once the stop began"
    );
    assert_eq!(left.after_closing(&err, "a1").1, Vec::<Value>::new());
    left.nothing(&err);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_during_the_wait_for_a_running_call_ends_the_wait_at_once() {
    let run = ready_with(vec![target("a1")], |host| {
        host.limits.call_wait = Duration::from_secs(20)
    })
    .await;
    let call = held_call(&run, "a1").await;
    let pending = run.reconnecting("a1");
    run.wait("connecting", || run.record("a1")["state"] == "connecting")
        .await;
    let from = Instant::now();
    let (left, code, err) = stopped(run).await;
    assert_eq!(code, 0);
    assert!(from.elapsed() < Duration::from_secs(5), "{:?}", from.elapsed());
    assert!(call.await.expect("no panic").is_error);
    assert_eq!(pending.await.expect("no panic"), closed_without_an_answer());
    assert_eq!(left.control.get().cut_calls, ["a1"]);
    assert_eq!(left.control.get().events, ["call a1", "close a1"]);
    assert_eq!(left.control.nonces("a1").len(), 1);
    left.nothing(&err);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_open_that_still_ends_well_during_the_stop_is_closed() {
    let run = ready_with(vec![target("a1")], limits).await;
    let control = run.control.clone();
    control.get().faults.insert("deaf");
    let pending = run.reconnecting("a1");
    run.wait("the open of a1 to wait", || control.deaf.receiver_count() > 0)
        .await;
    let socket = run.world.state("s/ctl-sock");
    let Run { world, term, .. } = run;
    term.signals.send(ksp_start::signals::Signal::Interrupt);
    term.until("the control socket to go", |_| !exists(&socket)).await;
    control.deaf.send_replace(Some(true));
    let (code, _, err) = term.ended().await;
    assert_eq!(code, Ok(0));
    assert_eq!(pending.await.expect("no panic"), closed_without_an_answer());
    let left = Left { control, world };
    assert_eq!(left.control.nonces("a1").len(), 2, "the late open gave an entry");
    // The one UP of a1 is its row of the table; the late entry has no UP log line.
    let up: Vec<&str> = err
        .lines()
        .filter(|l| l.contains(" a1 ") && l.contains(" UP "))
        .collect();
    assert!(up.len() == 1 && up[0].starts_with("agn   UP "), "{err}");
    left.nothing(&err);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_waits_at_most_its_limit_for_a_reconnect_which_then_writes_nothing() {
    let run = ready_with(vec![target("a1")], |host| {
        host.limits.reconnect_stop = Duration::from_millis(300)
    })
    .await;
    let control = run.control.clone();
    control.get().faults.insert("deaf");
    let pending = run.reconnecting("a1");
    run.wait("the open of a1 to wait", || control.deaf.receiver_count() > 0)
        .await;
    let from = Instant::now();
    let Run { world, term, .. } = run;
    term.signals.send(ksp_start::signals::Signal::Interrupt);
    let screen = term.err.clone();
    let (code, _, err) = term.ended().await;
    assert_eq!(code, Ok(0));
    let took = from.elapsed();
    assert!(
        took >= Duration::from_millis(300) && took < Duration::from_secs(5),
        "{took:?}"
    );
    assert_eq!(pending.await.expect("no panic"), closed_without_an_answer());
    let audit = world.log();
    // The open ends, failed, after start returned: its SKIPPED line is written nowhere.
    control.deaf.send_replace(Some(false));
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(screen.text(), err);
    assert_eq!(world.log(), audit);
    Left { control, world }.nothing(&err);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refusal_during_the_own_open_of_a_reconnect_fails_it() {
    let run = ready_with(vec![target("a1"), target("a2")], limits).await;
    run.control.get().faults.insert("refuse");
    let said = run.term.err.text().len();
    assert_eq!(run.reconnect("a1").await, skipped("a1", REFUSED));
    assert_eq!(run.control.closed_of("a1"), run.control.nonces("a1"));
    assert_eq!(run.control.nonces("a1").len(), 2);
    let since = run.term.err.text()[said..].to_owned();
    assert!(
        since.ends_with(&format!("{REFUSED}\n")) && since.contains("SKIPPED"),
        "{since}"
    );
    assert!(!since.contains("DOWN"), "{since}");
    assert!(!run.audit().iter().any(|e| e["event"] == "target_down"));
    assert_eq!(run.names("targets"), ["web1", "a2"]);
    assert_eq!(run.ask("a1").await, not_open("a1"));
    // The refusal of the closed entry stays without effect.
    let session = run.inode("session.json");
    let told = run.control.get().told["a1"].clone();
    told(REFUSED);
    assert_eq!(run.inode("session.json"), session);
    assert_eq!(run.reconnect("a1").await, up("a1"));
    let (left, code, err) = stopped(run).await;
    assert_eq!(code, 0);
    left.nothing(&err);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reconnect_whose_command_left_before_the_end_still_completes() {
    use std::io::Write;
    let run = ready_with(vec![target("a1")], limits).await;
    run.control.get().slow.insert("a1".into());
    let mut connection = std::os::unix::net::UnixStream::connect(run.world.state("s/ctl-sock")).expect("the socket");
    connection.write_all(b"{\"reconnect\":\"a1\"}\n").expect("written");
    open_waits(&run, "a1").await;
    drop(connection);
    run.control.let_open();
    run.wait("the record to be up again", || run.record("a1")["state"] == "up")
        .await;
    let second = run.control.nonces("a1")[1].clone();
    run.term
        .until("the UP line", |term| {
            term.err
                .text()
                .lines()
                .any(|l| l.contains("  agn ") && l.ends_with(" UP"))
        })
        .await;
    assert_eq!(run.ask("a1").await, reached("a1", &second));
    assert_eq!(run.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_call_to_a_connecting_target_is_refused_at_once_and_a_skipped_one_is_unknown() {
    let run = ready(vec![target("a1"), needing("a2")], &[(TWO, "bad-value")]).await;
    let kinds = kinds_of(&run.control);
    let env = run.env.clone();
    let agent_call = async |name: &str| {
        let stderr = |_: &str| {};
        let context = CallContext::new(
            &kinds,
            &ksp_wire::broker::Link,
            &env,
            &stderr,
            &ksp_wire::listen_status::key_file,
        );
        call_tool("agn_call", &json!({"target": name, "command": "ping"}), &context).await
    };
    let unknown = agent_call("a2").await.text;
    assert!(
        unknown.starts_with("unknown agn target \"a2\". Open targets: "),
        "{unknown}"
    );
    run.control.get().slow.insert("a1".into());
    let pending = run.reconnecting("a1");
    open_waits(&run, "a1").await;
    let refused = Answer {
        text: format!("REFUSED (agn a1): {C13}"),
        is_error: true,
    };
    assert_eq!(agent_call("a1").await, refused);
    assert!(run.control.get().calls.is_empty());
    run.control.let_open();
    assert_eq!(pending.await.expect("no panic").1, Asked::End(true));
    let second = run.control.nonces("a1")[1].clone();
    assert_eq!(agent_call("a1").await, reached("a1", &second));
    assert_eq!(run.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_during_a_reconnect_closes_the_call_service_before_it_waits() {
    let run = ready_with(vec![target("a1"), target("a2")], limits).await;
    let control = run.control.clone();
    control.get().faults.insert("deaf");
    let pending = run.reconnecting("a1");
    run.wait("the open of a1 to wait", || control.deaf.receiver_count() > 0)
        .await;
    let (socket, calls) = (run.world.state("s/ctl-sock"), run.world.state("s/call-sock"));
    let request = json!({"kind": "agn", "name": "a2", "input": "ping", "timeoutSeconds": 5});
    let Run { world, term, .. } = run;
    term.signals.send(ksp_start::signals::Signal::Interrupt);
    term.until("the control socket to go", |_| !exists(&socket)).await;
    // The wait for the reconnect lasts up to 5 s here: the call service is gone well before.
    let from = Instant::now();
    term.until("the call socket to go", |_| !exists(&calls)).await;
    assert!(from.elapsed() < Duration::from_secs(3));
    let options = CallOptions {
        word: Some("agn"),
        acks: true,
        leave: None,
    };
    let answer = ask_call(&calls, &request, Duration::from_secs(5), options).await.answer;
    assert!(
        answer.is_error && answer.text.starts_with("REFUSED (agn a2): the session did not answer"),
        "{}",
        answer.text
    );
    control.deaf.send_replace(Some(false));
    let (code, _, err) = term.ended().await;
    assert_eq!(code, Ok(0));
    pending.await.expect("no panic");
    let left = Left { control, world };
    assert_eq!(left.after_closing(&err, "a2").1, Vec::<Value>::new());
    assert!(left.control.get().calls.is_empty());
    left.nothing(&err);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_on_the_target_is_ended_by_a_stop_that_comes_during_the_wait_of_its_reconnect() {
    let run = ready_with(vec![target("a1")], |host| {
        host.limits.call_wait = Duration::from_secs(20)
    })
    .await;
    let call = held_call(&run, "a1").await;
    let pending = run.reconnecting("a1");
    run.wait("connecting", || run.record("a1")["state"] == "connecting")
        .await;
    let (left, code, err) = stopped(run).await;
    assert_eq!(code, 0);
    assert!(call.await.expect("no panic").is_error);
    pending.await.expect("no panic");
    let log = left.world.log();
    let ended: Vec<&Value> = log
        .iter()
        .filter(|e| e["target"] == "a1" && e["event"] != "call_start" && e.get("decision").is_some())
        .collect();
    assert_eq!(ended.len(), 1);
    assert_eq!(ended[0]["short"], "session stopped");
    assert_eq!(ended[0]["reason"], "the session stopped during the call");
    assert_eq!(left.control.get().events, ["call a1", "close a1"]);
    assert_eq!(left.control.nonces("a1").len(), 1, "nothing is opened");
    left.nothing(&err);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_on_another_target_is_cut_by_a_stop_at_once_while_a_reconnect_still_runs() {
    let run = ready_with(vec![target("a1"), target("a2")], limits).await;
    let control = run.control.clone();
    let call = held_call(&run, "a2").await;
    control.get().faults.insert("deaf");
    let pending = run.reconnecting("a1");
    run.wait("the open of a1 to wait", || control.deaf.receiver_count() > 0)
        .await;
    let Run { world, term, .. } = run;
    let from = Instant::now();
    term.signals.send(ksp_start::signals::Signal::Interrupt);
    assert!(call.await.expect("no panic").is_error);
    assert!(from.elapsed() < Duration::from_secs(4), "{:?}", from.elapsed());
    assert!(control.deaf.receiver_count() > 0, "the reconnect still waits");
    control.deaf.send_replace(Some(false));
    let (code, _, err) = term.ended().await;
    assert_eq!(code, Ok(0));
    pending.await.expect("no panic");
    let left = Left { control, world };
    let log = left.world.log();
    let ended: Vec<&Value> = log
        .iter()
        .filter(|e| e["target"] == "a2" && e["event"] != "call_start" && e.get("decision").is_some())
        .collect();
    assert_eq!(ended.len(), 1);
    assert_eq!(ended[0]["short"], "session stopped");
    left.nothing(&err);
}

// test/reconnect-projects.test.js: reconnect with several projects.

fn projects(shop: Vec<Value>, ops: Vec<Value>, extra: &[(&str, &str)]) -> (World, Env) {
    let world = World::new(&json!({}));
    term::project(&world, "shop", &json!({ "agn": shop }));
    term::project(&world, "ops", &json!({ "agn": ops }));
    let mut env = env_of(&world, &[]);
    env.extend(
        extra
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned())),
    );
    (world, env)
}

fn many(env: &Env, control: &Arc<Control>, every: bool) -> Term {
    let kinds = kinds_of(control);
    let all = StartOptions {
        all: true,
        ..StartOptions::default()
    };
    term::launch_many(
        env,
        &[Some("shop"), Some("ops")],
        every,
        all,
        plain(),
        move |host, _| host.kinds = kinds,
    )
}

fn of(env: &Env, name: &str) -> Env {
    let mut env = env.clone();
    env.insert("KSPROXY_PROJECT".into(), name.into());
    env
}

fn socket_of(world: &World, name: &str, socket: &str) -> String {
    world.state(&format!("p/{name}/s/{socket}"))
}

// `ksproxy reconnect`: the exit code and what it printed.
async fn command(env: &Env, control: &Arc<Control>, project: Option<&str>, name: &str) -> (i32, String, String) {
    let (io, out, err) = support::kept();
    let rest = [name.to_owned()];
    let taken = Reconnect {
        project,
        named: project.is_some(),
        rest: &rest,
    };
    let code = reconnect_command(&kinds_of(control), taken, env, &io)
        .await
        .expect("no usage error");
    (code, out.text(), err.text())
}

// The nonce of the entry that answers a call to `name` in the session of this project.
async fn nonce_behind(world: &World, project: &str, name: &str) -> String {
    let request = json!({"kind": "agn", "name": name, "input": "ping", "timeoutSeconds": 5});
    let options = CallOptions {
        word: Some("agn"),
        acks: true,
        leave: None,
    };
    let socket = socket_of(world, project, "call-sock");
    let text = ask_call(&socket, &request, Duration::from_secs(20), options)
        .await
        .answer
        .text;
    text.rsplit_once("reached ")
        .unwrap_or_else(|| panic!("{text}"))
        .1
        .to_owned()
}

fn reconnects_in(world: &World, project: &str) -> usize {
    let log = std::fs::read_to_string(world.state(&format!("p/{project}/logs/audit.log"))).expect("the log");
    log.lines().filter(|l| l.contains("\"target_reconnect\"")).count()
}

#[tokio::test(flavor = "multi_thread")]
async fn each_project_has_its_own_control_socket_and_a_name_of_both_needs_the_project() {
    let (world, env) = projects(vec![target("web1")], vec![target("web1")], &[]);
    let control: Arc<Control> = Arc::default();
    let run = many(&env, &control, false);
    for name in ["shop", "ops"] {
        run.shows(&format!("[{name}] Leave this running")).await;
        let socket = socket_of(&world, name, "ctl-sock");
        run.until("the control socket", |_| listens(&socket)).await;
    }
    let before = [
        nonce_behind(&world, "shop", "web1").await,
        nonce_behind(&world, "ops", "web1").await,
    ];
    assert_ne!(before[0], before[1]);
    let opens = control.get().opened.len();
    let both = "web1 is in more than one running project (ops, shop): add --project NAME\n";
    assert_eq!(
        command(&env, &control, None, "web1").await,
        (1, String::new(), both.into())
    );
    assert_eq!(control.get().opened.len(), opens, "nothing was opened");
    assert!(control.get().closed.is_empty(), "nothing was closed");
    assert_eq!([reconnects_in(&world, "shop"), reconnects_in(&world, "ops")], [0, 0]);

    let answer = command(&env, &control, Some("shop"), "web1").await;
    assert_eq!(answer, (0, "agn web1 UP\n".into(), String::new()));
    let now = [
        nonce_behind(&world, "shop", "web1").await,
        nonce_behind(&world, "ops", "web1").await,
    ];
    assert_ne!(now[0], before[0], "web1 of shop was opened again");
    assert_eq!(now[1], before[1], "web1 of ops was not touched");
    let closed: Vec<String> = control.get().closed.iter().map(|c| c.1.clone()).collect();
    assert_eq!(closed, [before[0].clone()]);
    assert_eq!([reconnects_in(&world, "shop"), reconnects_in(&world, "ops")], [1, 0]);
    let err = run.err.text();
    let reopen = |name: &str| {
        err.lines()
            .any(|l| l.contains(name) && l.contains("REOPEN") && l.ends_with(C12))
    };
    assert!(reopen("shop/web1") && !reopen("ops/web1"), "{err}");
    assert_eq!(run.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reconnect_that_waits_for_every_project_goes_on_once_the_one_that_cannot_open_is_left_out() {
    let mut refused = needing("o1");
    refused["tokenEnv"] = "AGN_VAR_TOKEN".into();
    let (world, env) = projects(vec![target("s1")], vec![refused], &[("AGN_VAR_TOKEN", "refused-value")]);
    let control: Arc<Control> = Arc::default();
    control.get().slow.insert("o1".into());
    let run = many(&env, &control, true);
    let socket = socket_of(&world, "shop", "ctl-sock");
    run.until("the control socket of shop", |_| listens(&socket)).await;
    let asked = socket.clone();
    let going = tokio::spawn(async move {
        let mut messages = Vec::new();
        let result = ask_control(&asked, "s1", |message| {
            if !matches!(message, Message::End(_)) {
                messages.push(message);
            }
            true
        })
        .await;
        (messages, result)
    });
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!run.out.text().contains("Leave this running"), "ops still opens");
    assert!(!going.is_finished(), "the reconnect waits");
    control.let_open();
    assert_eq!(going.await.expect("no panic"), up("s1"));
    run.shows("[shop] Leave this running").await;
    run.shows("Connect your agent (once): ksproxy mcp-template claude --all-projects\n")
        .await;
    let err = run.err.text();
    assert!(err.lines().any(|l| l == "[ops] nothing to open: left out"), "{err}");
    assert!(!err.contains("CLOSING"), "{err}");
    assert!(!exists(&socket_of(&world, "ops", "ctl-sock")));
    assert_eq!(run.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn two_starts_on_one_state_folder_have_their_own_control_sockets() {
    let (world, env) = projects(vec![target("s1")], vec![target("o1")], &[]);
    let control: Arc<Control> = Arc::default();
    let begin = |name: &str| {
        let kinds = kinds_of(&control);
        let all = StartOptions {
            all: true,
            ..StartOptions::default()
        };
        launch(&of(&env, name), all, plain(), move |host, _| host.kinds = kinds)
    };
    let (shop_run, ops_run) = (begin("shop"), begin("ops"));
    for (name, run) in [("shop", &shop_run), ("ops", &ops_run)] {
        run.shows("Leave this running").await;
        let socket = socket_of(&world, name, "ctl-sock");
        run.until("a control socket", |_| listens(&socket)).await;
    }
    let ask = async |name: &str, target: &str| {
        let mut messages = Vec::new();
        let result = ask_control(&socket_of(&world, name, "ctl-sock"), target, |message| {
            if !matches!(message, Message::End(_)) {
                messages.push(message);
            }
            true
        })
        .await;
        (messages, result)
    };
    let not = vec![Message::Error("o1 is not part of the running session".into())];
    assert_eq!(ask("shop", "o1").await, (not, Asked::End(false)));
    assert_eq!(ask("ops", "o1").await, up("o1"));
    assert_eq!(
        command(&env, &control, None, "s1").await,
        (0, "agn s1 UP\n".into(), String::new())
    );

    assert_eq!(shop_run.stop().await.0, Ok(0));
    assert!(!exists(&socket_of(&world, "shop", "ctl-sock")));
    assert_eq!(ask("shop", "s1").await, (Vec::new(), Asked::Refused));
    let nonce = nonce_behind(&world, "ops", "o1").await;
    assert_eq!(
        command(&env, &control, None, "o1").await,
        (0, "agn o1 UP\n".into(), String::new())
    );
    assert_ne!(nonce_behind(&world, "ops", "o1").await, nonce);
    let gone = "no running session has a target named s1\n";
    assert_eq!(
        command(&env, &control, None, "s1").await,
        (1, String::new(), gone.into())
    );
    let mut closed: Vec<String> = control.get().closed.iter().map(|c| c.0.clone()).collect();
    closed.sort();
    assert_eq!(closed, ["o1", "o1", "s1", "s1"]);
    assert_eq!(ops_run.stop().await.0, Ok(0));
}
