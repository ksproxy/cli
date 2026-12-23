//! test/reconnect-review.test.js: the review of a target after a reconnect, and the audit entry of a reconnect, through
//! start itself with the stand-in kind `agn` and a reviewer on 127.0.0.1.

#[path = "support/fake.rs"]
mod fake;
#[path = "reconnect_support/mod.rs"]
mod reconnect;
#[path = "support/session.rs"]
mod session;
mod support;

use std::sync::Arc;

use ksp_base::broker::Answer;
use ksp_base::traits::{CallOptions, Kinds, Reviewed, SessionLink};
use ksp_base::{Env, js, paths};
use ksp_start::start::Host;
use ksp_wire::control::Asked;
use ksp_wire::log_format::{Format, LineOptions, LogPrinter, PrinterOptions};
use reconnect::again::{Control, lock};
use reconnect::*;
use serde_json::{Value, json};
use session::{Running, World};

const KEY: &str = "review-key-k7q2m";
const OTHER_KEY: &str = "other-key-p3x8";
const C12: &str = "the owner asked to connect this target again";
const C15: &str = "review is off: the review service is not running";
const CALLS_OFF: &str = "calls are off: could not start the call service";
const C13: &str = "this target is being connected again by the owner; try again in a moment";

fn c16(reviewer: &str) -> String {
    format!("review is off: the running start holds no key of the reviewer {reviewer}")
}

struct Set {
    world: World,
    env: Env,
    reviewer: Reviewer,
    made: Arc<Control>,
    kinds: Arc<Kinds>,
}

// Four reviewers of one stand-in: r1 with the key KEY, r2 whose variable is not set, r3 that needs no key, and r4 with
// the key OTHER_KEY, which start looks up only when a target of r4 opens at its begin.
fn set(targets: Value, more: &[(&str, &str)]) -> Set {
    let reviewer = reviewer();
    let of = |key: Option<&str>| {
        let mut one = json!({"baseUrl": reviewer.base_url, "model": "test-model"});
        if let Some(key) = key {
            one["keyEnv"] = key.into();
        }
        one
    };
    let reviewers = json!({"r1": of(Some("AGN_REVIEW_KEY")), "r2": of(Some("AGN_MISSING_KEY")), "r3": of(None),
        "r4": of(Some("AGN_OTHER_KEY"))});
    let world = world(targets, json!({"reviewers": reviewers}));
    let mut vars = vec![("AGN_REVIEW_KEY", KEY), ("AGN_OTHER_KEY", OTHER_KEY)];
    vars.extend_from_slice(more);
    let mut env = environment(&world, &vars);
    env.remove("AGN_MISSING_KEY");
    let made = Arc::new(Control::default());
    let kinds = kinds(&made);
    Set {
        world,
        env,
        reviewer,
        made,
        kinds,
    }
}

impl Set {
    async fn begin(&self, adjust: impl FnOnce(&mut Host)) -> Running {
        let run = begin(&self.kinds, &self.env, adjust);
        ready_all(&run, &self.env).await;
        run
    }

    fn record(&self, name: &str) -> Value {
        let session = session_of(&self.env);
        let targets = session["targets"].as_array().expect("targets");
        targets.iter().find(|t| t["name"] == name).expect("a record").clone()
    }

    fn reviews(&self) -> Vec<(String, Option<bool>)> {
        let session = session_of(&self.env);
        let targets = session["targets"].as_array().expect("targets").iter();
        targets
            .map(|t| (js::to_text(&t["name"]), t.get("review").and_then(Value::as_bool)))
            .collect()
    }

    async fn call(&self, name: &str, input: &str) -> Answer {
        let socket = paths::call_socket_path(&self.env).expect("the socket");
        let request = json!({"kind": "agn", "name": name, "input": input, "timeoutSeconds": 5});
        let options = CallOptions {
            word: Some("agn"),
            ..CallOptions::default()
        };
        let wait = std::time::Duration::from_secs(20);
        ksp_wire::broker::Link
            .call(&socket, &request, wait, options)
            .await
            .answer
    }

    fn reached(&self, name: &str) -> Answer {
        Answer {
            text: format!("exit code: 0\n--- stdout ---\n{name} reached {}", self.made.nonce(name)),
            is_error: false,
        }
    }

