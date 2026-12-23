//! test/call-start.test.js: a call_start entry is written just before an allowed call runs, with a callId that the
//! entry ending the call carries too, so that a call cut off by a killed ksproxy still has a line in the audit log.
//! The direct path runs on a session written by hand, the brokered path is `answer_call` with a stand-in kind.
//!
//! Not here: how `ksproxy log` and `ksproxy status` show these entries (the line itself is among the recorded answers
//! of the part wire; the two commands are of the part commands); a result whose exit code or status is of another type,
//! and a hidden form that is no text, which cannot be made.

#[path = "support/fake.rs"]
mod fake;
#[path = "said_support/mod.rs"]
mod said_support;
#[path = "support/session.rs"]
mod session;
mod support;

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use ksp_agent::tools::{BrokerContext, CallContext, OpenState, OpenTarget, Review, answer_call, call_tool};
use ksp_base::allowlist::{Allow, Decision, decide, tokenize_ssh_command};
use ksp_base::broker::CallAnswer;
use ksp_base::checks::Checked;
use ksp_base::rules_id::rules_id;
use ksp_base::traits::{
    Boxed, CallCtx, CallOptions, Certainty, CheckCtx, Decided, Detail, Kind, Kinds, Names, OpenCtx, OpenFailed, Opened,
    Performed, RecordCtx, Reviewed, SessionLink, Stop, Tool, ValidateCtx,
};
use ksp_base::{Env, Object, js};
use serde_json::{Value, json};
use tokio::sync::watch;

use said_support::*;
use session::World;

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The reviewer of the direct path: what the test says it answers.
struct Reviewer(Reviewed);

impl SessionLink for Reviewer {
    fn call<'a>(&'a self, _: &'a str, _: &'a Value, _: Duration, _: CallOptions<'a>) -> Boxed<'a, CallAnswer> {
        unreachable!("no brokered call on the direct path")
    }
    fn review<'a>(&'a self, _: &'a str, _: &'a Value, _: Duration, _: Option<Stop>) -> Boxed<'a, Reviewed> {
        let answer = self.0.clone();
        Box::pin(async move { answer })
    }
}

fn no_review() -> Reviewer {
    Reviewer(Reviewed::Not {
        short: "model refused: no".to_owned(),
    })
}

fn call_id(entry: &Value) -> String {
    let id = js::to_text(&entry["callId"]);
    assert!(
        id.len() == 16 && id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
        "{id}"
    );
    id
}

// The entry without its time, and its keys in order.
fn timeless(entry: &Value) -> (Value, Vec<String>) {
    let mut entry = entry.clone();
    let object = entry.as_object_mut().expect("an entry");
    let keys = object.keys().cloned().collect();
    object.shift_remove("ts");
    (entry, keys)
}

fn id_of(kind: &str, allow: &[&str]) -> String {
    rules_id(kind, Some(&json!(allow)), Some(&json!([]))).expect("an id")
}

fn script(folder: &str, name: &str, text: &str) {
    use std::os::unix::fs::PermissionsExt;
    let file = format!("{folder}/{name}");
    ksp_base::started::spawn_alone(|| {
        std::fs::write(&file, format!("#!/bin/sh\n{text}\n")).expect("written");
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).expect("set");
    });
}

struct Direct {
    world: World,
    cwd: String,
}

// Two local targets in a session written by hand: infra runs two programs, checked is reviewed.
fn direct() -> Direct {
    let world = world(json!({}));
    let cwd = world.folder.at("work");
    std::fs::create_dir_all(&cwd).expect("the folder");
    let logs = world.state("logs");
    ksp_base::paths::ensure_dir(&logs).expect("the folder");
    let session = world.state("session");
    ksp_base::paths::ensure_dir(&session).expect("the folder");
    // Prints the last entry of the audit log as it is while the program runs.
    script(&cwd, "started.sh", &format!("tail -n 1 '{logs}/audit.log'"));
    // Runs until the file go appears in its folder, at most 20 s.
    script(
        &cwd,
        "wait.sh",
        "i=0; while [ ! -e go ]; do i=$((i+1)); [ $i -gt 1000 ] && exit 1; sleep 0.02; done",
    );
    let local = |name: &str, more: Value| {
        let mut target = json!({"kind": "local", "name": name, "description": "", "cwd": cwd, "path": "/usr/bin:/bin",
            "protected": [], "state": "up"});
        for (key, value) in more.as_object().cloned().unwrap_or_default() {
            target[&key] = value;
        }
        target
    };
    let record = json!({"version": 1, "pid": std::process::id(), "startedAt": "2026-11-20T00:00:00.000Z",
    "targets": [
        local("infra", json!({"allow": ["./started.sh", "./wait.sh"]})),
        local("checked", json!({"allow": [], "review": true, "programs": ["ls"]})),
    ]});
    ksp_base::session::write_session(&session, &record).expect("written");
    Direct { world, cwd }
}

