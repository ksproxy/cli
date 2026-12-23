//! `answerCall`: what the comparison with Node does not reach (tests/tools_diff.rs): the ends of a call, and that no
//! piece of a secret gets out wherever a stream is cut. From test/broker-core, cut-leaks, cut-secret, cut-help,
//! output-limit and reconnect-agent.

use ksp_agent::tools::{
    BrokerContext, CallContext, OpenState, OpenTarget, Review, Running, TunnelControl, answer_call, call_tool,
    hold_tunnel, keep_tunnel, tunnel_control,
};
use ksp_base::Env;
use ksp_base::broker::{Answer, CallAnswer};
use ksp_base::traits::{Boxed, CallOptions, Kinds, Opened, Reviewed, SessionLink, Stop, Tunnel};
use serde_json::{Value, json};
use std::any::Any;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;
use tokio::sync::watch;

mod common;
use common::{Counted, Learned, World, approved, diff_kinds, refused};

const NO_KEY: fn(&ksp_base::Env) -> Option<String> = |_| None;

const SECRET: &str = "S3cr3t-value-0123456789";

struct Call {
    world: World,
    kinds: Kinds,
    /// The record of the session, which `perform` gets.
    target: Value,
    /// The inventory target of the opened target, when it is not the same.
    inventory: Option<Value>,
    extras: Value,
    secrets: Vec<(&'static str, String)>,
    review: Reviewed,
    stop: watch::Sender<bool>,
    cut: watch::Sender<bool>,
    running: Running,
    tunnel: Option<Arc<dyn Tunnel>>,
    before_review: Option<fn(&watch::Sender<bool>)>,
    /// The reviewer panics while its answer is waited for.
    review_panics: bool,
}

impl Call {
    fn new(name: &str) -> Call {
        Call {
            world: World::new(name),
            kinds: diff_kinds(),
            target: json!({"kind": "fakeb", "name": "db1", "description": "", "allow": "any"}),
            inventory: None,
            extras: json!({"result": {"exitCode": 0, "stdout": "ok\n", "stderr": ""}}),
            secrets: vec![("PASSWORD", SECRET.to_owned())],
            review: refused("review not available"),
            stop: watch::channel(false).0,
            cut: watch::channel(false).0,
            running: Running::default(),
            tunnel: None,
            before_review: None,
            review_panics: false,
        }
    }

    fn gives(&mut self, stdout: &str, stderr: &str) {
        self.extras["result"] = json!({"exitCode": 0, "stdout": stdout, "stderr": stderr});
    }

    async fn run(&self, seconds: u64) -> Answer {
        let target = self.target.as_object().unwrap().clone();
        let open = Arc::new(OpenTarget {
            target: target.clone(),
            secrets: self.secrets.iter().map(|(k, v)| ((*k).to_owned(), v.clone())).collect(),
            opened: Arc::new(Opened {
                target: self
                    .inventory
                    .as_ref()
                    .map_or_else(|| target.clone(), |i| i.as_object().unwrap().clone()),
                extras: self.extras.as_object().unwrap().clone(),
                held: Some(Arc::new(Learned::default())),
                tunnel: self.tunnel.clone(),
                ..Opened::default()
            }),
            running: Some(self.running.clone()),
            cut: Some(self.cut.subscribe()),
        });
        let reply = self.review.clone();
        let hook = self.before_review;
        let stop = self.stop.clone();
        let panics = self.review_panics;
        let review: Box<Review> = Box::new(move |_| -> Boxed<'static, Reviewed> {
            if let Some(hook) = hook {
                hook(&stop);
            }
            let reply = reply.clone();
            Box::pin(async move {
                assert!(!panics, "made up: the reviewer fails");
                reply
            })
        });
        let session = World::session_value(json!([self.target]));
        let say = |line: &str| self.world.say(line);
        let ctx = BrokerContext {
            kinds: &self.kinds,
            session: &session,
            env: &self.world.env,
            signal: self.stop.subscribe(),
            review: &*review,
            stderr: &say,
            platform: ksp_base::paths::PLATFORM,
            key_file: &NO_KEY,
        };
        let request = json!({"kind": "fakeb", "name": "db1", "input": "select", "timeoutSeconds": seconds});
        answer_call(
            &request,
            |key| (key == "fakeb:db1").then(|| OpenState::Open(open.clone())),
            &ctx,
        )
        .await
    }

