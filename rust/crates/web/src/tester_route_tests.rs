// test/web-tester-route.test.js: the asker of the page process and the messages to start. The route of the page server is
// tested in server_tests.rs.
use super::*;
use crate::state::{Options, State};
use crate::testing::TempDir;
use ksp_base::answers;
use ksp_base::{Env, js};
use serde_json::json;
use std::sync::Mutex;
use tokio::sync::watch;

struct Fake;

impl TestState for Fake {
    fn projects(&self) -> Vec<String> {
        vec!["default".into(), "shop".into()]
    }

    fn test_line(&self, _: &str, at: &str) -> Option<Value> {
        (at == "1:2:3").then(|| json!({"kind": "ssh", "name": "web1", "input": "uptime", "logged": {"decision": "allowed", "ruleAt": "allow[0]", "rulesVersion": null}}))
    }
}

struct Broken;

impl TestState for Broken {
    fn projects(&self) -> Vec<String> {
        panic!("/srv/x")
    }

    fn test_line(&self, _: &str, _: &str) -> Option<Value> {
        None
    }
}

fn kinds() -> Arc<Kinds> {
    Arc::new(ksp_kinds::all())
}

// A clock that the test moves.
struct Manual(watch::Sender<i64>);

impl Manual {
    fn new() -> Arc<Manual> {
        Arc::new(Manual(watch::channel(0).0))
    }

    async fn advance(&self, ms: i64) {
        self.0.send_modify(|now| *now += ms);
        for _ in 0..100 {
            tokio::task::yield_now().await;
        }
    }
}

impl Clock for Manual {
    fn now(&self) -> i64 {
        *self.0.borrow()
    }

    fn until(&self, at: i64) -> Boxed<'static, ()> {
        let mut now = self.0.subscribe();
        Box::pin(async move {
            now.wait_for(|now| *now >= at).await.ok();
        })
    }
}

type Lines = Arc<Mutex<Vec<Value>>>;

fn asker(clock: Arc<dyn Clock>, state: Arc<dyn TestState>, limits: Limits) -> (Asker, Lines) {
    let sent = Lines::default();
    let kept = Arc::clone(&sent);
    let send: Sender = Arc::new(move |line: &Value| kept.lock().unwrap().push(line.clone()));
    (Asker::new(kinds(), send, state, limits, clock), sent)
}

fn body(name: &str) -> Value {
    json!({"mode": "try", "project": "shop", "kind": "ssh", "name": name, "input": "uptime"})
}

fn last_id(sent: &Lines) -> Value {
    sent.lock().unwrap().last().unwrap()["test"]["id"].clone()
}

#[test]
fn answers_as_node() {
    answers::check("web.tester-route", "failed", |a| {
        let (status, value) = failed(a[0].as_str().ok_or("not text")?);
        Ok(json!({"status": status, "value": value}))
    });
}

#[test]
fn the_limits_and_the_codes() {
    let limits = Limits::default();
    assert_eq!(
        (
            limits.timeout.as_millis(),
            limits.queue,
            limits.per_second,
            limits.input_chars
        ),
        (2000, 4, 5, 1000)
    );
    assert_eq!(MAX_TEST_BODY, 4096);
    for (code, status) in [
        ("bad_request", 400),
        ("too_large", 413),
        ("busy", 429),
        ("timeout", 503),
        ("unknown_target", 404),
        ("closed", 409),
        ("unsupported", 422),
    ] {
        assert_eq!(status_of(code), Some(status));
    }
    assert_eq!(status_of("toString"), None);
    assert_eq!(
        failed("timeout"),
        (
            503,
            json!({"ok": false, "code": "timeout", "error": "the test took too long"})
        )
    );
}