    // The authorization of each request of the reviewer, with one part of what it was asked about.
    fn asked(&self, part: impl Fn(&Value) -> Value) -> Vec<(Option<String>, Value)> {
        let seen = lock(&self.reviewer.seen);
        let subject = |body: &Value| js::parse(body["messages"][1]["content"].as_str().expect("a text")).expect("JSON");
        seen.iter()
            .map(|(key, body)| (key.clone(), part(&subject(body))))
            .collect()
    }

    // The key never leaves start: not in a line, an audit entry or a file of the session folder.
    fn key_nowhere(&self, run: &Running) {
        let dir = paths::session_dir(&self.env).expect("the folder");
        let log = paths::audit_log_path(&self.env).expect("the log");
        let mut texts = vec![
            run.out.text(),
            run.err.text(),
            std::fs::read_to_string(log).expect("the log"),
        ];
        for entry in std::fs::read_dir(dir).expect("the folder") {
            let path = entry.expect("an entry").path();
            if path.is_file() {
                texts.push(String::from_utf8_lossy(&std::fs::read(path).expect("read")).into_owned());
            }
        }
        for text in texts {
            assert!(!text.contains(KEY) && !text.contains(OTHER_KEY), "a key was written");
        }
    }
}

fn reviewed(name: &str, reviewer: &str, needs: bool) -> Value {
    let mut one = target(name);
    one["review"] = json!({"reviewer": reviewer, "policy": "only reads"});
    if needs {
        one["tokenEnv"] = "AGN_TWO_VALUE".into();
        one["needs"] = true.into();
    }
    one
}

async fn call_ok(env: &Env, name: &str) {
    assert_eq!(reconnect(env, name).await, up(name));
}

// The lines that start wrote to stderr from `from` on.
fn lines_from(run: &Running, from: usize) -> Vec<String> {
    rows(&run.err.text()[from..])
}

// The lines of one reconnect in the terminal of start: REOPEN, the result UP, then what follows it.
fn reopened(name: &str, rest: &[&str]) -> Vec<String> {
    let mut lines = vec![
        format!("agn {name} REOPEN {C12}"),
        format!("agn {name} UP the {name} box, 1 rule"),
    ];
    lines.extend(rest.iter().map(|line| (*line).to_owned()));
    lines
}

fn wait_for_the_open(set: &Set, name: &str) -> impl Future<Output = ()> {
    let made = set.made.clone();
    let name = name.to_owned();
    async move {
        until("the open to wait", || {
            !lock(&made.slow).contains(&name) && made.open.waiting() == 1
        })
        .await
    }
}

