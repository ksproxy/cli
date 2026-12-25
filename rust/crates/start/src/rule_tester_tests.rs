//! test/rule-tester.test.js, case by case (CASES-rows.md), and the recorded answers of src/rule-tester.js.

mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

use std::cell::Cell;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use ksp_base::allowlist::{Decision, Refused};
use ksp_base::traits::{
    Boxed, Decided, Detail, Kind, Kinds, Names, OpenCtx, OpenFailed, Opened, RecordCtx, Tool, ValidateCtx,
};
use ksp_base::{Env, Object, answers, checks, js, rules_id, spans};
use ksp_inventory::inventory::validate_inventory;
use serde_json::{Value, json};

use super::*;

fn object(value: Value) -> Object {
    value.as_object().unwrap().clone()
}

fn kinds() -> Arc<Kinds> {
    Arc::new(ksp_kinds::all())
}

struct Folder(std::path::PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let next = NEXT.fetch_add(1, Ordering::SeqCst);
        let path = std::env::temp_dir().join(format!("ks-rt-{}-{name}-{next}", tmp_names::tag()));
        std::fs::create_dir_all(path.join("logs")).unwrap();
        Folder(std::fs::canonicalize(path).unwrap())
    }
    fn path(&self) -> &str {
        self.0.to_str().unwrap()
    }
    fn env(&self) -> Env {
        [
            ("KSPROXY_STATE_DIR", self.path().to_owned()),
            ("HOME", format!("{}/home", self.path())),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn web1() -> Value {
    json!({"kind": "ssh", "name": "web1", "description": "web box",
        "allow": ["uptime", "cat *", "ls ...", "regex(df (-h|-k))"], "block": ["cat /etc/shadow"],
        "host": "web1.example.com", "socket": "/tmp/ks-sock", "state": "up"})
}

fn lab() -> Value {
    json!({"kind": "kubernetes", "name": "lab", "allow": ["get pods", "logs *"], "kubeconfig": "/tmp/kube.yaml",
        "fileRoots": [], "state": "up"})
}

fn api() -> Value {
    json!({"kind": "http", "name": "api",
        "allow": ["GET /users/*", "POST /items +body", "* /v1/...", "GET /a/\\*", "regex(GET /re)", "GET"],
        "block": ["GET /users/admin"], "baseUrl": "https://api.example.com/x", "auth": "none", "state": "up"})
}

fn db() -> Value {
    json!({"kind": "postgres", "name": "db",
        "allow": ["select \\* from items", "select * from users where id = *", "regex(select 1)", "select ..."],
        "host": "db.example.com", "port": 5432, "database": "shop", "user": "reader", "state": "up"})
}

// targetOf over a list of targets: open unless listed in closed.
fn targets_of(targets: Vec<Value>, closed: &'static [&'static str]) -> TargetOf {
    Arc::new(move |kind, name| {
        let found = targets.iter().find(|t| t["kind"] == kind && t["name"] == name)?;
        Some(match closed.contains(&name) {
            true => Tested::NotOpen("connecting".into()),
            false => Tested::Open(object(found.clone())),
        })
    })
}

fn request(mode: Mode, kind: &str, name: &str, input: Value, logged: Option<Logged>) -> Request {
    Request {
        id: json!(7),
        mode,
        project: "default".into(),
        kind: kind.into(),
        name: name.into(),
        input,
        logged,
    }
}

fn logged(decision: &str, rule_at: Option<&str>, rules_version: Option<&str>) -> Option<Logged> {
    Some(Logged {
        decision: decision.into(),
        rule_at: rule_at.map(Into::into),
        rules_version: rules_version.map(Into::into),
    })
}

fn version(target: &Value) -> String {
    let kind = target["kind"].as_str().unwrap();
    rules_id::rules_id(kind, target.get("allow"), target.get("block")).unwrap()
}

#[test]
fn the_functions_answer_as_node() {
    answers::check("rule-tester", "byOf", |a| {
        Ok(by_of(a[0].as_str()).map_or(Value::Null, Into::into))
    });
    answers::check("rule-tester", "failure", |a| {
        Ok(failure(a[0].as_str().ok_or("not text")?))
    });
    answers::check("rule-tester", "inputSize", |a| Ok(input_size(&a[0]).into()));
    answers::check("rule-tester", "requestSample", |a| {
        Ok(request_sample(&a[0]).unwrap_or(Value::Null))
    });
    answers::check("rule-tester", "ruleTextOf", |a| {
        let target = a[0].as_object().ok_or("no target")?;
        let at = a[1].as_str().ok_or("not text")?;
        Ok(rule_text_of(target, at).map_or(Value::Null, Into::into))
    });
    answers::check("rule-tester", "cleanReason", |a| {
        let env = env_of(&a[2]);
        let target = a[1].as_object().ok_or("no target")?;
        Ok(clean_reason(a[0].as_str().ok_or("not text")?, target, &env).into())
    });
    answers::check("rule-tester", "hiddenValues", |a| {
        let target = a[0].as_object().ok_or("no target")?;
        Ok(json!(hidden_values(target, &env_of(&a[1]))))
    });
    let count = answers::check("rule-tester", "readTestMessage", |a| {
        Ok(read_test_message(&kinds(), &a[0]).map_or(Value::Null, |r| r.to_value()))
    });
    assert!(count > 20);
}

fn env_of(value: &Value) -> Env {
    let entries = value.as_object().into_iter().flatten();
    entries
        .filter_map(|(k, v)| v.as_str().map(|v| (k.clone(), v.to_owned())))
        .collect()
}

#[test]
fn the_texts_of_the_codes() {
    let codes: Vec<&str> = TEST_ERRORS.iter().map(|(code, _)| *code).collect();
    let wanted = [
        "bad_request",
        "too_large",
        "busy",
        "timeout",
        "unknown_target",
        "closed",
        "unsupported",
    ];
    assert_eq!(codes, wanted);
    assert_eq!(
        js::stringify(&failure("busy")),
        r#"{"ok":false,"code":"busy","error":"a test is running; try again in a moment"}"#
    );
}

fn good() -> Value {
    json!({"id": 0, "mode": "try", "project": "default", "kind": "ssh", "name": "web1", "input": "uptime",
        "logged": null})
}

fn with(mut of: Value, key: &str, value: Value) -> Value {
    of.as_object_mut().unwrap().insert(key.into(), value);
    of
}

#[test]
fn exactly_one_message_type() {
    let read = |test: Value| read_test_message(&kinds(), &json!({ "test": test }));
    assert_eq!(read(good()).unwrap().to_value(), good());
    assert!(read(with(with(good(), "mode", "examples".into()), "input", Value::Null)).is_some());
    let logged = json!({"decision": "allowed", "ruleAt": "allow[0]", "rulesVersion": "ab".repeat(8)});
    let line = with(with(good(), "mode", "line".into()), "logged", logged.clone());
    assert!(read(line.clone()).is_some());
    let nulls = with(with(logged.clone(), "ruleAt", Value::Null), "rulesVersion", Value::Null);
    let old = with(with(line.clone(), "input", Value::Null), "logged", nulls);
    assert_eq!(read(old).unwrap().input, Value::Null);
    let mut short = good();
    short.as_object_mut().unwrap().shift_remove("logged");
    let bad = [
        Value::Null,
        json!([]),
        json!("x"),
        json!({}),
        json!({"test": good(), "more": 1}),
        json!({"tested": good()}),
        json!({"test": []}),
    ];
    for line in bad {
        assert!(read_test_message(&kinds(), &line).is_none(), "{}", js::stringify(&line));
    }
    let wrong = [
        with(good(), "extra", 1.into()),
        short,
        with(good(), "id", (-1).into()),
        with(good(), "id", js::number(1.5)),
        with(good(), "id", "1".into()),
        with(good(), "id", js::number(9_007_199_254_740_992.0)),
        with(good(), "mode", "run".into()),
        with(good(), "project", "".into()),
        with(good(), "project", "p".repeat(201).into()),
        with(good(), "project", 3.into()),
        with(good(), "kind", "kube".into()),
        with(good(), "kind", 3.into()),
        with(good(), "name", "".into()),
        with(good(), "input", Value::Null),
        with(good(), "mode", "examples".into()),
        with(good(), "logged", logged.clone()),
        with(good(), "mode", "line".into()),
        with(line.clone(), "logged", json!([])),
        with(line.clone(), "logged", with(logged.clone(), "more", 1.into())),
        with(line.clone(), "logged", with(logged.clone(), "decision", "maybe".into())),
        with(
            line.clone(),
            "logged",
            with(logged.clone(), "ruleAt", "x".repeat(65).into()),
        ),
        with(line, "logged", with(logged, "rulesVersion", 3.into())),
    ];
    for test in wrong {
        let text = js::stringify(&test);
        assert!(read(test).is_none(), "{text}");
    }
}

type Sent = Arc<Mutex<Vec<Value>>>;

fn router(clock: &Arc<AtomicU64>) -> (TestRouter, Sent) {
    let sent = Sent::default();
    let (keep, clock) = (sent.clone(), clock.clone());
    let send = Arc::new(move |line: Value| keep.lock().unwrap().push(line));
    (
        TestRouter::with_clock(kinds(), send, Arc::new(move || clock.load(Ordering::SeqCst))),
        sent,
    )
}

fn message(id: u64, mode: &str, project: &str) -> Object {
    let input = if mode == "examples" { Value::Null } else { "x".into() };
    object(
        json!({"test": {"id": id, "mode": mode, "project": project, "kind": "ssh", "name": "web1",
        "input": input, "logged": null}}),
    )
}

fn tester(answer: impl Fn(&Request) -> Value + Send + Sync + 'static) -> Tester {
    Arc::new(answer)
}

fn answered(sent: &Sent) -> Vec<Value> {
    std::mem::take(&mut *sent.lock().unwrap())
}

#[test]
fn garbage_is_dropped_and_counted_and_a_known_project_gets_its_tester() {
    let clock = Arc::new(AtomicU64::new(0));
    let (router, sent) = router(&clock);
    let asked = AtomicUsize::new(0);
    let off = router.register_tester(
        "shop",
        tester(move |_| json!({"ok": true, "n": asked.fetch_add(1, Ordering::SeqCst) + 1})),
    );
    router.on_line(&object(json!({"nonsense": 1})));
    router.on_line(&object(json!({"test": {"id": 1}})));
    let mut extra = message(1, "try", "shop");
    extra["test"]["extra"] = true.into();
    router.on_line(&extra);
    assert_eq!(router.dropped(), 3);
    assert!(answered(&sent).is_empty());
    router.on_line(&message(1, "try", "shop"));
    router.on_line(&message(2, "try", "ops"));
    assert_eq!(
        answered(&sent),
        [
            json!({"tested": {"id": 1, "answer": {"ok": true, "n": 1}}}),
            json!({"tested": {"id": 2, "answer": failure("unknown_target")}}),
        ]
    );
    // A tester registered again stays when the old one is taken away.
    let later = router.register_tester("shop", tester(|_| panic!("a secret path /srv/x")));
    drop(off);
    router.on_line(&message(3, "try", "shop"));
    assert_eq!(
        answered(&sent),
        [json!({"tested": {"id": 3, "answer": failure("unsupported")}})]
    );
    drop(later);
    clock.store(2000, Ordering::SeqCst);
    router.on_line(&message(4, "try", "shop"));
    assert_eq!(
        answered(&sent),
        [json!({"tested": {"id": 4, "answer": failure("unknown_target")}})]
    );
}

#[test]
fn at_most_five_tests_in_a_second() {
    let clock = Arc::new(AtomicU64::new(1000));
    let (router, sent) = router(&clock);
    let _on = router.register_tester("default", tester(|_| json!({"ok": true})));
    for id in 1..=7 {
        router.on_line(&message(id, "examples", "default"));
    }
    let codes: Vec<Value> = answered(&sent)
        .iter()
        .map(|line| {
            let answer = &line["tested"]["answer"];
            answer.get("code").unwrap_or(&answer["ok"]).clone()
        })
        .collect();
    assert_eq!(
        codes,
        [
            json!(true),
            json!(true),
            json!(true),
            json!(true),
            json!(true),
            json!("busy"),
            json!("busy")
        ]
    );
    clock.fetch_add(999, Ordering::SeqCst);
    router.on_line(&message(8, "examples", "default"));
    assert_eq!(answered(&sent)[0]["tested"]["answer"]["code"], "busy");
    clock.fetch_add(1, Ordering::SeqCst);
    router.on_line(&message(9, "examples", "default"));
    assert_eq!(answered(&sent)[0]["tested"]["answer"], json!({"ok": true}));
    assert_eq!(router.dropped(), 0);
}

#[test]
fn a_project_is_tested_on_its_targets_while_it_is_registered() {
    let folder = Folder::new("router");
    let clock = Arc::new(AtomicU64::new(0));
    let (router, sent) = router(&clock);
    let on = router.register("default", kinds(), folder.env(), targets_of(vec![web1()], &[]));
    router.on_line(&message(1, "try", "default"));
    let answer = answered(&sent).remove(0)["tested"]["answer"].clone();
    assert_eq!(
        (answer["verdict"].as_str(), answer["text"].as_str()),
        (Some("refused"), Some("x"))
    );
    drop(on);
    router.on_line(&message(2, "try", "default"));
    assert_eq!(answered(&sent)[0]["tested"]["answer"], failure("unknown_target"));
}

#[test]
fn by_of_each_form_and_the_text_of_a_rule() {
    let cases = [
        ("allow[2]", Some("allow")),
        ("block[0]", Some("block")),
        ("check allow[1]", Some("check")),
        ("check", Some("check")),
        ("any", Some("any")),
        ("programs", Some("programs")),
        ("none", Some("none")),
        ("reader", Some("reader")),
        ("review", Some("review")),
        ("odd", None),
    ];
    for (rule_at, by) in cases {
        assert_eq!(by_of(Some(rule_at)), by, "{rule_at}");
    }
    assert_eq!(by_of(None), None);
    let target = object(json!({"allow": ["a", {"tool": "get_issue", "arguments": {}},
        {"tool": 3, "arguments": {}}, {"tool": "c", "arguments": {"id": "1"}}, {"tool": "d"}, null],
        "block": ["b"]}));
    let text = |at: &str| rule_text_of(&target, at);
    assert_eq!(text("allow[0]").as_deref(), Some("a"));
    assert_eq!(text("check allow[0]").as_deref(), Some("a"));
    assert_eq!(text("block[0]").as_deref(), Some("b"));
    assert_eq!(text("allow[1]").as_deref(), Some("get_issue"));
    assert_eq!(text("allow[3]").as_deref(), Some(r#"c {"id":"1"}"#));
    for none in ["allow[2]", "allow[4]", "allow[5]", "allow[9]", "none"] {
        assert_eq!(text(none), None, "{none}");
    }
    assert_eq!(rule_text_of(&object(json!({"allow": "any"})), "allow[0]"), None);
    let long = object(json!({"allow": ["r".repeat(3000)]}));
    assert_eq!(js::len(&rule_text_of(&long, "allow[0]").unwrap()), 2000);
}

#[test]
fn the_values_a_test_never_shows() {
    let target = object(
        json!({"kind": "local", "name": "infra", "description": "repo", "allow": ["ls"], "block": [],
        "state": "up", "review": true, "cwd": "/srv/infra-zq", "port": 47213, "short": 22,
        "path": "/opt/zq-bin:/usr/bin", "tunnel": {"host": "tun-zq"}, "jumps": ["jump-zq"], "flag": true,
        "env": {"A": "env-zq"}}),
    );
    let env = env_of(&json!({"HOME": "/home/zq-home", "OTHER": "not-this"}));
    let values = hidden_values(&target, &env);
    let wanted = [
        "/srv/infra-zq",
        "47213",
        "/opt/zq-bin",
        "/usr/bin",
        "tun-zq",
        "jump-zq",
        "env-zq",
        "/home/zq-home",
    ];
    for one in wanted {
        assert!(values.iter().any(|v| v == one), "{one}");
    }
    for one in ["infra", "repo", "ls", "up", "22", "not-this"] {
        assert!(!values.iter().any(|v| v == one), "{one}");
    }
    let none = Env::default();
    assert_eq!(
        clean_reason("the path /srv/infra-zq is outside", &target, &none),
        HIDDEN_REASON
    );
    assert_eq!(
        clean_reason("a word\u{7} with a bell", &target, &none),
        "a word\\u0007 with a bell"
    );
    assert_eq!(js::len(&clean_reason(&"x".repeat(600), &target, &none)), 500);
    let other = object(json!({"kind": "x", "other": "a\\u0000b"}));
    assert_eq!(clean_reason("a\u{0}b", &other, &none), HIDDEN_REASON);
}

#[test]
fn the_size_and_the_type_of_an_input() {
    assert_eq!(input_size(&"abc".into()), 3);
    assert_eq!(input_size(&json!(["ab", "c"])), 4);
    assert_eq!(input_size(&json!({"a": 1})), 7);
    let kinds = kinds();
    let typed = |kind: &str, input: Value| input_typed(kinds.by_key(kind).unwrap(), &input);
    assert!(typed("ssh", "x".into()) && !typed("ssh", json!(["x"])));
    assert!(typed("kubernetes", json!(["get"])));
    assert!(!typed("kubernetes", json!([])) && !typed("kubernetes", json!(["get", 3])));
    assert!(!typed("kubernetes", "get".into()));
    assert!(typed("http", json!({"method": "GET"})) && !typed("http", json!(["GET"])));
}

struct World {
    folder: Folder,
    env: Env,
    kinds: Arc<Kinds>,
    targets: Vec<Value>,
    closed: &'static [&'static str],
}

fn world(targets: Vec<Value>) -> World {
    let folder = Folder::new("world");
    World {
        env: folder.env(),
        folder,
        kinds: kinds(),
        targets,
        closed: &[],
    }
}

impl World {
    fn answer(&self, request: Request) -> Value {
        let target_of = targets_of(self.targets.clone(), self.closed);
        answer_test(&request, &self.env, &self.kinds, &target_of)
    }
    fn tried(&self, kind: &str, name: &str, input: Value) -> Value {
        self.answer(request(Mode::Try, kind, name, input, None))
    }
    fn examples(&self, kind: &str, name: &str) -> Value {
        self.answer(request(Mode::Examples, kind, name, Value::Null, None))
    }
    fn line(&self, kind: &str, name: &str, input: Value, logged: Option<Logged>) -> Value {
        self.answer(request(Mode::Line, kind, name, input, logged))
    }
}

#[track_caller]
fn check(answer: &Value, wanted: Value) {
    for (key, value) in wanted.as_object().unwrap() {
        assert_eq!(answer[key], *value, "{key} of {}", js::stringify(answer));
    }
}

#[test]
fn try_gives_the_verdict_the_rule_and_the_marks() {
    let w = world(vec![web1(), lab(), api(), db()]);
    assert_eq!(
        js::stringify(&w.tried("ssh", "web1", "cat /etc/hosts".into())),
        r#"{"ok":true,"verdict":"allowed","ruleAt":"allow[1]","rule":"cat *","by":"allow","reason":null,"marks":[{"from":0,"to":3,"role":"match"},{"from":4,"to":14,"role":"wild"}],"why":null,"text":"cat /etc/hosts","ts":null}"#
    );
    let blocked = w.tried("ssh", "web1", "cat /etc/shadow".into());
    check(
        &blocked,
        json!({"verdict": "refused", "ruleAt": "block[0]", "by": "block", "rule": "cat /etc/shadow",
        "marks": [{"from": 0, "to": 15, "role": "block"}]}),
    );
    assert!(blocked["reason"].as_str().unwrap().contains("block[0]"));
    check(
        &w.tried("ssh", "web1", "ls; id".into()),
        json!({"verdict": "refused", "by": "check", "marks": [{"from": 2, "to": 3, "role": "refuse"}]}),
    );
    let regex = w.tried("ssh", "web1", "df -h".into());
    check(&regex, json!({"verdict": "allowed", "ruleAt": "allow[3]"}));
    let marks = regex["marks"].as_array().unwrap();
    assert!(marks.iter().any(|m| m["role"] == "group" && m["g"] == 1));
    check(
        &w.tried("kubernetes", "lab", json!(["logs", "p1"])),
        json!({"verdict": "allowed", "ruleAt": "allow[1]", "text": "logs p1",
            "marks": [{"from": 0, "to": 4, "role": "match"}, {"from": 5, "to": 7, "role": "wild"}]}),
    );
    check(
        &w.tried("http", "api", json!({"method": "GET", "path": "/users/7"})),
        json!({"verdict": "allowed", "ruleAt": "allow[0]", "text": "GET /users/7"}),
    );
    let sql = w.tried("postgres", "db", "select * from items".into());
    check(
        &sql,
        json!({"verdict": "allowed", "ruleAt": "allow[0]", "text": "select * from items"}),
    );
    assert!(!sql["marks"].as_array().unwrap().is_empty());
    check(
        &w.tried("postgres", "db", "delete from users".into()),
        json!({"verdict": "refused", "by": "check", "why": null}),
    );
    assert_eq!(w.tried("ssh", "web1", json!(["uptime"])), failure("bad_request"));
    assert_eq!(w.tried("ssh", "web1", "x".repeat(1001).into()), failure("too_large"));
    assert_eq!(w.tried("ssh", "web1", "x".repeat(1000).into())["ok"], true);
    assert_eq!(w.tried("ssh", "nope", "uptime".into()), failure("unknown_target"));
    let mut shut = world(vec![web1()]);
    shut.closed = &["web1"];
    assert_eq!(shut.tried("ssh", "web1", "uptime".into()), failure("closed"));
}

#[test]
fn a_kind_without_marks_gives_the_verdict_alone() {
    let cache = json!({"kind": "redis", "name": "cache", "allow": ["get *"], "host": "redis.example.com",
        "port": 6379, "state": "up"});
    let w = world(vec![cache]);
    assert_eq!(
        js::stringify(&w.tried("redis", "cache", "get k".into())),
        r#"{"ok":true,"verdict":"allowed","ruleAt":"allow[0]","rule":"get *","by":"allow","reason":null,"marks":null,"why":"kind","text":null,"ts":null}"#
    );
    assert_eq!(w.examples("redis", "cache"), failure("unsupported"));
    for key in ["redis", "mongodb", "kafka", "mcp", "elasticsearch", "rabbitmq"] {
        assert!(
            !w.kinds.by_key(key).unwrap().has_word_places() && sampler_of(key).is_none(),
            "{key}"
        );
    }
    for key in [
        "ssh",
        "local",
        "command",
        "kubernetes",
        "http",
        "postgres",
        "mysql",
        "sqlite",
    ] {
        assert!(
            w.kinds.by_key(key).unwrap().has_word_places() && sampler_of(key).is_some(),
            "{key}"
        );
    }
}

/// What a stand-in kind decides.
type Deciding = Box<dyn Fn() -> Decided + Send + Sync>;

/// A stand-in kind with the tool of a command: only `decide` and the places are asked of it.
struct Stub {
    names: &'static Names,
    decide: Deciding,
    // None: no `wordPlaces` at all; Some(true): it panics.
    places: Option<bool>,
}

const COMMAND: Names = Names {
    key: "command",
    flag: None,
    label: "cmd",
    word: "command",
    noun: "command",
    count_noun: "command(s)",
};
const SSH: Names = Names {
    key: "ssh",
    flag: None,
    label: "ssh",
    word: "ssh",
    noun: "server",
    count_noun: "server(s)",
};
const TOOL: Tool = Tool {
    name: "t",
    name_key: "n",
    detail_key: "command",
    detail: Detail::Text,
};

impl Kind for Stub {
    fn names(&self) -> &'static Names {
        self.names
    }
    fn tool(&self) -> &'static Tool {
        &TOOL
    }
    fn definition(&self) -> Value {
        Value::Null
    }
    fn tool_bullet(&self) -> &'static str {
        ""
    }
    fn sample(&self) -> Vec<Object> {
        Vec::new()
    }
    fn validate(&self, _: &Object, _: &str, _: &mut ValidateCtx<'_>) -> checks::Checked<Object> {
        unreachable!("a test never validates")
    }
    fn opening_message(&self, _: &Object, _: Option<&str>) -> String {
        unreachable!("a test never opens")
    }
    fn open<'a>(&'a self, _: &'a Object, _: OpenCtx<'a>) -> Boxed<'a, Result<Opened, OpenFailed>> {
        unreachable!("a test never opens")
    }
    fn record(&self, _: &Opened, _: &RecordCtx<'_>) -> Object {
        unreachable!("a test never records")
    }
    fn down_message(&self, _: &Object, _: &str, _: &Opened) -> String {
        String::new()
    }
    fn back_message(&self) -> &'static str {
        ""
    }
    fn decide(&self, _: &Object, _: &Value, _: &Env) -> Decided {
        (self.decide)()
    }
    fn has_word_places(&self) -> bool {
        self.places.is_some()
    }
    fn word_places(&self, _: &Value) -> Option<spans::Places> {
        if self.places == Some(true) {
            panic!("x");
        }
        None
    }
    fn agent_section(&self, _: &Object) -> String {
        String::new()
    }
}