impl Direct {
    async fn call(
        &self,
        link: &Reviewer,
        target: &str,
        command: Value,
        origin: Option<Value>,
        said: &(dyn Fn(&str) + Send + Sync),
    ) -> (bool, String) {
        let kinds = ksp_kinds::all();
        let mut ctx = CallContext::new(&kinds, link, &self.world.env, said, &ksp_wire::listen_status::key_file);
        ctx.origin = origin.and_then(|origin| origin.as_object().cloned());
        let args = json!({"target": target, "command": command});
        let answer = call_tool("local_exec", &args, &ctx).await;
        (answer.is_error, answer.text)
    }

    async fn run(&self, command: &str) -> (bool, String) {
        self.call(&no_review(), "infra", command.into(), None, &|_| {}).await
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_direct_path_writes_call_start_before_the_program_runs_with_the_call_id_of_the_end() {
    let direct = direct();
    let (failed, text) = direct.run("./started.sh").await;
    assert!(!failed, "{text}");
    let seen = text.split_once("--- stdout ---\n").expect("an output").1;
    let seen = js::parse(seen).expect("JSON");
    let log = direct.world.log();
    assert_eq!(log.len(), 2);
    let (start, end) = (&log[0], &log[1]);
    assert_eq!(&seen, start);
    let (without, keys) = timeless(start);
    assert_eq!(
        keys,
        [
            "ts",
            "event",
            "tool",
            "kind",
            "target",
            "command",
            "ruleAt",
            "rulesVersion",
            "callId",
            "decision"
        ]
    );
    assert_eq!(
        without,
        json!({"event": "call_start", "tool": "local_exec", "kind": "loc", "target": "infra",
            "command": "./started.sh", "ruleAt": "allow[0]",
            "rulesVersion": id_of("local", &["./started.sh", "./wait.sh"]), "callId": call_id(start),
            "decision": "allowed"})
    );
    assert_eq!(
        (&end["event"], &end["decision"], &end["exitCode"]),
        (&json!("call"), &json!("allowed"), &json!(0))
    );
    assert_eq!(end["callId"], start["callId"]);
    direct.run("./started.sh").await;
    assert_ne!(call_id(&direct.world.log()[2]), call_id(start));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_call_on_the_direct_path_writes_no_call_start_but_has_a_call_id_of_its_own() {
    let direct = direct();
    assert!(direct.run("./other.sh").await.0);
    let link = no_review();
    assert!(direct.call(&link, "infra", 5.into(), None, &|_| {}).await.0);
    assert!(direct.call(&link, "checked", "ls".into(), None, &|_| {}).await.0);
    let log = direct.world.log();
    let of: Vec<[String; 2]> = log
        .iter()
        .map(|e| [&e["event"], &e["decision"]].map(js::to_text))
        .collect();
    assert_eq!(
        of,
        [
            ["call", "refused"].map(str::to_owned),
            ["call", "refused"].map(str::to_owned),
            ["call", "refused"].map(str::to_owned)
        ]
    );
    let mut ids: Vec<String> = log.iter().map(call_id).collect();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), 3, "each call has its own");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_call_start_of_the_direct_path_has_the_review_the_address_and_the_client() {
    let direct = direct();
    let link = Reviewer(Reviewed::Approved {
        certainty: Certainty::Sure,
        reason: "lists a folder".to_owned(),
    });
    let origin = json!({"from": "192.0.2.7", "client": "claude-code"});
    let (failed, text) = direct.call(&link, "checked", "ls".into(), Some(origin), &|_| {}).await;
    assert!(!failed, "{text}");
    let log = direct.world.log();
    let (start, end) = (&log[0], &log[1]);
    assert_eq!(
        timeless(start).0,
        json!({"event": "call_start", "tool": "local_exec", "kind": "loc", "target": "checked", "command": "ls",
            "from": "192.0.2.7", "client": "claude-code", "ruleAt": "review", "rulesVersion": id_of("local", &[]),
            "callId": call_id(start), "decision": "allowed",
            "review": {"certainty": "sure", "reason": "lists a folder"}})
    );
    assert_eq!(end["callId"], start["callId"]);
    assert_eq!(end["review"], start["review"]);
    assert_eq!(end["from"], "192.0.2.7");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_start_that_cannot_be_written_is_said_as_any_entry_and_the_call_still_runs() {
    let direct = direct();
    std::fs::create_dir_all(direct.world.state("logs/audit.log")).expect("the folder");
    std::fs::write(format!("{}/go", direct.cwd), "").expect("written");
    let said = Mutex::new(Vec::<String>::new());
    let keep = |line: &str| lock(&said).push(line.to_owned());
    let answer = direct
        .call(&no_review(), "infra", "./wait.sh".into(), None, &keep)
        .await;
    assert_eq!(answer, (false, "exit code: 0".to_owned()));
    let said = lock(&said);
    assert_eq!(said.len(), 2, "{said:?}");
    for line in said.iter() {
        assert!(
            line.starts_with("ksproxy: could not write audit log: ") && line.contains("EISDIR"),
            "{line}"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_direct_call_that_has_not_ended_has_its_call_start_only() {
    let direct = Arc::new(direct());
    let running = {
        let direct = direct.clone();
        tokio::spawn(async move { direct.run("./wait.sh").await })
    };
    until("the call_start entry", || direct.world.log().len() == 1).await;
    assert_eq!(direct.world.log()[0]["event"], "call_start");
    std::fs::write(format!("{}/go", direct.cwd), "").expect("written");
    let (failed, text) = running.await.expect("the call");
    assert!(!failed, "{text}");
    let log = direct.world.log();
    assert_eq!(log[1]["callId"], log[0]["callId"]);
}

// --- The brokered path ---

type Perform = Box<dyn FnMut() -> Option<Result<Performed, String>> + Send>;

#[derive(Default)]
struct Steer {
    /// What perform does; None of its answer: the call never ends.
    perform: Mutex<Option<Perform>>,
    forms_panic: std::sync::atomic::AtomicBool,
    decision: Mutex<Option<String>>,
}

struct Probe(Arc<Steer>);

impl Kind for Probe {
    fn names(&self) -> &'static Names {
        &Names {
            key: "startprobe",
            flag: Some("startprobe"),
            label: "stp",
            word: "probe",
            noun: "probe target",
            count_noun: "probe target(s)",
        }
    }
    fn tool(&self) -> &'static Tool {
        &Tool {
            name: "startprobe_exec",
            name_key: "target",
            detail_key: "command",
            detail: Detail::Text,
        }
    }
    fn definition(&self) -> Value {
        json!({})
    }
    fn tool_bullet(&self) -> &'static str {
        ""
    }
    fn sample(&self) -> Vec<Object> {
        Vec::new()
    }
    fn validate(&self, entry: &Object, _: &str, _: &mut ValidateCtx<'_>) -> Checked<Object> {
        Ok(entry.clone())
    }
    fn opening_message(&self, _: &Object, _: Option<&str>) -> String {
        String::new()
    }
    fn open<'a>(&'a self, _: &'a Object, _: OpenCtx<'a>) -> Boxed<'a, Result<Opened, OpenFailed>> {
        Box::pin(async { Err(OpenFailed::from("not opened here".to_owned())) })
    }
    fn record(&self, _: &Opened, _: &RecordCtx<'_>) -> Object {
        Object::new()
    }
    fn down_message(&self, _: &Object, _: &str, _: &Opened) -> String {
        String::new()
    }
    fn back_message(&self) -> &'static str {
        ""
    }
    fn brokered(&self) -> bool {
        true
    }
    fn probe<'a>(&'a self, _: &'a Object, _: CheckCtx<'a>) -> Boxed<'a, Option<String>> {
        Box::pin(async { None })
    }
    fn agent_section(&self, _: &Object) -> String {
        String::new()
    }
    fn decide(&self, target: &Object, input: &Value, _: &Env) -> Decided {
        let words = match tokenize_ssh_command(&js::to_text(input)) {
            Ok(words) => words,
            Err(error) => return error.into(),
        };
        let allow = target.get("allow").map(Allow::read).and_then(Result::ok);
        let mut ruled = decide(&words, &allow.unwrap_or_else(|| Allow::Rules(Vec::new())));
        if let Some(rule) = lock(&self.0.decision).clone() {
            ruled = Decision::Allowed { rule, trace: None };
        }
        Decided {
            argv: Some(words),
            ..ruled.into()
        }
    }
    fn hidden_forms(&self, _: &Object, _: &Env) -> Vec<String> {
        assert!(
            !self.0.forms_panic.load(std::sync::atomic::Ordering::SeqCst),
            "no forms"
        );
        Vec::new()
    }
    fn perform<'a>(&'a self, _: &'a Object, _: &'a Decided, _: CallCtx<'a>) -> Boxed<'a, Result<Performed, String>> {
        let done = lock(&self.0.perform).as_mut().and_then(|perform| perform());
        Box::pin(async move {
            match done {
                Some(done) => done,
                None => std::future::pending().await,
            }
        })
    }
}