#[test]
fn the_message_of_each_mode() {
    let kinds = kinds();
    let message = |body: Value| message_of(&kinds, &body, &Fake, 1000);
    let same = |got: Result<Value, &str>, want: Value| assert_eq!(js::stringify(&got.unwrap()), js::stringify(&want));
    same(
        message(json!({"mode": "try", "project": "shop", "kind": "kube", "name": "lab", "input": ["get", "pods"]})),
        json!({"mode": "try", "project": "shop", "kind": "kubernetes", "name": "lab", "input": ["get", "pods"], "logged": null}),
    );
    let http = message(
        json!({"mode": "try", "project": "shop", "kind": "http", "name": "api", "input": {"method": "GET", "path": "/"}}),
    );
    assert_eq!(http.unwrap()["input"], json!({"method": "GET", "path": "/"}));
    same(
        message(json!({"mode": "examples", "project": "default", "kind": "pg", "name": "db"})),
        json!({"mode": "examples", "project": "default", "kind": "postgres", "name": "db", "input": null, "logged": null}),
    );
    same(
        message(json!({"mode": "line", "project": "shop", "at": "1:2:3"})),
        json!({"mode": "line", "project": "shop", "kind": "ssh", "name": "web1", "input": "uptime", "logged": {"decision": "allowed", "ruleAt": "allow[0]", "rulesVersion": null}}),
    );
    let code = |body: Value| message(body).err();
    let with = |key: &str, value: Value| {
        let mut body = body("web1");
        body[key] = value;
        code(body)
    };
    for bad in [
        Value::Null,
        json!([]),
        json!({"mode": "run"}),
        json!({"mode": "toString"}),
    ] {
        assert_eq!(code(bad), Some("bad_request"));
    }
    assert_eq!(with("extra", json!(1)), Some("bad_request"));
    assert_eq!(with("project", json!("")), Some("bad_request"));
    assert_eq!(with("project", json!("ops")), Some("unknown_target"));
    for (key, value) in [
        ("kind", json!("kubernetes")),
        ("kind", json!(3)),
        ("name", json!("n".repeat(201))),
        ("input", json!(3)),
        ("input", Value::Null),
        ("input", json!(["a", 3])),
    ] {
        assert_eq!(with(key, value), Some("bad_request"), "{key}");
    }
    for input in [
        json!("x".repeat(1001)),
        json!(["x".repeat(500), "y".repeat(500)]),
        json!({"body": "x".repeat(1000)}),
    ] {
        assert_eq!(with("input", input), Some("too_large"));
    }
    assert_eq!(with("input", json!("x".repeat(1000))), None);
    for at in [json!("1:2"), json!(3), json!("9:9:9")] {
        assert_eq!(
            code(json!({"mode": "line", "project": "shop", "at": at})),
            Some("bad_request")
        );
    }
}

#[tokio::test]
async fn one_test_with_start_at_a_time_and_then_the_next_in_the_queue() {
    let (asker, sent) = asker(Manual::new(), Arc::new(Fake), Limits::default());
    let first = asker.ask(&body("a"));
    let second = asker.ask(&body("b"));
    assert_eq!(
        *sent.lock().unwrap(),
        [
            json!({"test": {"id": 1, "mode": "try", "project": "shop", "kind": "ssh", "name": "a", "input": "uptime", "logged": null}})
        ]
    );
    // Not the id with start, not an object: dropped.
    asker.answer(&json!({"id": 2, "answer": {"ok": true}}));
    asker.answer(&json!("x"));
    assert_eq!(sent.lock().unwrap().len(), 1);
    asker.answer(&json!({"id": 1, "answer": {"ok": true, "verdict": "allowed"}}));
    assert_eq!(first.await, (200, json!({"ok": true, "verdict": "allowed"})));
    assert_eq!(sent.lock().unwrap().len(), 2);
    assert_eq!(sent.lock().unwrap()[1]["test"]["name"], "b");
    asker.answer(&json!({"id": 2, "answer": {"ok": false, "code": "closed", "error": "anything"}}));
    assert_eq!(second.await, failed("closed"));
    asker.answer(&json!({"id": 2, "answer": {"ok": true}}));
    for answer in [
        Value::Null,
        json!({"ok": "yes"}),
        json!({"ok": false, "code": "toString"}),
    ] {
        let one = asker.ask(&body("web1"));
        asker.answer(&json!({"id": last_id(&sent), "answer": answer}));
        assert_eq!(one.await, failed("unsupported"));
    }
}