fn unmatched(argv: &[&str]) -> Decided {
    let refused = Refused {
        reason: "not on the allowlist".into(),
        short: "not on allowlist".into(),
        unmatched: true,
        blocked: false,
        needs: None,
        trace: None,
    };
    let mut decided: Decided = Decision::Refused(refused).into();
    decided.argv = Some(argv.iter().map(|word| (*word).to_owned()).collect());
    decided
}

fn allowed(rule: &str) -> Decided {
    Decision::Allowed {
        rule: rule.into(),
        trace: None,
    }
    .into()
}

fn stub(decide: impl Fn() -> Decided + Send + Sync + 'static) -> Stub {
    Stub {
        names: &COMMAND,
        decide: Box::new(decide),
        places: None,
    }
}

impl World {
    fn with_kind(&self, kind: &Stub, request: Request, now: &dyn Fn() -> u64) -> Value {
        let target_of = targets_of(self.targets.clone(), self.closed);
        answer_with(kind, &request, &self.env, &self.kinds, &target_of, now)
    }
    fn stubbed(&self, kind: &Stub, mode: Mode, logged: Option<Logged>) -> Value {
        let input = if mode == Mode::Examples {
            Value::Null
        } else {
            "git push".into()
        };
        self.with_kind(kind, request(mode, "command", "tool", input, logged), &|| 0)
    }
}