fn ran(exit_code: i32, http_status: Option<u16>) -> Performed {
    Performed {
        exit_code: Some(exit_code),
        stdout: "ran".to_owned(),
        http_status,
        ..Performed::default()
    }
}

struct Brokered {
    world: World,
    steer: Arc<Steer>,
    kinds: Kinds,
    stop: watch::Sender<bool>,
}

const ALLOW: [&str; 2] = ["show", "slow"];

fn record() -> Value {
    json!({"kind": "startprobe", "name": "p1", "allow": ALLOW, "review": true})
}

fn brokered() -> Brokered {
    let world = world(json!({}));
    ksp_base::paths::ensure_dir(&world.state("logs")).expect("the folder");
    let steer = Arc::new(Steer::default());
    let kinds = Kinds(vec![Arc::new(Probe(steer.clone()))]);
    let made = Brokered {
        world,
        steer,
        kinds,
        stop: watch::Sender::new(false),
    };
    made.performs(|| Some(Ok(ran(0, None))));
    made
}

impl Brokered {
    fn performs(&self, perform: impl FnMut() -> Option<Result<Performed, String>> + Send + 'static) {
        *lock(&self.steer.perform) = Some(Box::new(perform));
    }

    async fn ask(&self, input: &str, reviewed: Reviewed, origin: Option<Value>) -> (bool, String) {
        let review: Box<Review> = Box::new(move |_| {
            let answer = reviewed.clone();
            Box::pin(async move { answer })
        });
        let session = json!({"targets": [record()]});
        let ctx = BrokerContext {
            kinds: &self.kinds,
            session: &session,
            env: &self.world.env,
            signal: self.stop.subscribe(),
            review: &*review,
            stderr: &|_| {},
            platform: ksp_base::paths::PLATFORM,
            key_file: &ksp_wire::listen_status::key_file,
        };
        let open = Arc::new(OpenTarget {
            target: record().as_object().expect("a target").clone(),
            secrets: [("TOK".to_owned(), "pw-Zq9X7kLm4R2tV8nB".to_owned())].into(),
            opened: Arc::new(Opened::default()),
            running: None,
            cut: None,
        });
        let mut request = json!({"kind": "startprobe", "name": "p1", "input": input, "timeoutSeconds": 30});
        if let Some(origin) = origin {
            request["origin"] = origin;
        }
        let answer = answer_call(&request, |_| Some(OpenState::Open(open.clone())), &ctx).await;
        (answer.is_error, answer.text)
    }