fn asking(env: &Env, name: &str) -> tokio::task::JoinHandle<(Vec<Said>, Asked)> {
    let (env, name) = (env.clone(), name.to_owned());
    tokio::spawn(async move { reconnect(&env, &name).await })
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reviewed_target_keeps_its_review_after_a_reconnect() {
    let set = set(json!([reviewed("a1", "r1", false)]), &[]);
    let run = set.begin(|_| {}).await;
    assert_eq!(set.record("a1")["review"], true);
    let from = run.err.text().len();
    call_ok(&set.env, "a1").await;
    run.said("accepts sure").await;
    assert_eq!(
        lines_from(&run, from),
        reopened("a1", &["agn a1 REVIEW reviewer r1, accepts sure"])
    );
    assert_eq!(set.record("a1")["review"], true);
    // The reviewer says no: the call is refused; then yes: the call runs on the new entry. Each one asked the reviewer.
    *lock(&set.reviewer.verdict) = "deny";
    let refused = set.call("a1", "pong").await;
    assert!(refused.is_error);
    assert!(
        refused.text.starts_with("REFUSED (agn a1): ") && refused.text.ends_with("The reviewer did not approve it."),
        "{}",
        refused.text
    );
    *lock(&set.reviewer.verdict) = "allow";
    assert_eq!(set.call("a1", "pang").await, set.reached("a1"));
    let key = Some(format!("Bearer {KEY}"));
    let commands = set.asked(|subject| subject["command"].clone());
    assert_eq!(commands, [(key.clone(), json!(["pong"])), (key, json!(["pang"]))]);
    set.key_nowhere(&run);
    assert_eq!(run.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_target_skipped_while_no_target_had_review_says_review_is_off_as_its_result() {
    let set = set(
        json!([reviewed("a1", "r1", true), target("a2")]),
        &[("AGN_TWO_VALUE", "bad-value")],
    );
    let run = set.begin(|_| {}).await;
    let review = paths::review_socket_path(&set.env).expect("the socket");
    assert!(std::fs::metadata(review).is_err(), "no review service runs");
    *lock(&set.made.good) = "bad-value".into();
    let from = run.err.text().len();
    assert_eq!(reconnect(&set.env, "a1").await, warned("a1", &[C15]));
    assert_eq!(lines_from(&run, from), reopened("a1", &[&format!("agn a1 WARN {C15}")]));
    let audit = audit_of(&set.env);
    let mut last = audit.iter().rfind(|e| e["target"] == "a1").expect("an entry").clone();
    assert!(last.as_object_mut().expect("an entry").shift_remove("ts").is_some());
    assert_eq!(
        last,
        json!({"event": "target_warn", "kind": "agn", "target": "a1", "message": C15})
    );
    assert!(set.record("a1").get("review").is_none());
    // A call outside the rules is refused by them, and no reviewer is asked.
    let refused = set.call("a1", "pong").await;
    assert!(
        refused.text.starts_with("REFUSED (agn a1)") && !refused.text.contains("reviewer"),
        "{}",
        refused.text
    );
    assert_eq!(set.call("a1", "ping").await, set.reached("a1"));
    assert!(lock(&set.reviewer.seen).is_empty());
    assert_eq!(run.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_review_service_that_could_not_start_leaves_review_off_at_a_reconnect() {
    let set = set(json!([reviewed("a1", "r1", false)]), &[]);
    let run = set
        .begin(|host| host.hooks.fail_review = Some("no review socket".into()))
        .await;
    assert!(
        has_row(
            &run.err.text(),
            "agn WARN a1 review is off: could not start the review service"
        ),
        "{}",
        run.err.text()
    );
    let from = run.err.text().len();
    assert_eq!(reconnect(&set.env, "a1").await, warned("a1", &[C15]));
    assert_eq!(lines_from(&run, from), reopened("a1", &[&format!("agn a1 WARN {C15}")]));
    assert!(set.record("a1").get("review").is_none());
    assert_eq!(run.stop().await.0, Ok(0));
}

// The service runs for a0, reviewed by r1. k1 to k3 are skipped at start: no key of theirs is looked up then; k4 opens
// at start, but the key of its reviewer r2 is not set.
#[tokio::test(flavor = "multi_thread")]
async fn the_key_of_the_reviewer_at_a_reconnect_is_the_one_that_the_begin_gave() {
    let targets = json!([
        reviewed("a0", "r1", false),
        reviewed("k1", "r1", true),
        reviewed("k2", "r3", true),
        reviewed("k3", "r4", true),
        reviewed("k4", "r2", false)
    ]);
    let set = set(targets, &[("AGN_TWO_VALUE", "bad-value")]);
    let run = set.begin(|_| {}).await;
    assert!(
        has_row(&run.err.text(), "agn WARN k4 review is off: AGN_MISSING_KEY is not set"),
        "{}",
        run.err.text()
    );
    assert_eq!(set.reviews(), [("a0".into(), Some(true)), ("k4".into(), None)]);
    *lock(&set.made.good) = "bad-value".into();
    let outcome = async |name: &str, texts: &[&str]| {
        let from = run.err.text().len();
        let want = if texts.is_empty() {
            up(name)
        } else {
            warned(name, texts)
        };
        assert_eq!(reconnect(&set.env, name).await, want);
        lines_from(&run, from)
    };
    // An entry of reviewerKeys with a value: review on with that key. A reviewer without keyEnv: review on, no key.
    assert_eq!(
        outcome("k1", &[]).await,
        reopened("k1", &["agn k1 REVIEW reviewer r1, accepts sure"])
    );
    assert_eq!(
        outcome("k2", &[]).await,
        reopened("k2", &["agn k2 REVIEW reviewer r3, accepts sure"])
    );
    // No entry: the key of r4 was never looked up, though its variable is set; it is not looked up now.
    assert_eq!(
        outcome("k3", &[&c16("r4")]).await,
        reopened("k3", &[&format!("agn k3 WARN {}", c16("r4"))])
    );
    // An entry with the error of the lookup at the begin.
    assert_eq!(
        outcome("k4", &[&c16("r2")]).await,
        reopened("k4", &[&format!("agn k4 WARN {}", c16("r2"))])
    );
    let want = [
        ("a0", Some(true)),
        ("k1", Some(true)),
        ("k2", Some(true)),
        ("k3", None),
        ("k4", None),
    ];
    assert_eq!(set.reviews(), want.map(|(name, on)| (name.to_owned(), on)));
    for name in ["k1", "k2", "k3", "k4"] {
        assert_eq!(
            set.call(name, "pong").await.is_error,
            !["k1", "k2"].contains(&name),
            "{name}"
        );
    }
    let names = set.asked(|subject| subject["target"]["name"].clone());
    assert_eq!(
        names,
        [(Some(format!("Bearer {KEY}")), json!("k1")), (None, json!("k2"))]
    );
    set.key_nowhere(&run);
    assert_eq!(run.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_entry_of_review_is_out_while_a_reconnect_runs_and_after_it_failed() {
    let set = set(json!([reviewed("a1", "r1", true)]), &[("AGN_TWO_VALUE", "good-value")]);
    let run = set.begin(|_| {}).await;
    let socket = paths::review_socket_path(&set.env).expect("the socket");
    let review = async |word: &str| {
        let subject = json!({"kind": "agn", "name": "a1", "argv": [word]});
        ksp_wire::broker::Link
            .review(&socket, &subject, std::time::Duration::from_secs(20), None)
            .await
    };
    let allowed = |reviewed: &Reviewed| matches!(reviewed, Reviewed::Approved { .. });
    let unavailable =
        |reviewed: &Reviewed| matches!(reviewed, Reviewed::Not { short } if short == "review not available");
    assert!(allowed(&review("pong").await));
    // While the open of the reconnect waits, the service has no entry for a1.
    lock(&set.made.slow).insert("a1".into());
    let pending = asking(&set.env, "a1");
    wait_for_the_open(&set, "a1").await;
    assert!(unavailable(&review("pang").await));
    set.made.open.let_go(true);
    assert_eq!(pending.await.expect("the request"), up("a1"));
    assert!(allowed(&review("pang").await));
    // A reconnect that fails leaves no entry: the skipped target is never reviewed.
    *lock(&set.made.good) = "other-value".into();
    let skipped = |why: &str| (vec![line(&format!("agn a1 SKIPPED {why}"))], Asked::End(false));
    assert_eq!(reconnect(&set.env, "a1").await, skipped("the token was refused"));
    assert!(unavailable(&review("pung").await));
    *lock(&set.made.good) = "good-value".into();
    // And it comes back with the next reconnect that opens it.
    let from = run.err.text().len();
    call_ok(&set.env, "a1").await;
    until("the REVIEW line", || lines_from(&run, from).len() == 3).await;
    assert_eq!(
        lines_from(&run, from),
        reopened("a1", &["agn a1 REVIEW reviewer r1, accepts sure"])
    );
    assert!(allowed(&review("pung").await));
    assert_eq!(run.stop().await.0, Ok(0));
}

// The step of the same case in which a kind fails after the review was given back.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "a find for rust-start: a panic of a kind in a reconnect is not caught in start/again.rs"]
async fn a_step_that_fails_after_the_review_was_given_back_takes_the_entry_out_again() {
    let set = set(json!([reviewed("a1", "r1", true)]), &[("AGN_TWO_VALUE", "good-value")]);
    let run = set.begin(|_| {}).await;
    set.made.fault("record");
    let skipped = (
        vec![line("agn a1 SKIPPED the reconnect failed inside start")],
        Asked::End(false),
    );
    let got = reconnect(&set.env, "a1").await;
    let next = reconnect(&set.env, "a1").await;
    eprintln!(
        "after the failed step: {got:?}, then: {next:?}, records: {}",
        session_of(&set.env)["targets"]
    );
    assert_eq!(got, skipped);
    assert_eq!(run.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reconnect_while_calls_are_off_says_so_again_as_its_result() {
    let set = set(json!([reviewed("a1", "r1", false), target("a2")]), &[]);
    let run = set
        .begin(|host| host.hooks.fail_calls = Some("no call socket".into()))
        .await;
    assert!(
        has_row(&run.err.text(), &format!("agn WARN a1 {CALLS_OFF}")),
        "{}",
        run.err.text()
    );
    let from = run.err.text().len();
    assert_eq!(reconnect(&set.env, "a1").await, warned("a1", &[CALLS_OFF]));
    let off = format!("agn a1 WARN {CALLS_OFF}");
    assert_eq!(
        lines_from(&run, from),
        reopened("a1", &["agn a1 REVIEW reviewer r1, accepts sure", &off])
    );
    let from = run.err.text().len();
    assert_eq!(reconnect(&set.env, "a2").await, warned("a2", &[CALLS_OFF]));
    assert_eq!(
        lines_from(&run, from),
        reopened("a2", &[&format!("agn a2 WARN {CALLS_OFF}")])
    );
    assert_eq!(run.stop().await.0, Ok(0));
}

fn no_services(host: &mut Host) {
    host.hooks.fail_review = Some("no review socket".into());
    host.hooks.fail_calls = Some("no call socket".into());
}

#[tokio::test(flavor = "multi_thread")]
async fn review_off_and_calls_off_at_one_reconnect_give_the_last_warning_as_its_result() {
    let set = set(json!([reviewed("a1", "r1", false)]), &[]);
    let run = set.begin(no_services).await;
    let (from, entries) = (run.err.text().len(), audit_of(&set.env).len());
    assert_eq!(reconnect(&set.env, "a1").await, warned("a1", &[C15, CALLS_OFF]));
    let both = [format!("agn a1 WARN {C15}"), format!("agn a1 WARN {CALLS_OFF}")];
    assert_eq!(lines_from(&run, from), reopened("a1", &[&both[0], &both[1]]));
    let logged: Vec<(Value, Value)> = audit_of(&set.env)[entries..]
        .iter()
        .map(|e| (e["event"].clone(), e.get("message").cloned().unwrap_or(Value::Null)))
        .collect();
    let want = [
        (json!("target_reconnect"), json!(C12)),
        (json!("target_opening"), json!("a live object")),
        (json!("target_up"), Value::Null),
        (json!("target_warn"), json!(C15)),
        (json!("target_warn"), json!(CALLS_OFF)),
    ];
    assert_eq!(logged, want);
    assert_eq!(run.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_warning_of_the_open_comes_as_an_error_before_review_off() {
    let set = set(
        json!([reviewed("a1", "r1", true), target("a2")]),
        &[("AGN_TWO_VALUE", "bad-value")],
    );
    let run = set.begin(|_| {}).await;
    let review = paths::review_socket_path(&set.env).expect("the socket");
    assert!(std::fs::metadata(review).is_err(), "no review service runs");
    *lock(&set.made.good) = "bad-value".into();
    lock(&set.made.warnings).insert("a1".into(), "the server is old".into());
    let from = run.err.text().len();
    assert_eq!(
        reconnect(&set.env, "a1").await,
        warned("a1", &["the server is old", C15])
    );
    let want = [
        format!("agn a1 REOPEN {C12}"),
        "agn a1 WARN the server is old".to_owned(),
        format!("agn a1 WARN {C15}"),
    ];
    assert_eq!(lines_from(&run, from), want);
    // A second reconnect with no warning of the open: review off alone is the result.
    lock(&set.made.warnings).clear();
    assert_eq!(reconnect(&set.env, "a1").await, warned("a1", &[C15]));
    assert_eq!(run.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_to_a_connecting_brokered_target_is_refused_before_its_rules_and_the_reviewer() {
    let set = set(json!([reviewed("a1", "r1", false)]), &[]);
    let run = set.begin(|_| {}).await;
    assert!(!set.call("a1", "pong").await.is_error);
    assert_eq!(lock(&set.reviewer.seen).len(), 1);
    lock(&set.made.slow).insert("a1".into());
    let pending = asking(&set.env, "a1");
    wait_for_the_open(&set, "a1").await;
    let entries = audit_of(&set.env).len();
    // pong is outside the rules of a1: on an open target it goes to the review service.
    let refused = Answer {
        text: format!("REFUSED (agn a1): {C13}"),
        is_error: true,
    };
    assert_eq!(set.call("a1", "pong").await, refused);
    assert_eq!(lock(&set.reviewer.seen).len(), 1, "the reviewer was not asked");
    let logged: Vec<(Value, Value, Value)> = audit_of(&set.env)[entries..]
        .iter()
        .map(|e| (e["event"].clone(), e["short"].clone(), e["reason"].clone()))
        .collect();
    assert_eq!(logged, [(json!("call"), json!("target reconnecting"), json!(C13))]);
    set.made.open.let_go(true);
    assert_eq!(pending.await.expect("the request"), up("a1"));
    assert_eq!(run.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reconnect_with_calls_and_no_review_prints_no_line_after_its_result() {
    let set = set(json!([target("a1")]), &[]);
    let run = set.begin(|_| {}).await;
    let from = run.err.text().len();
    call_ok(&set.env, "a1").await;
    let (code, _, err) = run.stop().await;
    assert_eq!(code, Ok(0));
    // Read after the stop, so that nothing that came late is missed: what follows the two lines is the stop's.
    let lines = rows(&err[from..]);
    assert_eq!(lines[..2], reopened("a1", &[])[..]);
    assert!(!lines[2..].iter().any(|line| line.contains("a1")), "{lines:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_log_has_the_reconnect_before_the_opening_and_shows_reopen() {
    let set = set(json!([target("a1"), target("a2")]), &[]);
    let run = set.begin(|_| {}).await;
    let entries = audit_of(&set.env).len();
    call_ok(&set.env, "a2").await;
    call_ok(&set.env, "a1").await;
    let logged: Vec<(Value, Value)> = audit_of(&set.env)[entries..]
        .iter()
        .map(|e| (e["event"].clone(), e["target"].clone()))
        .collect();
    let of = |name: &str| ["target_reconnect", "target_opening", "target_up"].map(|event| (json!(event), json!(name)));
    assert_eq!(logged, [of("a2"), of("a1")].concat());
    assert_eq!(run.stop().await.0, Ok(0));
    // The lines of `ksproxy log`, which prints each entry with this printer.
    let options = PrinterOptions {
        format: Format::Default,
        project: None,
        several: false,
        verbose: false,
        max_name: usize::MAX,
        rule_text: None,
    };
    let printer = LogPrinter::new(&set.kinds, options);
    let reopen: Vec<String> = audit_of(&set.env)
        .iter()
        .filter_map(|entry| printer.line(entry.as_object().expect("an entry"), LineOptions::default()))
        .filter(|line| line.contains(" REOPEN "))
        .collect();
    let shown: Vec<String> = rows(&reopen.join("\n"));
    assert_eq!(shown, [format!("agn a2 REOPEN {C12}"), format!("agn a1 REOPEN {C12}")]);
    let _ = &set.world;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_short_value_with_review_and_calls_off_is_in_no_output() {
    let set = set(
        json!([reviewed("a1", "r1", true), target("a2")]),
        &[("AGN_TWO_VALUE", "bad-v")],
    );
    let run = set.begin(no_services).await;
    *lock(&set.made.good) = "bad-v".into();
    let from = run.err.text().len();
    let (code, out, err) = command(&set.kinds, &set.env, None, &["a1"]).await;
    assert_eq!(
        (code, out.as_str(), err.as_str()),
        (
            Ok(0),
            &*format!("agn a1 WARN {CALLS_OFF}\n"),
            &*format!("agn a1 WARN {C15}\n")
        )
    );
    let both = [format!("agn a1 WARN {C15}"), format!("agn a1 WARN {CALLS_OFF}")];
    assert_eq!(lines_from(&run, from), reopened("a1", &[&both[0], &both[1]]));
    assert!(!format!("{out}{err}").contains("bad-v"), "the value is in no output");
    assert_eq!(run.stop().await.0, Ok(0));
}