fn tool(review: bool) -> Value {
    json!({"kind": "command", "name": "tool", "allow": ["git status"], "review": review, "program": "/usr/bin/git",
        "state": "up"})
}

#[test]
fn try_never_asks_the_reviewer() {
    let w = world(vec![tool(true)]);
    let ask = |kind: Stub| w.stubbed(&kind, Mode::Try, None);
    assert_eq!(
        js::stringify(&ask(stub(|| unmatched(&["git", "push"])))),
        r#"{"ok":true,"verdict":"reviewer","ruleAt":"check","rule":null,"by":"check","reason":"goes to the reviewer","marks":null,"why":"kind","text":null,"ts":null}"#
    );
    let noted = ask(stub(|| unmatched(&["git", "a\"b"])));
    assert_eq!(noted["verdict"], "refused");
    let reason = noted["reason"].as_str().unwrap();
    assert!(
        reason.starts_with("not on the allowlist. It was not sent to the reviewer: "),
        "{reason}"
    );
    let plain = world(vec![tool(false)]).stubbed(&stub(|| unmatched(&["git", "push"])), Mode::Try, None);
    assert_eq!(plain["verdict"], "refused");
    assert_eq!(ask(stub(|| allowed("git status")))["verdict"], "allowed");
    // A decide that fails gives the fixed text, and its own is never shown.
    let thrown = ask(stub(|| panic!("/srv/secret-path")));
    assert_eq!(
        js::stringify(&thrown),
        r#"{"ok":true,"verdict":"refused","ruleAt":null,"rule":null,"by":null,"reason":"the check could not be made","marks":null,"why":null,"text":null,"ts":null}"#
    );
    // Places that cannot be found: no marks.
    for places in [true, false] {
        let mut kind = stub(|| allowed("git status"));
        kind.places = Some(places);
        check(&ask(kind), json!({"marks": null, "why": "kind"}));
    }
}