    fn last(&self) -> Value {
        self.world.audit().pop().expect("an entry")
    }

    // The entries of the log as `event decision short`.
    fn logged(&self) -> Vec<String> {
        let text = |e: &Value, k: &str| e[k].as_str().unwrap_or_default().to_owned();
        let line = |e: &Value| format!("{} {} {}", text(e, "event"), text(e, "decision"), text(e, "short"));
        self.world.audit().iter().map(line).collect()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_is_in_the_log_before_perform_and_at_its_end() {
    let call = Call::new("start-first");
    assert_eq!(call.run(60).await.text, "exit code: 0\n--- stdout ---\nok");
    assert_eq!(call.logged(), ["call_start allowed ", "call allowed "]);
    assert_eq!(call.world.audit()[0]["callId"], call.last()["callId"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn perform_gets_the_read_limit_and_the_time_limit() {
    let mut call = Call::new("limits");
    call.extras = json!({"limits": true});
    call.secrets.clear();
    let at_default = format!("exit code: 0\n--- stdout ---\n{} 5", 262_144 + 32_768);
    assert_eq!(call.run(5).await.text, at_default);
    // A long secret asks for more room: what is left out grows with it.
    call.secrets = vec![("PASSWORD", "x".repeat(3000))];
    let longer = format!(
        "exit code: 0\n--- stdout ---\n{} 5",
        262_144 + 32_768 + 8 * 1024 * 3 - 1024
    );
    assert_eq!(call.run(5).await.text, longer);
    call.target["maxOutputKiB"] = 512.into();
    call.secrets.clear();
    assert!(call.run(5).await.text.ends_with(&format!("{} 5", 524_288 + 32_768)));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_perform_that_fails_or_panics_is_a_failed_call_with_no_word_of_the_error() {
    for fails in ["a password is in this error", "panic"] {
        let mut call = Call::new(&format!("fails-{}", fails.len()));
        call.extras["fails"] = fails.into();
        let got = call.run(60).await;
        assert_eq!(got.text, "REFUSED (fakeb db1): the call failed inside the session");
        assert_eq!(call.logged(), ["call_start allowed ", "call refused call failed"]);
        assert_eq!(call.world.audit()[0]["callId"], call.last()["callId"]);
        assert!(!format!("{:?}", call.world.audit()).contains("password"));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_perform_that_stays_past_its_time_limit_counts_as_timed_out_and_runs_on() {
    let mut call = Call::new("late");
    call.extras["wait"] = 4.into();
    call.extras["stubborn"] = true.into();
    let started = std::time::Instant::now();
    let got = call.run(1).await;
    assert_eq!(
        got,
        Answer {
            text: "timed out after 1s".into(),
            is_error: true
        }
    );
    assert!(started.elapsed() < Duration::from_millis(3500));
    assert_eq!(
        (call.last()["timedOut"].clone(), call.last()["exitCode"].clone()),
        (json!(true), Value::Null)
    );
    assert_eq!(call.running.count(), 1, "a reconnect waits for it");
    call.running.idle().await;
    assert_eq!(call.running.count(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_stop_of_the_session_and_the_cut_of_a_reconnect_end_a_call_that_runs() {
    for (name, short, text) in [
        (
            "stop",
            "session stopped",
            "REFUSED (fakeb db1): the session did not answer",
        ),
        (
            "cut",
            "target reconnected",
            "REFUSED (fakeb db1): the call failed inside the session",
        ),
    ] {
        let mut call = Call::new(name);
        call.extras["wait"] = 10.into();
        let end = async {
            tokio::time::sleep(Duration::from_millis(200)).await;
            assert_eq!(call.running.count(), 1);
            let sender = if name == "stop" { &call.stop } else { &call.cut };
            sender.send_replace(true);
        };
        let (got, ()) = tokio::join!(call.run(60), end);
        assert_eq!(got.text, text);
        assert_eq!(
            call.logged(),
            ["call_start allowed ".to_owned(), format!("call refused {short}")]
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_that_was_approved_after_the_stop_or_the_cut_never_runs() {
    let mut call = Call::new("stop-in-review");
    call.target["allow"] = json!([]);
    call.target["review"] = true.into();
    call.review = approved();
    call.before_review = Some(|stop| {
        stop.send_replace(true);
    });
    assert_eq!(
        call.run(60).await.text,
        "REFUSED (fakeb db1): the session did not answer"
    );
    assert_eq!(call.logged(), ["call refused session stopped"]);
    assert_eq!(call.last()["reason"], "the session stopped before the call ran");
    call.before_review = None;
    call.stop.send_replace(false);
    call.cut.send_replace(true);
    let got = call.run(60).await;
    assert_eq!(
        got.text,
        "REFUSED (fakeb db1): this target is being connected again by the owner; try again in a moment"
    );
    assert_eq!(call.last()["short"], "target reconnecting");
}

// src/tools.js, reviewStep: a reviewer that throws is one that is not available, and the refusal is logged.
#[tokio::test(flavor = "multi_thread")]
async fn a_reviewer_that_panics_is_not_available_and_the_call_is_logged() {
    for later in [false, true] {
        let mut call = Call::new(if later { "review-panics-later" } else { "review-panics" });
        call.target["allow"] = json!([]);
        call.target["review"] = true.into();
        call.review_panics = later;
        if !later {
            call.before_review = Some(|_| panic!("made up: the reviewer fails"));
        }
        let got = call.run(60).await;
        assert!(got.text.ends_with(". The reviewer did not approve it."), "{}", got.text);
        assert_eq!(call.logged(), ["call refused review not available"]);
    }
}

struct Down(AtomicBool);

impl Tunnel for Down {}

impl TunnelControl for Down {
    fn down(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
    fn hold(&self) -> Option<Box<dyn Any + Send>> {
        (!self.down()).then(|| Box::new(()) as Box<dyn Any + Send>)
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_target_whose_tunnel_is_down_is_refused() {
    let mut call = Call::new("tunnel");
    let control = Arc::new(Down(AtomicBool::new(false)));
    let tunnel: Arc<dyn Tunnel> = Arc::new(Down(AtomicBool::new(false)));
    call.tunnel = Some(tunnel.clone());
    // Nothing is kept for this tunnel yet.
    assert!(!call.run(60).await.is_error);
    keep_tunnel(&tunnel, control.clone());
    let opened = Opened {
        tunnel: Some(tunnel.clone()),
        ..Opened::default()
    };
    assert!(hold_tunnel(Some(&opened)).is_some() && tunnel_control(Some(&Opened::default())).is_none());
    assert!(!call.run(60).await.is_error);
    control.0.store(true, Ordering::SeqCst);
    assert!(hold_tunnel(Some(&opened)).is_none() && hold_tunnel(None).is_none());
    assert_eq!(
        call.run(60).await.text,
        "REFUSED (fakeb db1): the connection to this target is down"
    );
    assert_eq!(call.last()["short"], "target down");
    // A second keep replaces the first.
    keep_tunnel(&tunnel, Arc::new(Down(AtomicBool::new(false))));
    assert!(!call.run(60).await.is_error);
}

// A tunnel control that panics in one of its places, also when what it holds is dropped after the call.
struct Broken(&'static str);

impl Tunnel for Broken {}

struct PanicsAtDrop;

impl Drop for PanicsAtDrop {
    fn drop(&mut self) {
        panic!("made up: the guard fails");
    }
}

impl TunnelControl for Broken {
    fn down(&self) -> bool {
        assert!(self.0 != "down", "made up: down fails");
        false
    }
    fn hold(&self) -> Option<Box<dyn Any + Send>> {
        assert!(self.0 != "hold", "made up: hold fails");
        (self.0 == "guard").then(|| Box::new(PanicsAtDrop) as Box<dyn Any + Send>)
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_that_ends_in_a_panic_has_its_log_entry() {
    for (place, log) in [
        ("down", &["call refused call failed"][..]),
        ("hold", &["call refused call failed"][..]),
        // After the start of the call: the end has its callId.
        ("guard", &["call_start allowed ", "call refused call failed"][..]),
    ] {
        let mut call = Call::new(&format!("panics-{place}"));
        let tunnel: Arc<dyn Tunnel> = Arc::new(Broken(place));
        keep_tunnel(&tunnel, Arc::new(Broken(place)));
        call.tunnel = Some(tunnel);
        let got = call.run(60).await;
        assert_eq!(got.text, "REFUSED: the call failed inside the session", "{place}");
        assert_eq!(call.logged(), log, "{place}");
        assert_eq!(call.last()["reason"], "the call failed inside the session");
        assert_eq!(call.world.audit()[0]["callId"], call.last()["callId"]);
    }
    // The list of open targets fails.
    let call = Call::new("panics-open");
    let session = World::session_value(json!([call.target]));
    let review: Box<Review> = Box::new(|_| Box::pin(async { approved() }));
    let ctx = BrokerContext {
        kinds: &call.kinds,
        session: &session,
        env: &call.world.env,
        signal: call.stop.subscribe(),
        review: &*review,
        stderr: &|_| {},
        platform: ksp_base::paths::PLATFORM,
        key_file: &NO_KEY,
    };
    let request = json!({"kind": "fakeb", "name": "db1", "input": "select", "timeoutSeconds": 60});
    let got = answer_call(&request, |_| panic!("made up: the list fails"), &ctx).await;
    assert_eq!(got.text, "REFUSED: the call failed inside the session");
    assert_eq!(call.logged(), ["call refused call failed"]);
}

// What is dropped after the end of a call is in the log panics: the call has that one end, and no second.
#[tokio::test(flavor = "multi_thread")]
async fn a_panic_after_the_end_of_a_call_writes_no_second_entry() {
    for (name, allow, log) in [
        ("refused", json!(["ls"]), &["call refused"][..]),
        ("ran", json!("any"), &["call_start allowed", "call allowed"][..]),
    ] {
        let call = Call::new(&format!("panics-after-{name}"));
        let target = json!({"kind": "fakeb", "name": "db1", "description": "", "allow": allow});
        // The call is the last to hold the opened target.
        let open = Arc::new(OpenTarget {
            target: target.as_object().unwrap().clone(),
            secrets: Env::default(),
            opened: Arc::new(Opened {
                extras: call.extras.as_object().unwrap().clone(),
                held: Some(Arc::new(PanicsAtDrop)),
                ..Opened::default()
            }),
            running: None,
            cut: None,
        });
        let session = World::session_value(json!([target]));
        let review: Box<Review> = Box::new(|_| Box::pin(async { approved() }));
        let ctx = BrokerContext {
            kinds: &call.kinds,
            session: &session,
            env: &call.world.env,
            signal: call.stop.subscribe(),
            review: &*review,
            stderr: &|_| {},
            platform: ksp_base::paths::PLATFORM,
            key_file: &NO_KEY,
        };
        let request = json!({"kind": "fakeb", "name": "db1", "input": "select", "timeoutSeconds": 60});
        let got = answer_call(&request, |_| Some(OpenState::Open(open)), &ctx).await;
        assert_eq!(got.text, "REFUSED: the call failed inside the session", "{name}");
        let logged: Vec<String> = call
            .logged()
            .iter()
            .map(|line| line.split(' ').take(2).collect::<Vec<_>>().join(" "))
            .collect();
        assert_eq!(logged, log, "{name}");
    }
}

// A way to the session that fails after the call was handed to it.
struct Broke;

impl SessionLink for Broke {
    fn call<'a>(&'a self, _: &'a str, _: &'a Value, _: Duration, _: CallOptions<'a>) -> Boxed<'a, CallAnswer> {
        Box::pin(async { panic!("made up: the way to the session fails") })
    }
    fn review<'a>(&'a self, _: &'a str, _: &'a Value, _: Duration, _: Option<Stop>) -> Boxed<'a, Reviewed> {
        panic!("no review is asked")
    }
}

// The session has the call and writes its entry, so `ksproxy mcp` writes none, also when it fails then.
#[tokio::test(flavor = "multi_thread")]
async fn a_call_that_was_handed_to_the_session_is_not_logged_by_mcp() {
    let call = Call::new("handed");
    call.world.session(json!([call.target]));
    let ctx = CallContext::new(&call.kinds, &Broke, &call.world.env, &|_| {}, &NO_KEY);
    let got = call_tool("fakeb_exec", &json!({"target": "db1", "command": "select"}), &ctx).await;
    assert!(got.is_error, "{}", got.text);
    assert_eq!(call.logged(), Vec::<String>::new());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_text_that_the_kind_learns_during_the_call_is_hidden_and_never_logged() {
    let mut call = Call::new("learns");
    call.gives("token TOKEN-renewed-1234 here\n", "");
    call.extras["learns"] = "TOKEN-renewed-1234".into();
    assert_eq!(
        call.run(60).await.text,
        "exit code: 0\n--- stdout ---\ntoken [hidden] here"
    );
    assert!(!format!("{:?}", call.world.audit()).contains("TOKEN-renewed"));
}

// No answer holds six characters in a row of a hidden text.
fn assert_hidden(text: &str, hidden: &str, what: &str) {
    for at in 0..hidden.len() - 6 {
        assert!(!text.contains(&hidden[at..at + 6]), "{what}: {}", &hidden[at..at + 6]);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn no_piece_of_a_secret_gets_out_wherever_the_stream_is_cut() {
    let secret = "Zq8#vT2!mK5@wR9$yB4%nH7^cD1&fG6*jL3";
    let visible = 262_144;
    let read = visible + 32_768;
    let mut call = Call::new("cuts");
    call.secrets = vec![("PASSWORD", secret.to_owned())];
    // The secret crosses the visible limit, the read limit, or ends where the output was broken off.
    for (before, end) in [
        (visible - 7, ""),
        (visible - 30, "tail"),
        (read - 20, ""),
        (read - 1024, ""),
        (100, ""),
    ] {
        for flags in ["", "timedOut", "truncated", "cutOff"] {
            for kept in [secret.len(), 9, 17] {
                let filler = "x".repeat(before);
                let mut stdout = format!("{filler}{}{end}", &secret[..kept]);
                stdout.truncate(read);
                call.gives(&stdout, "");
                if !flags.is_empty() {
                    call.extras["result"][flags] = true.into();
                }
                // A stream that ended on its own shows a start of the secret that the program wrote itself.
                let whole = flags.is_empty() && kept < secret.len() && stdout.len() < read;
                if !whole {
                    assert_hidden(&call.run(60).await.text, secret, &format!("{before} {flags} {kept}"));
                }
            }
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_text_of_the_kind_about_a_stopped_call_is_shown_whole() {
    let mut call = Call::new("own-stderr");
    call.extras["result"] = json!({"exitCode": 1, "stdout": "a\nb\n", "stderr": "the service closed the stream", "cutOff": true, "ownStderr": true});
    let got = call.run(60).await;
    assert_eq!(
        got.text,
        "exit code: 1\n[stdout cut: the stream did not end on its own, so its end was left out]\n--- stderr ---\nthe service closed the stream"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_answer_that_would_be_too_long_keeps_less_of_its_output() {
    let mut call = Call::new("halving");
    call.target["maxOutputKiB"] = 4096.into();
    let control = "\u{1}".repeat(4096 * 1024);
    call.gives(&control, &control);
    let got = call.run(60).await;
    assert!(ksp_base::broker::answer_bytes(&got) <= ksp_base::broker::MAX_ANSWER_BYTES);
    assert!(
        got.text
            .starts_with("exit code: 0\n[stdout cut: showing 1 MiB of 4 MiB]\n[stderr cut: showing 1 MiB of 4 MiB]\n"),
        "{}",
        &got.text[..200]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_whose_scrub_fails_says_what_ran_and_shows_nothing() {
    let mut call = Call::new("no-scrub");
    call.gives("out\n", "err\n");
    let target = call.target.clone();
    let open = Arc::new(OpenTarget {
        target: target.as_object().unwrap().clone(),
        secrets: Env::default(),
        opened: Arc::new(Opened {
            extras: call.extras.as_object().unwrap().clone(),
            ..Opened::default()
        }),
        running: None,
        cut: None,
    });
    let review: Box<Review> = Box::new(|_| Box::pin(async { refused("not asked") }));
    let session = json!({"targets": [null]});
    let ctx = BrokerContext {
        kinds: &call.kinds,
        session: &session,
        env: &call.world.env,
        signal: call.stop.subscribe(),
        review: &*review,
        stderr: &|_| {},
        platform: ksp_base::paths::PLATFORM,
        key_file: &NO_KEY,
    };
    let request = json!({"kind": "fakeb", "name": "db1", "input": "select", "timeoutSeconds": 1});
    let got = answer_call(&request, |_| Some(OpenState::Open(open.clone())), &ctx).await;
    assert_eq!(
        got,
        Answer {
            text: "exit code: 0\nthe output could not be shown".into(),
            is_error: true
        }
    );
    assert_eq!(call.logged(), ["call_start allowed ", "call allowed "]);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_lines_of_a_stream_that_is_shown_in_part_say_the_bytes_when_the_sizes_look_alike() {
    let mut call = Call::new("sizes");
    call.secrets.clear();
    // Halving leaves one byte of a whole stream out: the two sizes look alike in the short form.
    call.target["maxOutputKiB"] = 4096.into();
    let control = |bytes: usize| "\u{1}".repeat(bytes);
    call.gives(&control(4 * 1024 * 1024), &control(1024 * 1024 + 1));
    let got = call.run(60).await;
    let start = "exit code: 0\n[stdout cut: showing 1 MiB of 4 MiB]\n[stderr cut: showing 1048576 B of 1048577 B]\n";
    assert!(got.text.starts_with(start), "{}", &got.text[..160]);
    // A stream that was cut already and then halved says both.
    call.gives(&"\u{1}".repeat(5 * 1024 * 1024), "");
    let got = call.run(60).await;
    let start = "exit code: 0\n[stdout cut at 4 MiB: the rest was left out; showing 2 MiB]\n";
    assert!(got.text.starts_with(start), "{}", &got.text[..120]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_request_that_is_too_deep_to_be_written_again_is_a_failed_call() {
    let call = Call::new("deep");
    let mut input = json!({});
    for _ in 0..130 {
        input = json!({"a": input});
    }
    let target = json!({"kind": "mcp", "name": "jira"}).as_object().cloned().unwrap();
    let open = Arc::new(OpenTarget {
        target: target.clone(),
        secrets: Env::default(),
        opened: Arc::new(Opened::default()),
        running: None,
        cut: None,
    });
    let review: Box<Review> = Box::new(|_| Box::pin(async { refused("not asked") }));
    let kinds = common::routed_kinds();
    let session = json!({"targets": []});
    let ctx = BrokerContext {
        kinds: &kinds,
        session: &session,
        env: &call.world.env,
        signal: call.stop.subscribe(),
        review: &*review,
        stderr: &|_| {},
        platform: ksp_base::paths::PLATFORM,
        key_file: &NO_KEY,
    };
    let request = json!({"kind": "mcp", "name": "jira", "input": input, "timeoutSeconds": 1});
    let got = answer_call(&request, |_| Some(OpenState::Open(open.clone())), &ctx).await;
    assert_eq!(got.text, "REFUSED (mcp jira): the call failed inside the session");
}

// `perform` gets the record, as Node: it holds what `record` added, such as the protected files of sqlite, and every
// limit and check of the call is that of the record.
#[tokio::test(flavor = "multi_thread")]
async fn perform_gets_the_record_and_not_the_inventory_target() {
    let mut call = Call::new("record");
    call.target["mark"] = "record".into();
    call.inventory = Some(
        json!({"kind": "fakeb", "name": "db1", "mark": "inventory", "allow": [], "maxOutputKiB": 4096,
        "review": true, "forms": ["ok"]}),
    );
    assert_eq!(call.run(60).await.text, "exit code: 0\n--- stdout ---\nok\nrecord");
}

// A reconnect cuts a target and then waits for the calls that run before it closes it: a call is counted before it
// looks at the cut, so that none starts on a target that is closed.
#[tokio::test(flavor = "multi_thread")]
async fn a_call_is_counted_as_running_from_before_it_looks_for_a_reconnect() {
    let call = Call::new("counted");
    let counted = Arc::new(Counted(call.running.clone(), std::sync::Mutex::default()));
    let target = call.target.as_object().unwrap().clone();
    let open = Arc::new(OpenTarget {
        target: target.clone(),
        secrets: Env::default(),
        opened: Arc::new(Opened {
            target,
            extras: call.extras.as_object().unwrap().clone(),
            held: Some(counted.clone()),
            ..Opened::default()
        }),
        running: Some(call.running.clone()),
        cut: Some(call.cut.subscribe()),
    });
    let review: Box<Review> = Box::new(|_| Box::pin(async { refused("not asked") }));
    let session = json!({"targets": []});
    let ctx = BrokerContext {
        kinds: &call.kinds,
        session: &session,
        env: &call.world.env,
        signal: call.stop.subscribe(),
        review: &*review,
        stderr: &|_| {},
        platform: ksp_base::paths::PLATFORM,
        key_file: &NO_KEY,
    };
    let request = json!({"kind": "fakeb", "name": "db1", "input": "select", "timeoutSeconds": 1});
    let got = answer_call(&request, |_| Some(OpenState::Open(open.clone())), &ctx).await;
    assert!(!got.is_error, "{}", got.text);
    // The first time is before the call starts.
    assert_eq!(counted.1.lock().unwrap().first(), Some(&1));
    assert_eq!(call.running.count(), 0);
}

// The time limit reaches `perform` as its stop, and it has a second to give what it has.
#[tokio::test(flavor = "multi_thread")]
async fn perform_hears_the_time_limit_and_has_a_grace_to_answer() {
    let mut call = Call::new("grace");
    call.extras["wait"] = 30.into();
    call.extras["lingers"] = 400.into();
    let started = std::time::Instant::now();
    assert_eq!(call.run(1).await.text, "exit code: 0\n--- stdout ---\nok");
    assert!(
        started.elapsed() < Duration::from_millis(1900),
        "{:?}",
        started.elapsed()
    );
}

/// Counts the guards of its gate that are alive.
struct Gate(Arc<AtomicUsize>);

struct Held(Arc<AtomicUsize>);

impl Drop for Held {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Tunnel for Gate {}

impl TunnelControl for Gate {
    fn down(&self) -> bool {
        false
    }
    fn hold(&self) -> Option<Box<dyn Any + Send>> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Some(Box::new(Held(self.0.clone())))
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_gate_of_the_tunnel_is_held_while_the_call_runs() {
    let mut call = Call::new("gate");
    let held = Arc::new(AtomicUsize::new(0));
    let tunnel: Arc<dyn Tunnel> = Arc::new(Gate(held.clone()));
    keep_tunnel(&tunnel, Arc::new(Gate(held.clone())));
    call.tunnel = Some(tunnel);
    call.extras["wait"] = 1.into();
    let look = async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        held.load(Ordering::SeqCst)
    };
    let (got, during) = tokio::join!(call.run(60), look);
    assert!(!got.is_error, "{}", got.text);
    assert_eq!((during, held.load(Ordering::SeqCst)), (1, 0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_plain_user_name_of_credentials_is_not_hidden() {
    let mut call = Call::new("plain-user");
    call.secrets = vec![
        ("user (login)", "alice-admin".to_owned()),
        ("PASSWORD", SECRET.to_owned()),
    ];
    call.gives(&format!("alice-admin {SECRET}\n"), "");
    assert_eq!(
        call.run(60).await.text,
        "exit code: 0\n--- stdout ---\nalice-admin [hidden]"
    );
}

// The look at the cut is stopped, by holding the lock of its channel, and the count is read while it waits: the call
// is counted already. A reconnect that cuts after this moment waits for it; one that cut before is seen by the look.
#[tokio::test(flavor = "multi_thread")]
async fn a_call_is_counted_before_the_look_at_the_cut() {
    let mut call = Call::new("count-then-look");
    call.target["allow"] = json!([]);
    call.target["review"] = true.into();
    let counted = Arc::new(AtomicUsize::new(usize::MAX));
    let (running, cut, seen) = (call.running.clone(), call.cut.clone(), counted.clone());
    // The reviewer's answer is what comes before the look: from there the lock is held for a while.
    let review: Box<Review> = Box::new(move |_| {
        let (running, cut, seen) = (running.clone(), cut.clone(), seen.clone());
        let (held, wait) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            cut.send_modify(|_| {
                held.send(()).unwrap();
                std::thread::sleep(Duration::from_millis(300));
                seen.store(running.count(), Ordering::SeqCst);
            });
        });
        wait.recv().unwrap();
        Box::pin(async { approved() })
    });
    let target = call.target.as_object().unwrap().clone();
    let open = Arc::new(OpenTarget {
        target: target.clone(),
        secrets: Env::default(),
        opened: Arc::new(Opened {
            target,
            extras: call.extras.as_object().unwrap().clone(),
            ..Opened::default()
        }),
        running: Some(call.running.clone()),
        cut: Some(call.cut.subscribe()),
    });
    let session = json!({"targets": []});
    let ctx = BrokerContext {
        kinds: &call.kinds,
        session: &session,
        env: &call.world.env,
        signal: call.stop.subscribe(),
        review: &*review,
        stderr: &|_| {},
        platform: ksp_base::paths::PLATFORM,
        key_file: &NO_KEY,
    };
    let request = json!({"kind": "fakeb", "name": "db1", "input": "select", "timeoutSeconds": 1});
    let got = answer_call(&request, |_| Some(OpenState::Open(open.clone())), &ctx).await;
    assert!(!got.is_error, "{}", got.text);
    assert_eq!(counted.load(Ordering::SeqCst), 1);
}

// test/hidden-forms.test.js: a form that a kind gives for a secret is hidden before every cut, as a value is.
#[tokio::test(flavor = "multi_thread")]
async fn no_piece_of_a_form_gets_out_wherever_the_stream_is_cut() {
    let form = "QmFzaWM6Zm9ybS1vZi1hLXNlY3JldC05ZjNh";
    let visible = 262_144;
    // A form does not move the read limit.
    let read = visible + 32_768;
    let mut call = Call::new("form-cuts");
    call.secrets.clear();
    call.target["forms"] = json!([form]);
    for before in [visible - 1, visible - 7, visible - 30, read - 20, read - 1024, 100] {
        for flags in ["", "timedOut", "truncated", "cutOff"] {
            for kept in [form.len(), 9, 17] {
                let mut stdout = format!("{}{}", "x".repeat(before), &form[..kept]);
                stdout.truncate(read);
                call.gives(&stdout, "");
                if !flags.is_empty() {
                    call.extras["result"][flags] = true.into();
                }
                let whole = flags.is_empty() && kept < form.len() && stdout.len() < read;
                if !whole {
                    assert_hidden(&call.run(60).await.text, form, &format!("{before} {flags} {kept}"));
                }
            }
        }
    }
}

// test/hidden-forms.test.js: a reply over the read limit, which the kind cuts off itself.
#[tokio::test(flavor = "multi_thread")]
async fn a_reply_that_the_kind_cut_off_reads_the_same_whatever_the_length_of_the_password() {
    let mut texts = Vec::new();
    for password in ["short-pw-123".to_owned(), format!("long-{}", "p".repeat(4000))] {
        let mut call = Call::new(&format!("cut-off-{}", password.len()));
        call.secrets = vec![("PASSWORD", password)];
        call.extras["result"] = json!({"exitCode": 1, "stdout": "", "truncated": true, "ownStderr": true,
            "stderr": "the reply is larger than the output limit and was cut off"});
        texts.push(call.run(60).await.text);
    }
    assert_eq!(texts[0], texts[1]);
    assert_eq!(
        texts[0],
        "exit code: 1\n[stdout cut: the stream did not end on its own, so its end was left out]\n--- stderr ---\nthe reply is larger than the output limit and was cut off"
    );
}

// A reconnect cuts the calls of a target once none is counted. A call that is counted out before its result is taken
// would be cut though it ran to its end. The call and the reconnect are one task on the one worker, which looks at the
// reconnect first at each wake: so the moment between the two is held.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_call_that_has_ended_is_never_cut_by_the_reconnect_that_waited_for_it() {
    let mut call = Call::new("ended-then-cut");
    call.extras["wait"] = 1.into();
    let both = tokio::spawn(async move {
        let reconnect = async {
            while call.running.count() == 0 {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
            call.running.idle().await;
            call.cut.send_replace(true);
        };
        let ((), answer) = tokio::join!(biased; reconnect, call.run(60));
        (answer, call.logged())
    });
    let (answer, logged) = both.await.expect("no panic");
    assert_eq!(answer.text, "exit code: 0\n--- stdout ---\nok");
    assert_eq!(logged, ["call_start allowed ", "call allowed "]);
}
