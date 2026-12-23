//! test/reconnect-start.test.js: the slots of start, the one writer of the session record, and reconnect over the control
//! socket, with the test-only kind agn.

#[path = "support/again_kind.rs"]
mod again_kind;
#[path = "support/fake.rs"]
mod fake;
#[path = "support/session.rs"]
mod session;
mod support;
#[path = "support/term.rs"]
mod term;

use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::sync::Arc;
use std::time::Duration;

use again_kind::{Again, Control, REFUSED};
use ksp_base::broker::Answer;
use ksp_base::traits::{CallOptions, Kinds};
use ksp_base::{Env, js};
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
    Run { world, control, term }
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
        self.term.until("the control socket", |_| exists(&socket)).await;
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
        .filter(|l| l.contains(" a1 ") && l.contains("DOWN") && l.ends_with(REFUSED))
        .count();
    assert_eq!(down, 1);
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
    let mode = std::fs::metadata(run.world.state("s/ctl-sock"))
        .expect("the socket")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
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
    assert!(
        lines[1].contains(" UP ") && lines[1].ends_with("the a1 box, 1 rule"),
        "{said}"
    );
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