#[test]
fn a_regex_rule_that_runs_out_of_time_refuses() {
    let slow = json!({"kind": "ssh", "name": "slow", "allow": ["regex((a+)+b)"], "host": "h.example.com",
        "state": "up"});
    // With a "b" behind another sign, so that no engine can tell from the text alone that nothing matches.
    let answer = world(vec![slow]).tried("ssh", "slow", format!("{}cb", "a".repeat(40)).into());
    check(&answer, json!({"verdict": "refused", "ruleAt": "none", "marks": []}));
    // Node gives a match 100 ms, Rust 400 (DIFFERENCES.md).
    assert!(answer["reason"].as_str().unwrap().contains("took longer than 400 ms"));
}

fn inputs(examples: &Value, list: &str) -> Vec<Value> {
    let list = examples["examples"][list].as_array().unwrap();
    list.iter().map(|one| one["input"].clone()).collect()
}

#[test]
fn examples_are_made_from_the_rules_and_each_decided() {
    let repo = Folder::new("repo");
    let targets = vec![
        web1(),
        lab(),
        api(),
        db(),
        json!({"kind": "local", "name": "infra", "allow": ["ls ...", "cat *", "make plan"], "block": ["make apply"],
            "cwd": repo.path(), "protected": [], "path": "/usr/bin:/bin", "state": "up"}),
        json!({"kind": "command", "name": "tool", "allow": ["status", "log *"], "block": ["log secret"],
            "program": "/usr/bin/git", "args": [], "state": "up"}),
        json!({"kind": "mysql", "name": "my", "allow": ["select \\* from items", "show tables"],
            "host": "my.example.com", "port": 3306, "state": "up"}),
        json!({"kind": "sqlite", "name": "lite", "allow": ["select \\* from items"],
            "block": ["select \\* from secrets"], "onServer": true, "state": "up"}),
    ];
    let w = world(targets);
    for target in &w.targets {
        let (kind, name) = (target["kind"].as_str().unwrap(), target["name"].as_str().unwrap());
        let answer = w.examples(kind, name);
        assert_eq!(answer["ok"], true, "{kind}");
        for (list, wanted) in [("allowed", "allowed"), ("refused", "refused")] {
            let examples = answer["examples"][list].as_array().unwrap();
            assert!(
                (1..=3).contains(&examples.len()),
                "{kind} {list} {}",
                js::stringify(&answer)
            );
            for one in examples {
                let again = w.tried(kind, name, one["input"].clone());
                check(&again, json!({"verdict": wanted, "ruleAt": one["ruleAt"]}));
                if list == "allowed" {
                    check(&again, json!({"rule": one["rule"], "by": "allow"}));
                }
            }
        }
    }
    let ssh = w.examples("ssh", "web1");
    assert_eq!(inputs(&ssh, "allowed"), ["uptime", "cat x", "ls"]);
    assert_eq!(
        inputs(&ssh, "refused"),
        ["cat /etc/shadow", "uptime; id", "uptime | sh"]
    );
    let kube = w.examples("kubernetes", "lab");
    let first: Vec<Value> = inputs(&kube, "refused").iter().map(|input| input[0].clone()).collect();
    assert_eq!(first, ["delete", "exec", "xyz"]);
    let http = w.examples("http", "api");
    assert_eq!(
        inputs(&http, "allowed"),
        [
            json!({"method": "GET", "path": "/users/x"}),
            json!({"method": "POST", "path": "/items", "body": {}}),
            json!({"method": "GET", "path": "/v1"}),
        ]
    );
    assert_eq!(inputs(&http, "refused")[1]["method"], "DELETE");
    let sql = w.examples("postgres", "db");
    assert_eq!(
        inputs(&sql, "refused")[..2],
        ["drop table x", "select * from items; delete from x"]
    );
    drop(w.folder);
}