    async fn plain(&self, input: &str) -> (bool, String) {
        let refuses = Reviewed::Not { short: "no".to_owned() };
        self.ask(input, refuses, None).await
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_decision_that_names_no_rule_of_the_target_gives_entries_with_a_version_and_no_place() {
    let made = brokered();
    *lock(&made.steer.decision) = Some("not a rule of the target".to_owned());
    let (failed, text) = made.plain("show").await;
    assert!(!failed, "{text}");
    for entry in made.world.log() {
        assert!(entry.get("ruleAt").is_none() && entry.get("rule").is_none(), "{entry}");
        assert_eq!(entry["rulesVersion"], id_of("startprobe", &ALLOW).as_str());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_brokered_path_writes_call_start_before_perform_with_the_call_id_of_the_end() {
    let made = brokered();
    let seen: Arc<Mutex<Option<Value>>> = Arc::default();
    let (keeps, log) = (seen.clone(), made.world.state("logs/audit.log"));
    made.performs(move || {
        let text = std::fs::read_to_string(&log).unwrap_or_default();
        *lock(&keeps) = text.lines().last().and_then(|line| js::parse(line).ok());
        Some(Ok(ran(0, None)))
    });
    let (failed, text) = made.plain("show").await;
    assert!(!failed, "{text}");
    let log = made.world.log();
    assert_eq!(log.len(), 2);
    let (start, end) = (&log[0], &log[1]);
    assert_eq!(lock(&seen).as_ref(), Some(start));
    assert_eq!(
        timeless(start).0,
        json!({"event": "call_start", "tool": "startprobe_exec", "kind": "stp", "target": "p1", "command": "show",
            "ruleAt": "allow[0]", "rulesVersion": id_of("startprobe", &ALLOW), "callId": call_id(start),
            "decision": "allowed"})
    );
    assert_eq!((&end["event"], &end["decision"]), (&json!("call"), &json!("allowed")));
    assert_eq!(end["callId"], start["callId"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_end_entry_carries_the_http_status_of_a_result_from_100_to_599_and_no_other() {
    let made = brokered();
    for status in [100, 200, 201, 404, 500, 599] {
        made.performs(move || Some(Ok(ran(i32::from(status >= 300), Some(status)))));
        made.plain("show").await;
        assert_eq!(made.world.log().last().expect("an entry")["httpStatus"], status);
    }
    for status in [Some(99), Some(600), None] {
        made.performs(move || Some(Ok(ran(1, status))));
        let (_, text) = made.plain("show").await;
        assert!(
            made.world.log().last().expect("an entry").get("httpStatus").is_none(),
            "{status:?}"
        );
        assert!(text.starts_with("exit code: 1\n"), "{text}");
    }
}

fn shown(log: &[Value], keys: &[&str]) -> Vec<String> {
    let of = |e: &Value| {
        let words: Vec<String> = keys
            .iter()
            .map(|key| e.get(*key).map(js::to_text).unwrap_or_default())
            .collect();
        words.join("/")
    };
    log.iter().map(of).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_brokered_call_or_one_stopped_before_it_ran_writes_no_call_start() {
    let made = brokered();
    made.plain("write x").await;
    made.stop.send_replace(true);
    made.plain("show").await;
    made.stop.send_replace(false);
    made.steer.forms_panic.store(true, std::sync::atomic::Ordering::SeqCst);
    let (_, text) = made.plain("show").await;
    assert!(text.starts_with("REFUSED (probe p1): "), "{text}");
    let log = made.world.log();
    assert_eq!(
        shown(&log, &["event", "short"]),
        ["call/no", "call/session stopped", "call/call failed"]
    );
    let mut ids: Vec<String> = log.iter().map(call_id).collect();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), 3, "each call has its own");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_call_start_of_the_brokered_path_has_the_review_the_address_and_the_client() {
    let made = brokered();
    let approved = Reviewed::Approved {
        certainty: Certainty::Likely,
        reason: "only reads".to_owned(),
    };
    let origin = json!({"from": "192.0.2.8", "client": "codex"});
    let (failed, text) = made.ask("peek", approved, Some(origin)).await;
    assert!(!failed, "{text}");
    let log = made.world.log();
    let (start, end) = (&log[0], &log[1]);
    assert_eq!(
        timeless(start).0,
        json!({"event": "call_start", "tool": "startprobe_exec", "kind": "stp", "target": "p1", "command": "peek",
            "from": "192.0.2.8", "client": "codex", "ruleAt": "review",
            "rulesVersion": id_of("startprobe", &ALLOW), "callId": call_id(start), "decision": "allowed",
            "review": {"certainty": "likely", "reason": "only reads"}})
    );
    assert_eq!(end["callId"], start["callId"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_brokered_call_refused_after_it_started_carries_the_call_id_of_its_call_start() {
    let made = brokered();
    made.performs(|| Some(Err("broken".to_owned())));
    made.plain("show").await;
    made.performs(|| panic!("broken"));
    made.plain("show").await;
    let stop = made.stop.clone();
    made.performs(move || {
        stop.send_replace(true);
        None
    });
    made.plain("show").await;
    let log = made.world.log();
    assert_eq!(
        shown(&log, &["event", "decision", "short"]),
        [
            "call_start/allowed/",
            "call/refused/call failed",
            "call_start/allowed/",
            "call/refused/call failed",
            "call_start/allowed/",
            "call/refused/session stopped",
        ]
    );
    assert_eq!(log[5]["reason"], "the session stopped during the call");
    let ids: Vec<String> = log.iter().map(call_id).collect();
    assert!(ids[0] == ids[1] && ids[2] == ids[3] && ids[4] == ids[5], "{ids:?}");
    assert!(ids[0] != ids[2] && ids[2] != ids[4] && ids[0] != ids[4], "{ids:?}");
}