#[tokio::test]
async fn a_full_queue_and_more_than_five_a_second_are_busy_and_a_test_without_an_answer_times_out() {
    let clock = Manual::new();
    let (asker, sent) = asker(clock.clone(), Arc::new(Fake), Limits::default());
    let waits: Vec<_> = (1..=5).map(|n| asker.ask(&body(&format!("t{n}")))).collect();
    assert_eq!(asker.ask(&body("web1")).await, failed("busy"));
    assert_eq!(sent.lock().unwrap().len(), 1);
    clock.advance(1000).await;
    // The queue is still full.
    assert_eq!(asker.ask(&body("web1")).await, failed("busy"));
    clock.advance(1000).await;
    for wait in waits {
        assert_eq!(wait.await, failed("timeout"));
    }
    let names: Vec<Value> = sent
        .lock()
        .unwrap()
        .iter()
        .map(|line| line["test"]["name"].clone())
        .collect();
    assert_eq!(names, [json!("t1")]);
    // A late answer of a test that timed out is dropped.
    asker.answer(&json!({"id": 1, "answer": {"ok": true}}));
    // Rate: five in a second.
    let mut quick = Vec::new();
    for n in 0..5 {
        quick.push(asker.ask(&body("web1")));
        asker.answer(&json!({"id": last_id(&sent), "answer": {"ok": true, "n": n}}));
    }
    for one in quick {
        assert_eq!(one.await.0, 200);
    }
    assert_eq!(asker.ask(&body("web1")).await, failed("busy"));
    clock.advance(1000).await;
    let again = asker.ask(&body("web1"));
    asker.answer(&json!({"id": last_id(&sent), "answer": {"ok": true}}));
    assert_eq!(again.await.0, 200);
    // A body that is not a test is answered at once; a state that panics is bad_request.
    assert_eq!(asker.ask(&json!({"mode": "x"})).await, failed("bad_request"));
    let (broken, _) = self::asker(Manual::new(), Arc::new(Broken), Limits::default());
    assert_eq!(broken.ask(&body("web1")).await, failed("bad_request"));
}

#[tokio::test]
async fn a_send_that_fails_gives_timeout_with_the_real_clock() {
    let send: Sender = Arc::new(|_: &Value| panic!("closed"));
    let limits = Limits {
        timeout: Duration::from_millis(20),
        ..Limits::default()
    };
    let asker = Asker::new(kinds(), send, Arc::new(Fake), limits, Arc::new(SystemClock));
    assert_eq!(asker.ask(&body("web1")).await, failed("timeout"));
}

#[tokio::test]
async fn an_asker_that_is_dropped_ends_its_waits() {
    let (asker, _) = asker(Manual::new(), Arc::new(Fake), Limits::default());
    let one = asker.ask(&body("a"));
    drop(asker);
    assert_eq!(one.await, failed("timeout"));
}

#[test]
fn the_call_of_a_line_of_the_log_for_a_line_test() {
    let dir = TempDir::new();
    std::fs::create_dir(dir.join("logs")).unwrap();
    let file = dir.join("logs/audit.log");
    let entries = [
        json!({"ts": "2026-12-17T10:00:00.000Z", "event": "call", "tool": "ssh_exec", "kind": "ssh", "target": "web1", "command": "uptime", "decision": "allowed", "rule": "uptime", "ruleAt": "allow[0]", "rulesVersion": "ab".repeat(8)}),
        json!({"ts": "2026-12-17T10:00:01.000Z", "event": "call_start", "tool": "kubectl", "kind": "kube", "target": "lab", "args": ["get", "pods"], "decision": "allowed", "callId": "1"}),
        json!({"ts": "2026-12-17T10:00:02.000Z", "tool": "http_request", "kind": "http", "target": "api", "request": {"method": "GET", "path": "/", "body": false}, "decision": "refused", "reason": "no", "short": "no", "ruleAt": "none", "rulesVersion": 3}),
        json!({"ts": "2026-12-17T10:00:03.000Z", "event": "session_start"}),
        json!({"ts": "2026-12-17T10:00:04.000Z", "event": "call", "kind": "odd", "target": "x", "command": "y", "decision": "allowed"}),
        json!({"ts": "2026-12-17T10:00:05.000Z", "event": "call", "kind": "ssh", "target": 7, "command": "y", "decision": "allowed"}),
        json!({"ts": "2026-12-17T10:00:06.000Z", "event": "call", "kind": "ssh", "target": "web1", "decision": "refused"}),
    ];
    let lines: Vec<String> = entries.iter().map(|e| js::stringify(e) + "\n").collect();
    std::fs::write(&file, lines.concat()).unwrap();
    let found = std::fs::metadata(&file).unwrap();
    use std::os::unix::fs::MetadataExt;
    let place = |i: usize| {
        format!(
            "{}:{}:{}",
            found.dev(),
            found.ino(),
            lines[..i].iter().map(String::len).sum::<usize>()
        )
    };
    let env: Env = [("KSPROXY_STATE_DIR".to_string(), dir.path().to_string())].into();
    let state = State::new(env, kinds(), Options::default());
    let line = |i: usize| state.test_line("default", &place(i));
    assert_eq!(
        line(0),
        Some(
            json!({"kind": "ssh", "name": "web1", "input": "uptime", "logged": {"decision": "allowed", "ruleAt": "allow[0]", "rulesVersion": "ab".repeat(8)}})
        )
    );
    assert_eq!(
        line(1),
        Some(
            json!({"kind": "kubernetes", "name": "lab", "input": ["get", "pods"], "logged": {"decision": "allowed", "ruleAt": null, "rulesVersion": null}})
        )
    );
    assert_eq!(
        line(2),
        Some(
            json!({"kind": "http", "name": "api", "input": {"method": "GET", "path": "/", "body": false}, "logged": {"decision": "refused", "ruleAt": "none", "rulesVersion": null}})
        )
    );
    for i in 3..7 {
        assert_eq!(line(i), None, "{i}");
    }
    assert_eq!(state.test_line("default", "1:1:1"), None);
}