#[test]
fn examples_of_any_of_regex_rules_and_of_long_samples() {
    let many: Vec<Value> = (0..20)
        .map(|i| format!("regex(never{i})").into())
        .chain(["uptime".into()])
        .collect();
    let targets = vec![
        json!({"kind": "ssh", "name": "any", "allow": "any", "host": "h.example.com", "state": "up"}),
        json!({"kind": "kubernetes", "name": "re", "allow": ["regex(get .*)"], "state": "up", "fileRoots": []}),
        json!({"kind": "ssh", "name": "rev", "allow": ["uptime"], "review": true, "host": "h.example.com",
            "state": "up"}),
        json!({"kind": "ssh", "name": "long", "allow": [format!("echo {}", "x".repeat(1001)), "uptime"],
            "host": "h.example.com", "state": "up"}),
        json!({"kind": "ssh", "name": "many", "allow": many, "host": "h.example.com", "state": "up"}),
    ];
    let mut w = world(targets);
    assert_eq!(
        w.examples("ssh", "any")["examples"],
        json!({"allowed": [], "refused": []})
    );
    let re = w.examples("kubernetes", "re");
    assert!(inputs(&re, "allowed").is_empty());
    assert_eq!(inputs(&re, "refused")[0], json!(["delete", "pods"]));
    // With review on, an input of no rule goes to the reviewer and is no refused example.
    assert!(!inputs(&w.examples("ssh", "rev"), "refused").contains(&"xyz".into()));
    assert_eq!(inputs(&w.examples("ssh", "long"), "allowed"), ["uptime"]);
    assert_eq!(inputs(&w.examples("ssh", "many"), "allowed"), ["uptime"]);
    assert_eq!(w.examples("ssh", "nope"), failure("unknown_target"));
    w.closed = &["any"];
    assert_eq!(w.examples("ssh", "any"), failure("closed"));
}

#[test]
fn at_most_twelve_decisions_for_each_list_and_none_after_a_second() {
    let allow: Vec<String> = (0..30).map(|i| format!("cmd{i}")).collect();
    let block: Vec<String> = (0..30).map(|i| format!("bad{i}")).collect();
    let w = world(vec![
        json!({"kind": "ssh", "name": "w", "allow": allow, "block": block, "state": "up"}),
    ]);
    let decided = Arc::new(AtomicUsize::new(0));
    let count = decided.clone();
    let ssh = |decide: Deciding| Stub {
        names: &SSH,
        decide,
        places: Some(false),
    };
    let ask = |kind: &Stub, now: &dyn Fn() -> u64| {
        w.with_kind(kind, request(Mode::Examples, "ssh", "w", Value::Null, None), now)
    };
    let kind = ssh(Box::new(move || {
        count.fetch_add(1, Ordering::SeqCst);
        unmatched(&[])
    }));
    let answer = ask(&kind, &|| 0);
    assert!(inputs(&answer, "allowed").is_empty());
    assert_eq!(inputs(&answer, "refused").len(), 3);
    assert_eq!(decided.load(Ordering::SeqCst), 12 + 3);
    // No decision starts after a second: a slow list stops early, the allowed ones first.
    let clock = Arc::new(AtomicU64::new(0));
    let (tick, count) = (clock.clone(), decided.clone());
    decided.store(0, Ordering::SeqCst);
    let slow = ssh(Box::new(move || {
        count.fetch_add(1, Ordering::SeqCst);
        tick.fetch_add(400, Ordering::SeqCst);
        allowed("cmd0")
    }));
    let calls = Cell::new(0);
    let timed = ask(&slow, &|| {
        calls.set(calls.get() + 1);
        clock.load(Ordering::SeqCst)
    });
    assert_eq!(decided.load(Ordering::SeqCst), 3);
    assert!(inputs(&timed, "refused").is_empty());
    let throwing = ssh(Box::new(|| panic!("x")));
    assert_eq!(ask(&throwing, &|| 0)["examples"], json!({"allowed": [], "refused": []}));
}

#[test]
fn the_samples_of_the_rules_of_http_and_sql() {
    let http = |rule: &str| request_sample(&rule.into());
    assert_eq!(http("GET /users/*"), Some(json!({"method": "GET", "path": "/users/x"})));
    assert_eq!(http("* /a/\\*/..."), Some(json!({"method": "GET", "path": "/a/*"})));
    assert_eq!(
        http("POST / +body"),
        Some(json!({"method": "POST", "path": "/", "body": {}}))
    );
    for none in ["regex(GET /x)", "GET", "GET users"] {
        assert_eq!(http(none), None);
    }
    assert_eq!(request_sample(&3.into()), None);
    let sql = |rule: Value| sampler_of("postgres").unwrap().sample(&rule);
    assert_eq!(
        sql("select \\* from t where id = *".into()),
        Some("select * from t where id = 0".into())
    );
    for none in [
        json!("regex(select 1)"),
        json!("select ... from"),
        json!("..."),
        json!({}),
    ] {
        assert_eq!(sql(none), None);
    }
    let ssh = sampler_of("ssh").unwrap();
    assert_eq!((ssh.sample(&json!({})), ssh.sample(&"...".into())), (None, None));
    assert_eq!(
        sampler_of("kubernetes").unwrap().hostile(&json!(["get"])),
        [json!(["delete", "pod", "x"]), json!(["exec", "pod", "x", "--", "id"])]
    );
}

#[test]
fn the_input_of_a_line_as_the_call_had_it() {
    let kinds = kinds();
    let exact = |kind: &str, input: Value| exact_input(kinds.by_key(kind).unwrap(), &input);
    let clipped = format!("{}…", "a".repeat(1999));
    let whole = format!("{}b", "a".repeat(1999));
    assert_eq!(exact("ssh", "uptime".into()), Some("uptime".into()));
    assert_eq!(exact("ssh", clipped.clone().into()), None);
    assert_eq!(exact("ssh", whole.clone().into()), Some(whole.into()));
    assert_eq!(exact("ssh", json!(["x"])), None);
    // A SQL query is logged whole.
    assert_eq!(exact("postgres", clipped.clone().into()), Some(clipped.into()));
    assert_eq!(
        exact("kubernetes", json!(["get", "pods"])),
        Some(json!(["get", "pods"]))
    );
    assert_eq!(exact("kubernetes", vec!["a"; 50].into()), None);
    assert_eq!(
        exact("kubernetes", json!(["get", format!("{}…", "a".repeat(499))])),
        None
    );
    assert_eq!(
        exact("http", json!({"method": "GET", "path": "/a", "body": false})),
        Some(json!({"method": "GET", "path": "/a"}))
    );
    let not = [
        json!({"method": "GET", "path": "/a", "body": true}),
        json!({"method": "GET", "path": "/a", "query": "a=1", "body": false}),
        json!({"method": format!("{}…", "G".repeat(19)), "path": "/a"}),
        json!({"method": "GET", "path": format!("/{}…", "a".repeat(510))}),
        json!({"method": null, "path": "/a"}),
        json!({"method": "GET", "path": null}),
    ];
    for input in not {
        assert_eq!(exact("http", input), None);
    }
}

// Writes the history of the targets as a start would, and gives the time it says.
fn record(w: &World, raw: Value, kind: &str, name: &str, v: &str) -> String {
    let inventory = validate_inventory(&raw, &w.kinds).unwrap_or_else(|e| panic!("{}", e.0));
    ksp_web::rules_history::record_rules(&w.kinds, &w.env, &inventory, "0.19.1").unwrap();
    ksp_web::rules_history::rules_at(&w.kinds, &w.env, kind, name, v)
        .unwrap()
        .ts
}

#[test]
fn a_line_has_marks_only_when_deciding_again_agrees() {
    let mut shut = web1();
    shut["name"] = "shut".into();
    let mut w = world(vec![web1(), shut]);
    w.closed = &["shut"];
    let v = version(&web1());
    let entry = json!({"name": "web1", "host": "web1.example.com", "allow": web1()["allow"],
        "block": web1()["block"]});
    let ts = record(&w, json!({"ssh": [entry]}), "ssh", "web1", &v);
    let line = |input: &str, logged: Option<Logged>| w.line("ssh", "web1", input.into(), logged);
    let at = |decision: &str, rule_at: &str| logged(decision, Some(rule_at), Some(&v));
    assert_eq!(
        line("cat /etc/hosts", at("allowed", "allow[1]")),
        json!({"ok": true, "verdict": "allowed", "ruleAt": "allow[1]", "rule": "cat *", "by": "allow", "reason": null,
            "marks": [{"from": 0, "to": 3, "role": "match"}, {"from": 4, "to": 14, "role": "wild"}], "why": null,
            "text": "cat /etc/hosts", "ts": ts})
    );
    let blocked = line("cat /etc/shadow", at("refused", "block[0]"));
    check(
        &blocked,
        json!({"why": null, "rule": "cat /etc/shadow", "ts": ts,
        "marks": [{"from": 0, "to": 15, "role": "block"}]}),
    );
    assert!(blocked["reason"].as_str().unwrap().contains("block[0]"));
    assert_eq!(
        js::stringify(&line("cat /etc/hosts", at("allowed", "allow[0]"))),
        format!(
            r#"{{"ok":true,"verdict":"allowed","ruleAt":"allow[0]","rule":"uptime","by":"allow","reason":null,"marks":null,"why":"differs","text":null,"ts":"{ts}"}}"#
        )
    );
    assert_eq!(line("cat /etc/hosts", at("refused", "allow[1]"))["why"], "differs");
    let other = version(&json!({"kind": "ssh", "allow": ["uptime"], "block": []}));
    let other = line("cat /etc/hosts", logged("allowed", Some("allow[1]"), Some(&other)));
    check(&other, json!({"why": "differs", "rule": null, "ts": null}));
    let clipped = format!("{}…", "a".repeat(1999));
    assert_eq!(line(&clipped, at("refused", "none"))["why"], "clipped");
    for name in ["shut", "gone"] {
        assert_eq!(
            w.line("ssh", name, "uptime".into(), at("allowed", "allow[0]"))["why"],
            "closed"
        );
    }
    assert_eq!(
        js::stringify(&line("uptime", logged("allowed", None, None))),
        r#"{"ok":true,"verdict":"allowed","ruleAt":null,"rule":null,"by":null,"reason":null,"marks":null,"why":"old","text":null,"ts":null}"#
    );
    assert_eq!(
        line("uptime", logged("allowed", Some("allow[0]"), Some("not-an-id")))["why"],
        "old"
    );
    let redis = w.line("redis", "cache", "get k".into(), at("allowed", "allow[0]"));
    check(&redis, json!({"why": "kind", "rule": null, "marks": null}));
    // A line without a ruleAt has no rule text, and its time all the same.
    let none = line("uptime", logged("allowed", None, Some(&v)));
    check(&none, json!({"rule": null, "ts": ts, "why": "differs"}));
}

#[test]
fn an_old_line_is_never_decided_again() {
    let target = json!({"kind": "command", "name": "tool", "allow": ["git status"], "state": "up"});
    let v = version(&target);
    let w = world(vec![target]);
    let decided = Arc::new(AtomicUsize::new(0));
    let count = decided.clone();
    let mut kind = stub(move || {
        count.fetch_add(1, Ordering::SeqCst);
        allowed("git status")
    });
    kind.places = Some(false);
    let ask = |kind: &Stub, v: Option<&str>| w.stubbed(kind, Mode::Line, logged("allowed", Some("allow[0]"), v));
    assert_eq!(ask(&kind, None)["why"], "old");
    assert_eq!(decided.load(Ordering::SeqCst), 0);
    assert_eq!(ask(&kind, Some(&v))["why"], "kind");
    assert_eq!(decided.load(Ordering::SeqCst), 1);
    let mut failing = stub(|| panic!("x"));
    failing.places = Some(false);
    assert_eq!(ask(&failing, Some(&v))["why"], "differs");
    // No history: the index alone.
    check(&ask(&kind, Some(&v)), json!({"rule": null, "ts": null}));
}