// The one that waits is out of time when the one with start is answered: it is not sent.
#[tokio::test]
async fn a_waiting_test_whose_time_is_up_is_not_sent() {
    // The time of the clock moves without the timers hearing of it.
    struct Still(std::sync::atomic::AtomicI64);
    impl Clock for Still {
        fn now(&self) -> i64 {
            self.0.load(std::sync::atomic::Ordering::SeqCst)
        }
        fn until(&self, _: i64) -> Boxed<'static, ()> {
            Box::pin(std::future::pending())
        }
    }
    let clock = Arc::new(Still(std::sync::atomic::AtomicI64::new(0)));
    let (asker, sent) = asker(clock.clone(), Arc::new(Fake), Limits::default());
    let first = asker.ask(&body("a"));
    let second = asker.ask(&body("b"));
    clock.0.store(2000, std::sync::atomic::Ordering::SeqCst);
    asker.answer(&json!({"id": 1, "answer": {"ok": true}}));
    assert_eq!(first.await.0, 200);
    assert_eq!(second.await, failed("timeout"));
    assert_eq!(sent.lock().unwrap().len(), 1);
}

#[test]
fn the_state_of_the_page_is_what_the_test_reads() {
    let dir = TempDir::new();
    let env: Env = [("KSPROXY_STATE_DIR".to_string(), dir.path().to_string())].into();
    let state: Arc<dyn TestState> = Arc::new(State::new(env, kinds(), Options::default()));
    assert!(state.projects().is_empty());
    assert_eq!(state.test_line("default", "1:1:1"), None);
}

#[tokio::test]
async fn when_the_test_with_start_times_out_the_next_one_goes() {
    let clock = Manual::new();
    let (asker, sent) = asker(clock.clone(), Arc::new(Fake), Limits::default());
    let first = asker.ask(&body("a"));
    clock.advance(1000).await;
    let _second = asker.ask(&body("b"));
    assert_eq!(sent.lock().unwrap().len(), 1);
    clock.advance(1000).await;
    assert_eq!(first.await, failed("timeout"));
    assert_eq!(sent.lock().unwrap().len(), 2);
}

// A state that knows one target of an own kind.
struct OwnShop;

impl TestState for OwnShop {
    fn projects(&self) -> Vec<String> {
        vec!["default".into()]
    }

    fn test_line(&self, _: &str, _: &str) -> Option<Value> {
        None
    }

    fn kind_of_label(&self, project: &str, label: &str, name: &str) -> Option<String> {
        (project == "default" && label == "shop" && name == "shop-eu").then(|| "shop".into())
    }
}

#[test]
fn the_kind_of_a_label_of_an_own_kind_comes_from_the_state_of_the_page() {
    let kinds = kinds();
    let message = |name: &str, label: &str| {
        let body = json!({"mode": "try", "project": "default", "kind": label, "name": name, "input": "orders list"});
        message_of(&kinds, &body, &OwnShop, 1000)
    };
    assert_eq!(message("shop-eu", "shop").unwrap()["kind"], "shop");
    assert_eq!(message("x", "shop"), Err("bad_request"));
    assert_eq!(message("shop-eu", "nope"), Err("bad_request"));
}