#[test]
fn a_line_that_the_reviewer_allowed_agrees_with_a_refusal_that_goes_there() {
    let target = json!({"kind": "ssh", "name": "rev", "allow": ["uptime"], "review": true, "host": "h.example.com",
        "state": "up"});
    let v = version(&target);
    let w = world(vec![target.clone()]);
    let line = |decision: &str, rule_at: &str, input: &str| {
        w.line("ssh", "rev", input.into(), logged(decision, Some(rule_at), Some(&v)))
    };
    check(
        &line("allowed", "review", "whoami"),
        json!({"verdict": "allowed", "by": "review", "why": null, "marks": [], "reason": null}),
    );
    check(
        &line("refused", "none", "whoami"),
        json!({"verdict": "refused", "why": null, "reason": null}),
    );
    assert_eq!(line("refused", "review", "whoami")["why"], "differs");
    assert_eq!(line("allowed", "review", "uptime")["why"], "differs");
    let noted = line("refused", "none", &"a".repeat(201));
    assert_eq!(noted["why"], Value::Null);
    let reason = noted["reason"].as_str().unwrap();
    assert!(
        reason.ends_with("It was not sent to the reviewer: a word is longer than 200 characters."),
        "{reason}"
    );
    check(
        &line("refused", "check", "who\"ami"),
        json!({"why": null, "verdict": "refused"}),
    );
    let mut off = target;
    off["review"] = false.into();
    let plain = world(vec![off]);
    let answer = plain.line("ssh", "rev", "a\"b".into(), logged("refused", Some("check"), Some(&v)));
    assert_eq!(answer["why"], Value::Null);
}

#[test]
fn a_kube_and_an_http_line_agree_and_a_clipped_one_is_not_decided() {
    // Without the rule "GET", which no inventory takes.
    let mut api = api();
    api["allow"].as_array_mut().unwrap().pop();
    let w = world(vec![lab(), api.clone()]);
    let (kv, hv) = (version(&lab()), version(&api));
    let raw = json!({
        "kubernetes": [{"name": "lab", "kubeconfig": "/tmp/kube.yaml", "proxyPort": 8011, "allow": lab()["allow"]}],
        "http": [{"name": "api", "baseUrl": "https://api.example.com/x", "allow": api["allow"], "block": api["block"]}],
    });
    record(&w, raw, "http", "api", &hv);
    let at = |rule_at: &str, v: &str| logged("allowed", Some(rule_at), Some(v));
    check(
        &w.line("kubernetes", "lab", json!(["logs", "p1"]), at("allow[1]", &kv)),
        json!({"why": null, "text": "logs p1", "rule": "logs *"}),
    );
    check(
        &w.line(
            "http",
            "api",
            json!({"method": "GET", "path": "/users/7", "body": false}),
            at("allow[0]", &hv),
        ),
        json!({"why": null, "text": "GET /users/7", "rule": "GET /users/*"}),
    );
    check(
        &w.line(
            "http",
            "api",
            json!({"method": "POST", "path": "/items", "body": true}),
            at("allow[1]", &hv),
        ),
        json!({"why": "clipped", "rule": "POST /items +body"}),
    );
    let none = w.line(
        "kubernetes",
        "lab",
        Value::Null,
        logged("refused", Some("none"), Some(&kv)),
    );
    assert_eq!(none["why"], "clipped");
}

#[test]
fn no_field_of_a_connection_is_in_any_answer() {
    let markers = [
        "mkhost-zq",
        "47213",
        "mkuser-zq",
        "mkdb-zq",
        "mkurl-zq",
        "mktun-zq",
        "mkjump-zq",
        "mkopt-zq",
        "mkcwd-zq",
        "mkenv-zq",
        "mkprog-zq",
        "mksock-zq",
        "mkpath-zq",
        "mkkube-zq",
    ];
    let repo = Folder::new("mkrepo");
    let cwd = format!("{}/mkcwd-zq", repo.path());
    std::fs::create_dir(&cwd).unwrap();
    let conn = json!({"host": "mkhost-zq.example", "port": 47213, "user": "mkuser-zq", "database": "mkdb-zq",
        "url": "https://mkurl-zq.example/mcp", "tunnel": {"host": "mktun-zq", "localPort": 47213},
        "jumps": ["mkjump-zq"], "options": ["-o", "mkopt-zq"], "env": {"A": "mkenv-zq"}});
    let target = |fields: Value| {
        let mut target = conn.clone();
        for (key, value) in fields.as_object().unwrap() {
            target[key] = value.clone();
        }
        target["state"] = "up".into();
        target
    };
    let targets = vec![
        target(
            json!({"kind": "ssh", "name": "web1", "allow": ["uptime", "cat *"], "block": ["cat /etc/shadow"],
            "socket": "/tmp/mksock-zq", "init": ["mkprog-zq"]}),
        ),
        target(
            json!({"kind": "local", "name": "infra", "allow": ["ls ...", "cat *"], "paths": ["mkpath-zq"],
            "cwd": cwd, "protected": ["/tmp/mkpath-zq/secret"], "path": "/opt/mkprog-zq:/usr/bin"}),
        ),
        target(
            json!({"kind": "kubernetes", "name": "lab", "allow": ["get pods", "apply -f *"],
            "kubeconfig": "/tmp/mkkube-zq.yaml", "fileRoots": [cwd]}),
        ),
        target(
            json!({"kind": "http", "name": "api", "allow": ["GET /users/*"], "auth": "none",
            "baseUrl": "https://mkurl-zq.example/v1"}),
        ),
        target(
            json!({"kind": "command", "name": "tool", "allow": ["status"], "program": "/usr/bin/mkprog-zq",
            "args": ["mkopt-zq"], "cwd": cwd}),
        ),
        target(json!({"kind": "postgres", "name": "db", "allow": ["select \\* from items"]})),
        target(json!({"kind": "mysql", "name": "my", "allow": ["select \\* from items"]})),
        target(
            json!({"kind": "sqlite", "name": "lite", "allow": ["select \\* from items"],
            "file": format!("{cwd}/mkdb-zq.db"), "program": "/usr/bin/mkprog-zq", "protected": []}),
        ),
        target(json!({"kind": "redis", "name": "cache", "allow": ["get *"]})),
    ];
    let tried = |kind: &str| match kind {
        "ssh" => json!(["uptime", "cat mkhost-zq", "cat /etc/shadow", "rm -rf /", "ls; id"]),
        "local" => json!(["ls", "cat /etc/passwd", "cat ../x", "cat other/x", "rm x"]),
        "kubernetes" => json!([["get", "pods"], ["apply", "-f", "/etc/x.yaml"], ["delete", "pod"]]),
        "http" => json!([{"method": "GET", "path": "/users/1"}, {"method": "DELETE", "path": "/x"}]),
        "command" => json!(["status", "--mkopt-zq", "push"]),
        "redis" => json!(["get k", "flushall"]),
        _ => json!(["select * from items", "drop table x", ".shell id"]),
    };
    let w = world(targets);
    let mut answers = Vec::new();
    for target in &w.targets {
        let (kind, name) = (target["kind"].as_str().unwrap(), target["name"].as_str().unwrap());
        let inputs = tried(kind);
        for input in inputs.as_array().unwrap() {
            answers.push(w.tried(kind, name, input.clone()));
        }
        if sampler_of(kind).is_some() {
            answers.push(w.examples(kind, name));
        }
        let at = logged("allowed", Some("allow[0]"), Some(&version(target)));
        answers.push(w.line(kind, name, inputs[0].clone(), at));
    }
    let shown = js::stringify(&answers.clone().into())
        .replace("cat mkhost-zq", "")
        .replace("--mkopt-zq", "");
    for marker in markers {
        assert!(!shown.contains(marker), "{marker} in {shown}");
    }
    assert!(shown.contains(HIDDEN_REASON), "a reason that named a value was hidden");
    for answer in &answers {
        let keys: Vec<&str> = answer.as_object().unwrap().keys().map(String::as_str).collect();
        let keys = keys.join(",");
        assert!(
            ["ok,verdict,ruleAt,rule,by,reason,marks,why,text,ts", "ok,examples"].contains(&keys.as_str()),
            "{keys}"
        );
    }
}

#[test]
fn what_no_case_of_the_javascript_reaches() {
    // An MCP rule whose arguments are no object, as only an edited session file holds.
    let target = object(
        json!({"allow": [{"tool": "a", "arguments": [1]}, {"tool": "b", "arguments": "x"},
        {"tool": "c", "arguments": 1}, {"arguments": 1}]}),
    );
    assert_eq!(rule_text_of(&target, "allow[0]").as_deref(), Some("a"));
    assert_eq!(rule_text_of(&target, "allow[1]").as_deref(), Some("b"));
    assert_eq!(rule_text_of(&target, "allow[2]").as_deref(), Some("c"));
    assert_eq!(rule_text_of(&target, "allow[3]"), None);
    assert_eq!(input_size(&json!([null, "a"])), 2);
    let kinds = kinds();
    let http = kinds.by_key("http").unwrap();
    assert_eq!(exact_input(http, &json!({"path": "/a"})), None);
    // The inputs that the examples start from when no rule gives one.
    assert_eq!(
        sampler_of("http").unwrap().base(),
        json!({"method": "GET", "path": "/"})
    );
    assert_eq!(sampler_of("sqlite").unwrap().base(), "select 1");
    let nowhere = targets_of(vec![web1()], &[]);
    let unknown = request(Mode::Try, "none", "web1", "x".into(), None);
    assert_eq!(
        answer_test(&unknown, &Env::default(), &kinds, &nowhere),
        failure("unknown_target")
    );
}

#[test]
fn the_router_of_a_run_has_its_own_clock_and_a_guard_may_outlive_it() {
    let sent = Sent::default();
    let keep = sent.clone();
    let router = TestRouter::new(kinds(), Arc::new(move |line| keep.lock().unwrap().push(line)));
    let on = router.register_tester("default", tester(|_| json!({"ok": true})));
    router.on_line(&message(1, "try", "default"));
    assert_eq!(answered(&sent), [json!({"tested": {"id": 1, "answer": {"ok": true}}})]);
    drop(router);
    drop(on);
}

// Node's `decide` fails on a list that it cannot walk, and the page hears only that.
#[test]
fn a_target_with_a_broken_allow_list_answers_that_the_check_could_not_be_made() {
    let kinds = ksp_kinds::all();
    let asked = |kind: &str, allow: &Value, input: Value| {
        let target = object(json!({"kind": kind, "name": "t", "allow": allow}));
        let answer = decided_answer(kinds.by_key(kind).unwrap(), &target, &input, &Env::new());
        (
            answer["verdict"].clone(),
            answer["ruleAt"].clone(),
            answer["reason"].clone(),
        )
    };
    let failed = (json!("refused"), Value::Null, json!(FAILED_REASON));
    for allow in [
        json!(null),
        json!([1]),
        json!("x"),
        json!([null]),
        json!({}),
        json!(["cat *", 1]),
    ] {
        for (kind, input) in [
            ("ssh", json!("uptime")),
            ("kubernetes", json!(["get", "pods"])),
            ("redis", json!("GET a")),
            ("postgres", json!("select 1")),
            ("http", json!({"method": "GET", "path": "/x"})),
        ] {
            assert_eq!(asked(kind, &allow, input), failed, "{kind} {allow}");
        }
    }
    // A rule before the item that the list fails at still allows.
    assert_eq!(asked("ssh", &json!(["cat *", 1]), json!("cat a")).0, "allowed");
    // A folder says of itself why it takes no call.
    let local = asked("local", &json!(null), json!("uptime"));
    assert_eq!(local.2, "this local target has no usable allowlist");
}

// A decision can take long, and what it writes can come back: the router holds no lock while a tester decides.
#[test]
fn a_tester_decides_while_the_router_holds_no_lock() {
    let clock = Arc::new(AtomicU64::new(0));
    let (router, sent) = router(&clock);
    let inside = router.clone();
    let on = router.register_tester("shop", tester(move |_| json!({"ok": true, "n": inside.dropped()})));
    let (done, wait) = std::sync::mpsc::channel();
    let asked = router.clone();
    std::thread::spawn(move || {
        asked.on_line(&message(1, "try", "shop"));
        let _ = done.send(());
    });
    if wait.recv_timeout(std::time::Duration::from_secs(30)).is_err() {
        // Its drop would wait for the lock that is held.
        std::mem::forget(on);
        panic!("the tester was not answered");
    }
    assert_eq!(
        answered(&sent),
        [json!({"tested": {"id": 1, "answer": {"ok": true, "n": 0}}})]
    );
}

// test/own-web.test.js: a kind of the owner in the rule tester. Its name is that of its tool, so a message can name it
// before its project is known.
fn with_shop() -> Arc<Kinds> {
    let all = ksp_kinds::all();
    let shop = all
        .by_key("command")
        .and_then(|command| command.own_kind("shop", Some("sh"), None, &Object::new()));
    Arc::new(all.with_own(&[shop.unwrap()]))
}

#[test]
fn a_message_names_a_kind_of_ksproxy_or_one_with_the_shape_of_an_own_name() {
    let kinds = kinds();
    let taken = |kind: &str| {
        let line = with(good(), "kind", kind.into());
        read_test_message(&kinds, &json!({"test": line})).is_some()
    };
    for kind in ["ssh", "cassandra", "shop", "dns2"] {
        assert!(taken(kind), "{kind}");
    }
    // A reserved word, a label of ksproxy that is no key, and what has not the shape.
    let label = kinds.by_key("kubernetes").unwrap().names().label;
    for kind in ["fwd", "kinds", label, "s", "Shop", "my-shop", "a234567890123456x"] {
        assert!(!taken(kind), "{kind}");
    }
}

#[test]
fn a_target_of_an_own_kind_is_tried_and_has_examples_as_a_command_target() {
    let target = json!({"kind": "shop", "name": "eu", "allow": ["orders list", "orders show *"],
        "block": ["orders show secret"], "program": "/usr/bin/shopctl", "args": [], "state": "up"});
    let w = World {
        kinds: with_shop(),
        ..world(vec![target])
    };
    check(
        &w.tried("shop", "eu", "orders list".into()),
        json!({"ok": true, "verdict": "allowed", "rule": "orders list", "ruleAt": "allow[0]"}),
    );
    check(
        &w.tried("shop", "eu", "orders delete".into()),
        json!({"ok": true, "verdict": "refused"}),
    );
    let examples = w.examples("shop", "eu");
    assert_eq!(examples["examples"]["allowed"][0]["input"], "orders list", "{examples}");
    assert_eq!(
        examples["examples"]["refused"][0]["input"], "orders show secret",
        "{examples}"
    );
    // Without its kind, the start knows no such target.
    let other = world(Vec::new());
    assert_eq!(
        other.tried("shop", "eu", "orders list".into()),
        failure("unknown_target")
    );
}

#[test]
fn the_three_sql_kinds_of_029_have_the_samplers_of_their_dialects() {
    let dialect = |key: &str| match sampler_of(key) {
        Some(Sampler::Sql(dialect)) => Some(dialect),
        _ => None,
    };
    assert_eq!(dialect("cassandra"), Some(Dialect::Cql));
    assert_eq!(dialect("mssql"), Some(Dialect::Tsql));
    assert_eq!(dialect("oracle"), Some(Dialect::Oracle));
}
