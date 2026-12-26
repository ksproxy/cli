// test/web-state.test.js: the state of the web page, over real files in a folder of its own.
use super::*;
use crate::data::read_projects;
use crate::fields::{fields_of, json_of, rules_of};
use crate::lines::CELL_MAX;
use crate::project_lines::{CANNOT_READ, NOT_VALID};
use crate::testing::{self, TempDir};
use ksp_base::paths::{self, with_project};
use ksp_base::{Object, js, time};
use serde_json::json;
use std::os::unix::fs::PermissionsExt;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Instant;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixListener;

const MARK: &str = "SECRET-MARK";

fn kinds() -> Arc<Kinds> {
    Arc::new(ksp_kinds::all())
}

fn web1() -> Value {
    json!({"name": "web1", "host": "web1.example.com", "allow": ["uptime", "df -h"], "block": ["rm *", "reboot"], "description": "web box"})
}

fn db1() -> Value {
    json!({"name": "db1", "host": "192.0.2.10", "allow": ["uptime"]})
}

fn with(value: Value, more: Value) -> Value {
    let mut out = value;
    for (key, value) in more.as_object().unwrap() {
        out[key] = value.clone();
    }
    out
}

fn without(value: Value, key: &str) -> Value {
    let mut out = value;
    out.as_object_mut().unwrap().shift_remove(key);
    out
}

struct World {
    // Keeps the folders.
    _root: TempDir,
    env: Env,
}

fn world_of(projects: &[(&str, Value)]) -> World {
    let root = TempDir::new();
    let env: Env = [
        ("KSPROXY_CONFIG_DIR".to_string(), root.join("config")),
        ("KSPROXY_STATE_DIR".to_string(), root.join("state")),
    ]
    .into();
    let world = World { _root: root, env };
    for (name, raw) in projects {
        world.write_inventory(name, raw);
    }
    world
}

fn world() -> World {
    world_of(&[("shop", json!({"targets": {"ssh": [web1(), db1()]}}))])
}

impl World {
    fn own(&self, name: &str) -> Env {
        with_project(&self.env, Some(name).filter(|name| *name != "default"))
    }

    fn write_inventory(&self, name: &str, raw: &Value) {
        let file = paths::inventory_path(&self.own(name)).unwrap();
        std::fs::create_dir_all(js::path::dirname(&file)).unwrap();
        std::fs::write(file, raw.as_str().map_or_else(|| js::stringify(raw), str::to_owned)).unwrap();
    }

    fn inventory(&self, name: &str) -> String {
        paths::inventory_path(&self.own(name)).unwrap()
    }

    fn log_of(&self, name: &str) -> String {
        paths::audit_log_path(&self.own(name)).unwrap()
    }

    fn log_dir(&self, name: &str) -> String {
        paths::log_dir(&self.own(name)).unwrap()
    }

    fn append(&self, file: &str, entries: &[Value]) {
        std::fs::create_dir_all(js::path::dirname(file)).unwrap();
        let mut text = String::new();
        for entry in entries {
            match entry.as_str() {
                Some(line) => text.push_str(line),
                None => {
                    text.push_str(&js::stringify(entry));
                    text.push('\n');
                }
            }
        }
        use std::io::Write;
        let mut open = std::fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(file)
            .unwrap();
        open.write_all(text.as_bytes()).unwrap();
    }

    fn say(&self, entries: &[Value]) {
        self.append(&self.log_of("shop"), entries);
    }

    fn session(&self, name: &str, session: &Value) {
        let dir = paths::session_dir(&self.own(name)).unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        let text = session.as_str().map_or_else(|| js::stringify(session), str::to_owned);
        std::fs::write(format!("{dir}/session.json"), text).unwrap();
    }

    fn socket(&self, name: &str) -> String {
        std::fs::create_dir_all(paths::socket_dir(&self.own(name)).unwrap()).unwrap();
        paths::control_socket_path(&self.own(name)).unwrap()
    }
}

fn ago(ms: i64) -> String {
    time::iso_string(time::now_ms() - ms)
}

fn ready(ts: String) -> Value {
    json!({"ts": ts, "event": "session_start", "pid": std::process::id()})
}

fn line(event: &str, target: &str, ts: String, kind: &str) -> Value {
    json!({"ts": ts, "event": event, "kind": kind, "target": target})
}

fn said(event: &str, target: &str, message: &str, ts: String, kind: &str) -> Value {
    with(line(event, target, ts, kind), json!({"message": message}))
}

fn call(extra: Value) -> Value {
    let base = json!({"ts": ago(100), "tool": "ssh_exec", "kind": "ssh", "target": "web1", "command": "uptime", "decision": "allowed", "rule": "uptime", "exitCode": 0, "durationMs": 300});
    with(base, extra)
}

fn refused(extra: Value) -> Value {
    let base = call(json!({"decision": "refused", "short": "not on allowlist", "reason": "not on the allowlist"}));
    with(without(without(base, "rule"), "exitCode"), extra)
}

fn record(name: &str) -> Value {
    json!({"kind": "ssh", "name": name, "description": "", "allow": ["uptime", "df -h"], "block": ["rm *", "reboot"], "host": "web1.example.com", "state": "up"})
}

fn live(targets: Value) -> Value {
    json!({"version": 1, "project": "shop", "pid": std::process::id(), "startedAt": ago(60000), "targets": targets})
}

fn dead_pid() -> u32 {
    let mut command = ksp_base::exec::command("/bin/sh", &Env::default());
    command.arg("-c").arg("exit 0");
    let mut child = command.spawn().unwrap();
    let pid = child.id();
    child.wait().unwrap();
    pid
}

fn fast() -> Options {
    Options {
        follow: Duration::from_millis(20),
        session: Duration::from_millis(40),
        wait: Duration::from_millis(300),
        ..Options::default()
    }
}

struct Opened {
    state: State,
    changes: Arc<Mutex<Vec<Value>>>,
}

fn opened_with(w: &World, options: Options, told: &[Value]) -> Opened {
    let state = State::new(w.env.clone(), kinds(), options);
    for line in told {
        state.told(line);
    }
    let changes = Arc::new(Mutex::new(Vec::new()));
    let kept = Arc::clone(&changes);
    state.open(Box::new(move |change| kept.lock().unwrap().push(value_of(change))));
    Opened { state, changes }
}

fn opened(w: &World) -> Opened {
    opened_with(w, fast(), &[])
}

fn of_type<'a>(lines: &'a [Value], t: &str) -> Vec<&'a Value> {
    lines.iter().filter(|line| line["t"] == t).collect()
}

impl Opened {
    fn changes(&self) -> Vec<Value> {
        self.changes.lock().unwrap().clone()
    }

    fn picture(&self, t: &str) -> Vec<Value> {
        of_type(&read(self.state.picture()), t).into_iter().cloned().collect()
    }

    fn changed(&self, t: &str) -> Vec<Value> {
        of_type(&self.changes(), t).into_iter().cloned().collect()
    }

    // The latest line of a type and test in the picture and the changes.
    fn latest(&self, t: &str, test: impl Fn(&Value) -> bool) -> Value {
        let mut all = read(self.state.picture());
        all.extend(self.changes());
        all.into_iter()
            .rfind(|line| line["t"] == t && test(line))
            .unwrap_or(Value::Null)
    }

    fn any(&self, t: &str) -> Value {
        self.latest(t, |_| true)
    }

    fn target(&self, name: &str) -> Value {
        self.latest("target", |line| line["name"] == name)
    }

    fn project(&self, name: &str) -> Value {
        self.latest("project", |line| line["project"] == name)
    }

    fn states(&self) -> Value {
        let mut all = read(self.state.picture());
        all.extend(self.changes());
        let mut out = Object::new();
        for line in of_type(&all, "target") {
            out.insert(line["name"].as_str().unwrap().into(), line["state"].clone());
        }
        out.into()
    }

    fn commands(&self) -> Vec<String> {
        let mut all = read(self.state.picture());
        all.extend(self.changes());
        of_type(&all, "log")
            .iter()
            .map(|line| line["command"].as_str().unwrap().to_string())
            .collect()
    }
}

// Waits for the whole of what is expected.
async fn wait_for(what: &str, ready: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(30);
    while !ready() {
        assert!(Instant::now() < end, "no {what}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

async fn settle(ms: u64) {
    tokio::time::sleep(Duration::from_millis(ms)).await;
}

fn texts(lines: &[Value], key: &str) -> Vec<String> {
    lines
        .iter()
        .map(|line| line[key].as_str().unwrap().to_string())
        .collect()
}

// A server on a control socket that counts its connections; with `answer` it says a line to each.
fn server(socket: &str, answer: bool) -> Arc<AtomicUsize> {
    let listener = std::os::unix::net::UnixListener::bind(socket).unwrap();
    listener.set_nonblocking(true).unwrap();
    let listener = UnixListener::from_std(listener).unwrap();
    let count = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&count);
    tokio::spawn(async move {
        let mut open = Vec::new();
        while let Ok((mut conn, _)) = listener.accept().await {
            counted.fetch_add(1, Ordering::SeqCst);
            if answer {
                let mut bytes = [0; 16];
                let _request = conn.read(&mut bytes).await.unwrap_or(0);
                conn.write_all(b"{}\n").await.ok();
            } else {
                open.push(conn);
            }
        }
    });
    count
}

#[tokio::test]
async fn nothing_is_read_before_open_and_after_close() {
    let w = world();
    w.say(&[ready(ago(60000)), call(json!({}))]);
    let state = State::new(w.env.clone(), kinds(), fast());
    state.told(&json!({"project": "shop"}));
    state.told(&json!({"stopping": true}));
    assert!(state.picture().is_empty());
    assert_eq!(state.projects(), ["shop"]);
    let changes = Arc::new(Mutex::new(Vec::new()));
    let kept = Arc::clone(&changes);
    state.open(Box::new(|_| {}));
    state.open(Box::new(move |change| kept.lock().unwrap().push(value_of(change))));
    assert!(read(state.picture()).iter().any(|line| line["t"] == "log"));
    wait_for("the first sessions", || {
        changes.lock().unwrap().iter().any(|line| line["t"] == "project")
    })
    .await;
    state.close();
    state.close();
    let seen = changes.lock().unwrap().len();
    w.say(&[call(json!({}))]);
    state.told(&json!({"project": "other"}));
    settle(200).await;
    assert_eq!(changes.lock().unwrap().len(), seen);
    assert!(state.picture().is_empty());
}

#[tokio::test]
async fn counts_for_each_hour_minute_and_rule_over_midnight() {
    let w = world();
    // 00:30:30 local time of a day, whatever the zone of the test is.
    let now = {
        let base = time::date_ms(&json!("2026-12-16T12:00:00.000Z")).unwrap();
        let at = time::local(base);
        base - (i64::from(at.hour) * 3600 + i64::from(at.minute) * 60 + i64::from(at.second)) * 1000
            + 30 * 60_000
            + 30_000
    };
    // The time of hour:minute:30 of that day, and of the day before and two before.
    let at =
        |day: i64, hour: i64, minute: i64| now + (day - 16) * 86_400_000 + hour * 3_600_000 + (minute - 30) * 60_000;
    let ts = |day, hour, minute| json!({"ts": time::iso_string(at(day, hour, minute))});
    let of = |base: Value, extra: Value| with(base, extra);
    w.say(&[
        call(ts(14, 23, 0)),
        call(ts(15, 23, 10)),
        refused(of(
            ts(15, 23, 59),
            json!({"short": "blocked", "reason": "blocked for this target by the rule block[1]: reboot"}),
        )),
        call(of(ts(16, 0, 5), json!({"command": "df -h", "rule": "df -h"}))),
        call(of(ts(16, 0, 29), json!({"rule": "review"}))),
        refused(of(ts(16, 0, 29), json!({"short": "review not available"}))),
        refused(of(ts(16, 0, 30), json!({"short": "model refused: no"}))),
        refused(ts(16, 0, 30)),
        refused(of(ts(16, 0, 30), json!({"short": "option set by ksproxy"}))),
        refused(of(
            ts(16, 0, 30),
            json!({"short": "blocked", "reason": "no rule number"}),
        )),
        refused(of(
            ts(16, 0, 30),
            json!({"short": "blocked", "reason": "block[7]: no such rule"}),
        )),
        call(of(ts(16, 0, 30), json!({"rule": "not a rule of the file"}))),
        call(of(ts(16, 0, 30), json!({"callId": "c1", "event": "call_start"}))),
        call(json!({"ts": "never"})),
        call(ts(16, 3, 0)),
    ]);
    let s = opened_with(
        &w,
        Options {
            now: Arc::new(move || now),
            ..fast()
        },
        &[],
    );
    let counts = s.picture("counts");
    assert_eq!(counts.len(), 1);
    let web = &counts[0];
    assert_eq!(
        json!([web["project"], web["kind"], web["name"]]),
        json!(["shop", "ssh", "web1"])
    );
    let bucket = |day, hour, minute: i64, allowed: u64, denied: u64| json!({"at": at(day, hour, minute) - 30_000, "allowed": allowed, "denied": denied});
    assert_eq!(web["hours"], json!([bucket(15, 23, 0, 1, 1), bucket(16, 0, 0, 3, 6)]));
    assert_eq!(
        web["minutes"],
        json!([
            bucket(15, 23, 59, 0, 1),
            bucket(16, 0, 5, 1, 0),
            bucket(16, 0, 29, 1, 1),
            bucket(16, 0, 30, 1, 5)
        ])
    );
    let rules: Object = web["rules"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            (
                r["rule"].as_str().unwrap().to_string(),
                json!([r["allowed"], r["denied"]]),
            )
        })
        .collect();
    assert_eq!(
        Value::Object(rules),
        json!({"allow[0]": [1, 0], "allow[1]": [1, 0], "allow": [1, 0], "block[1]": [0, 1], "block": [0, 2], "reviewer": [1, 2], "no-rule": [0, 1], "built-in": [0, 1]})
    );
}

#[tokio::test]
async fn lines_with_rule_at_are_counted_by_the_version_of_the_file_or_the_history() {
    let w = world();
    let older = json!({"name": "web1", "allow": ["df -h", "uptime", "gone"], "block": ["reboot"]});
    let id = |target: &Value| ksp_base::rules_id::rules_id("ssh", target.get("allow"), target.get("block")).unwrap();
    let (now, before) = (id(&web1()), id(&older));
    let placed =
        |at: &str, v: &str, extra: Value| with(without(call(json!({"ruleAt": at, "rulesVersion": v})), "rule"), extra);
    let block = json!({"decision": "refused", "short": "blocked", "reason": "blocked for this target by the rule block[0]: reboot"});
    // In the order of their times, which is that of the lines of the picture.
    w.say(&[
        placed("allow[1]", &now, json!({"command": "df -h"})),
        placed("allow[0]", &before, json!({"command": "df -h"})),
        placed("allow[2]", &before, json!({})),
        placed("allow[0]", "cccccccccccccccc", json!({})),
        without(placed("block[0]", &before, block), "exitCode"),
    ]);
    // Two starts: the older rules, then those of the file.
    let kinds = kinds();
    let env = w.own("shop");
    let inventory =
        |targets: Value| ksp_inventory::inventory::validate_inventory(&json!({"ssh": targets}), &kinds).unwrap();
    crate::rules_history::record_rules(
        &kinds,
        &env,
        &inventory(json!([with(older, json!({"host": "web1.example.com"}))])),
        "0.20.0",
    )
    .unwrap();
    crate::rules_history::record_rules(&kinds, &env, &inventory(json!([web1(), db1()])), "0.20.0").unwrap();
    let s = opened(&w);
    let counts = s.picture("counts");
    let rules: Object = counts[0]["rules"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            (
                r["rule"].as_str().unwrap().to_string(),
                json!([r["allowed"], r["denied"]]),
            )
        })
        .collect();
    assert_eq!(
        Value::Object(rules),
        json!({"allow[1]": [2, 0], "allow": [2, 0], "block[1]": [0, 1]})
    );
    let lines = s.picture("log");
    let detail = |i: usize| s.state.record("shop", lines[i]["at"].as_str().unwrap()).unwrap()["detail"].clone();
    let of = |i: usize| json!([detail(i)["rule"], detail(i)["ruleAt"], detail(i)["rulesVersion"]]);
    assert_eq!(of(0), json!(["allow[1] df -h", "allow[1]", now]));
    assert_eq!(detail(1)["rule"], "allow[0] df -h");
    assert_eq!(detail(2)["rule"], "allow[2] gone");
    assert_eq!(detail(3)["rule"], "allow[0]");
    assert_eq!(of(4), json!(["block[0] reboot", "block[0]", before]));
    assert!(
        lines
            .iter()
            .all(|line| !line["command"].as_str().unwrap().contains("rule"))
    );
}

#[tokio::test]
async fn a_log_renamed_between_two_reads_loses_no_line() {
    let w = world();
    w.say(&[ready(ago(60000)), call(json!({"command": "first"}))]);
    let s = opened_with(
        &w,
        Options {
            follow: Duration::from_millis(60),
            ..fast()
        },
        &[],
    );
    w.say(&[call(json!({"command": "second"}))]);
    let rotated = format!("{}/audit-20261216-000000.log", w.log_dir("shop"));
    std::fs::rename(w.log_of("shop"), &rotated).unwrap();
    w.say(&[call(json!({"command": "third"}))]);
    wait_for("the new file", || s.commands().iter().any(|c| c == "third")).await;
    let changed = s.changed("log");
    assert_eq!(texts(&changed, "command"), ["second", "third"]);
    let (second, third) = (changed[0]["at"].as_str().unwrap(), changed[1]["at"].as_str().unwrap());
    assert_eq!(s.state.record("shop", second).unwrap()["command"], "second");
    assert_eq!(texts(&s.state.older("shop", second).unwrap(), "command"), ["", "first"]);
    assert_eq!(
        texts(&s.state.older("shop", third).unwrap(), "command"),
        ["", "first", "second"]
    );
    std::fs::remove_file(rotated).unwrap();
    assert_eq!(s.state.record("shop", second), None);
    assert_eq!(s.state.older("shop", second), None);
}

#[tokio::test]
async fn many_long_lines_stay_under_the_limit_also_with_five_projects() {
    let long = "x".repeat(27000);
    let base = time::now_ms();
    let many = |n: i64| -> Vec<Value> {
        (0..2100).map(|i| call(json!({"ts": time::iso_string(base - (10_000_000 - i * 1000 - n)), "command": format!("{i} {long}")}))).collect()
    };
    let first_word = |line: &Value| line["command"].as_str().unwrap().split(' ').next().unwrap().to_string();
    let one = world();
    one.say(&many(0));
    {
        let s = opened(&one);
        let logs = s.picture("log");
        assert_eq!(logs.len(), MAX_LINES);
        assert_eq!(first_word(&logs[0]), "100");
        assert_eq!(first_word(logs.last().unwrap()), "2099");
        assert!(logs.iter().all(|l| l["cut"] == true
            && js::len(l["command"].as_str().unwrap()) == CELL_MAX
            && l["command"].as_str().unwrap().ends_with('…')));
        assert!(js::len(&js::stringify(&Value::Array(read(s.state.picture())))) < MAX_BYTES);
    }
    let shop = json!({"targets": {"ssh": [web1()]}});
    let names = ["p1", "p2", "p3", "p4", "p5"];
    let five = world_of(&names.map(|name| (name, shop.clone())));
    for (n, name) in names.iter().enumerate() {
        five.append(&five.log_of(name), &many(n as i64 * 10));
    }
    {
        let s = opened(&five);
        let logs = s.picture("log");
        assert_eq!(logs.len(), MAX_LINES);
        for name in names {
            let of: Vec<String> = logs.iter().filter(|l| l["project"] == name).map(&first_word).collect();
            assert_eq!(of, (1700..2100).map(|i| i.to_string()).collect::<Vec<_>>());
        }
        assert!(
            logs.windows(2)
                .all(|two| two[0]["ms"].as_i64() <= two[1]["ms"].as_i64())
        );
    }
    // A limit of bytes is kept too.
    let s = opened_with(
        &one,
        Options {
            max_bytes: 20000,
            ..fast()
        },
        &[],
    );
    let logs = s.picture("log");
    assert!(!logs.is_empty() && logs.len() < 100);
    assert!(logs.iter().map(|l| js::len(&js::stringify(l))).sum::<usize>() <= 20000);
    assert_eq!(first_word(logs.last().unwrap()), "2099");
}

#[tokio::test]
async fn many_connections_of_a_port_push_no_call_out() {
    let w = world_of(&[(
        "shop",
        json!({"targets": {"ssh": [web1()]}, "portforwards": {"ssh": [{"name": "way", "to": "192.0.2.9:80", "host": "bastion1", "localPort": 18090}]}}),
    )]);
    let connection = json!({"ts": ago(100), "event": "forward_connection", "kind": "fwd", "target": "way"});
    let mut first = vec![call(json!({"command": "kept"}))];
    first.extend(vec![connection.clone(); 5000]);
    w.say(&first);
    let s = opened_with(&w, Options { max_lines: 3, ..fast() }, &[]);
    assert_eq!(texts(&s.picture("log"), "command"), ["kept"]);
    w.say(&vec![connection; 5000]);
    w.say(&[call(json!({"command": "after"}))]);
    wait_for("the call after", || !s.changed("log").is_empty()).await;
    assert_eq!(texts(&s.picture("log"), "command"), ["kept", "after"]);
    assert_eq!(texts(&s.changed("log"), "command"), ["after"]);
    assert_eq!(s.picture("counts")[0]["hours"][0]["allowed"], 2);
}

#[tokio::test]
async fn each_state_of_a_target() {
    let w = world_of(&[(
        "shop",
        json!({"targets": {"ssh": [web1(), db1(), {"name": "app1", "host": "192.0.2.11"}, {"name": "app2", "host": "192.0.2.12"}]}}),
    )]);
    let opening = |target: &str, text: &str| said("target_opening", target, text, ago(1000), "ssh");
    w.say(&[
        opening("web1", "web1.example.com"),
        line("target_up", "web1", ago(1000), "ssh"),
        said("target_warn", "web1", "something to know", ago(1000), "ssh"),
        opening("db1", "192.0.2.10"),
        said("target_skipped", "db1", "it did not answer", ago(1000), "ssh"),
        opening("app1", "192.0.2.11"),
    ]);
    let s = opened_with(&w, fast(), &[json!({"project": "shop"})]);
    wait_for("the word", || s.any("project")["word"] == "running here").await;
    assert_eq!(
        s.states(),
        json!({"web1": "up", "db1": "skipped", "app1": "connecting", "app2": null})
    );
    assert!(s.target("web1")["since"].is_string());
    w.say(&[line("target_up", "app1", ago(1000), "ssh"), ready(ago(500))]);
    let selected = json!(["web1", "db1", "app1", "app2"].map(|n| json!({"kind": "ssh", "name": n})));
    let targets = json!([
        record("web1"),
        with(record("app1"), json!({"state": "down"})),
        with(record("app2"), json!({"allow": ["other"]}))
    ]);
    w.session("shop", &with(live(targets), json!({"selected": selected})));
    wait_for("the session file", || {
        s.states()["db1"] == "skipped" && s.states()["app1"] == "down"
    })
    .await;
    assert_eq!(
        s.states(),
        json!({"web1": "up", "db1": "skipped", "app1": "down", "app2": "up"})
    );
    assert_eq!(s.target("app2")["otherRules"], true);
    w.say(&[
        said("target_down", "web1", "gone", ago(0), "ssh"),
        said("target_reconnect", "app1", "again", ago(0), "ssh"),
    ]);
    wait_for("DOWN and REOPEN", || {
        s.states()["web1"] == "down" && s.states()["app1"] == "connecting"
    })
    .await;
    w.say(&[line("target_recovered", "web1", ago(0), "ssh")]);
    wait_for("UP again", || s.states()["web1"] == "up").await;
    // A target that the session has and the file no longer has.
    w.write_inventory("shop", &json!({"targets": {"ssh": [db1()]}}));
    wait_for("the new file", || s.any("project")["targets"][0]["name"] == "db1").await;
    assert_eq!(
        texts(s.any("project")["targets"].as_array().unwrap(), "name"),
        ["db1", "web1", "app1", "app2"]
    );
    assert_eq!(s.target("web1")["fields"], json!([]));
    assert_eq!(s.target("web1")["rules"], Value::Null);
}

#[tokio::test]
async fn a_project_of_another_start() {
    let port = |name: &str, to: &str| json!({"name": name, "to": to, "host": "bastion1"});
    let w = world_of(&[(
        "shop",
        json!({"targets": {"ssh": [web1()]}, "portforwards": {"ssh": [
        with(port("way", "192.0.2.9:80"), json!({"localPort": 18090, "description": "admin"})), port("quiet", "192.0.2.9:81")]}}),
    )]);
    w.say(&[said("target_opening", "web1", "web1.example.com", ago(1000), "ssh")]);
    let s = opened(&w);
    wait_for("the word", || s.any("project")["word"] == "opening elsewhere").await;
    assert_eq!(s.states()["web1"], "connecting");
    assert_eq!(s.any("project")["forwards"], json!(["way"]));
    w.say(&[
        line("target_up", "web1", ago(1000), "ssh"),
        line("target_opening", "way", ago(900), "fwd"),
        line("target_up", "way", ago(900), "fwd"),
        said(
            "target_warn",
            "way",
            "port 18090 is open to every program on this machine",
            ago(900),
            "fwd",
        ),
    ]);
    wait_for("the port", || s.any("forward")["state"] == "up").await;
    assert_eq!(
        s.any("forward"),
        json!({"t": "forward", "project": "shop", "name": "way", "description": "admin", "port": 18090, "state": "up"})
    );
    w.say(&[ready(ago(800))]);
    w.session(
        "shop",
        &with(
            live(json!([record("web1")])),
            json!({"forwards": [{"name": "way", "description": "admin", "state": "down"}, {"name": 7}]}),
        ),
    );
    wait_for("the state of the file", || s.any("forward")["state"] == "down").await;
    w.say(&[
        json!({"ts": ago(10), "event": "session_closing"}),
        json!({"ts": ago(5), "event": "session_end"}),
    ]);
    wait_for("stopped", || s.any("project")["word"] == "stopped").await;
    assert_eq!(s.states(), json!({"web1": null}));
    wait_for("no state", || s.any("forward")["state"].is_null()).await;
}

#[tokio::test]
async fn a_target_skipped_before_session_start_stays_with_the_missing_secret() {
    let pg =
        json!({"name": "pg", "host": "192.0.2.23", "database": "shop", "user": "reader", "passwordEnv": "PG_PASS"});
    let w = world_of(&[("shop", json!({"targets": {"postgres": [pg], "ssh": [web1()]}}))]);
    w.say(&[
        ready(ago(90000)),
        json!({"ts": ago(80000), "event": "session_end"}),
        said("target_opening", "pg", "192.0.2.23", ago(3000), "pg"),
        said("target_skipped", "pg", "PG_PASS is not set", ago(3000), "pg"),
        said("target_opening", "web1", "web1.example.com", ago(2000), "ssh"),
        line("target_up", "web1", ago(2000), "ssh"),
        said(
            "target_warn",
            "web1",
            "review is off: REVIEW_KEY is not set",
            ago(2000),
            "ssh",
        ),
        ready(ago(1000)),
    ]);
    let selected = json!([{"kind": "postgres", "name": "pg"}, {"kind": "ssh", "name": "web1"}]);
    w.session(
        "shop",
        &with(live(json!([record("web1")])), json!({"selected": selected})),
    );
    let s = opened_with(
        &w,
        fast(),
        &[
            json!({"project": "shop"}),
            json!({"secrets": {"project": "shop", "items": [{"name": "OTHER", "source": "store", "since": "2026-12-01T00:00:00Z"}]}}),
        ],
    );
    wait_for("the word", || s.any("project")["word"] == "running here").await;
    assert_eq!(s.states(), json!({"pg": "skipped", "web1": "up"}));
    let used = |name: &str, state: &str, used_by: Value| json!({"name": name, "source": null, "since": null, "state": state, "usedBy": used_by});
    assert_eq!(
        s.any("secrets"),
        json!({"t": "secrets", "project": "shop", "known": true, "items": [
            {"name": "OTHER", "source": "store", "since": "2026-12-01T00:00:00Z", "state": "set", "usedBy": []},
            used("PG_PASS", "missing", json!([{"kind": "pg", "name": "pg"}])),
            used("REVIEW_KEY", "missing", json!([])),
        ]})
    );
    // A reconnect that opens it: the secret is no longer missing.
    w.say(&[
        said("target_reconnect", "pg", "again", ago(0), "pg"),
        said("target_opening", "pg", "192.0.2.23", ago(0), "pg"),
    ]);
    s.state
        .told(&json!({"secrets": {"project": "shop", "items": [{"name": "PG_PASS", "source": "typed"}]}}));
    wait_for("the secret", || {
        s.any("secrets")["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["name"] == "PG_PASS" && i["state"] == "set")
    })
    .await;
    let items: Vec<Value> = s.any("secrets")["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| json!([i["name"], i["source"], i["state"]]))
        .collect();
    assert_eq!(
        items,
        [
            json!(["PG_PASS", "typed", "set"]),
            json!(["REVIEW_KEY", null, "missing"])
        ]
    );
}

#[tokio::test]
async fn a_running_call_ended_and_one_whose_session_died() {
    let w = world();
    let started = |extra: Value| with(call(extra), json!({"event": "call_start"}));
    w.say(&[
        ready(ago(60000)),
        started(json!({"callId": "c1"})),
        started(json!({"callId": "c0", "target": "db1"})),
        call(json!({"callId": "c0", "target": "db1"})),
    ]);
    w.session("shop", &live(json!([record("web1"), record("db1")])));
    {
        let s = opened_with(&w, fast(), &[json!({"project": "shop"})]);
        wait_for("the running call", || s.target("web1")["running"] == 1).await;
        assert_eq!(s.target("db1")["running"], 0);
        let lines = s.picture("log");
        let pairs: Vec<Value> = lines.iter().map(|l| json!([l["target"], l["status"]])).collect();
        assert_eq!(
            pairs,
            [
                json!(["session", "READY"]),
                json!(["web1", "STARTED"]),
                json!(["db1", "ok"])
            ]
        );
        let first = lines[1]["at"].as_str().unwrap().to_string();
        w.say(&[call(json!({"callId": "c1"}))]);
        wait_for("the end", || s.target("web1")["running"] == 0).await;
        assert_eq!(
            s.changed("unlog"),
            [json!({"t": "unlog", "project": "shop", "at": first})]
        );
        let lines = s.picture("log");
        assert_eq!(texts(&lines, "status"), ["READY", "ok", "ok"]);
        let last = lines[2]["at"].as_str().unwrap();
        assert_eq!(texts(&s.state.older("shop", last).unwrap(), "status"), ["READY", "ok"]);
        assert_eq!(texts(&s.state.older("shop", &first).unwrap(), "status"), ["READY"]);
    }
    let dead = world();
    dead.say(&[ready(ago(60000)), started(json!({"callId": "c2"}))]);
    dead.session("shop", &with(live(json!([record("web1")])), json!({"pid": dead_pid()})));
    let d = opened(&dead);
    wait_for("stopped", || d.any("project")["word"] == "stopped").await;
    assert_eq!(d.target("web1")["running"], 0);
}

#[tokio::test]
async fn many_refused_calls_with_made_up_names_are_one_count() {
    let w = world();
    let made = |prefix: &str| {
        (0..10000)
            .map(|i| refused(json!({"target": format!("{prefix}-{i}")})))
            .collect::<Vec<_>>()
    };
    w.say(&made("made-up"));
    let s = opened(&w);
    let counts = s.picture("counts");
    assert_eq!(counts.len(), 1);
    let denied: u64 = counts[0]["hours"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| h["denied"].as_u64().unwrap())
        .sum();
    assert_eq!(
        json!([counts[0]["kind"], counts[0]["name"], denied]),
        json!(["--", "unknown name", 10000])
    );
    assert!(js::stringify(&Value::Array(counts)).len() < 2000);
    w.say(&made("later"));
    wait_for("the counts", || {
        s.changed("counts")
            .last()
            .is_some_and(|c| c["rules"][0]["denied"] == 20000)
    })
    .await;
    assert_eq!(s.picture("counts").len(), 1);
}

// Every piece of a connection that FULL has, and its marks. 18082 is the local port of the port forward shop-way, which
// the page shows.
fn never() -> Vec<String> {
    let list = testing::fixtures()["CONNECTION"].clone();
    let mut never: Vec<String> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p.as_str().unwrap().to_string())
        .filter(|p| p != "18082")
        .collect();
    never.push(MARK.into());
    never
}

// Only the strings and numbers that carry text count: the numeric and place fields are skipped by their key.
fn texts_of(value: &Value, key: &str, out: &mut Vec<String>) {
    let not_text = [
        "at",
        "ms",
        "since",
        "time",
        "date",
        "ts",
        "created",
        "expires",
        "lastCall",
        "firstSeen",
        "seq",
    ];
    if not_text.contains(&key) {
        return;
    }
    match value {
        Value::String(text) => out.push(text.clone()),
        Value::Number(number) => out.push(number.as_f64().map(js::number_text).unwrap_or_default()),
        Value::Array(items) => items.iter().for_each(|item| texts_of(item, key, out)),
        Value::Object(object) => object.iter().for_each(|(k, v)| texts_of(v, k, out)),
        _ => {}
    }
}

fn leaks(value: &Value) -> Vec<String> {
    let mut texts = Vec::new();
    texts_of(value, "", &mut texts);
    let digits = |p: &str| p.bytes().all(|b| b.is_ascii_digit());
    never()
        .into_iter()
        .filter(|piece| {
            texts.iter().any(|text| {
                if digits(text) {
                    text == piece
                } else {
                    text.contains(piece.as_str())
                }
            })
        })
        .collect()
}

#[tokio::test]
async fn a_target_of_each_kind_only_fields_rules_names_and_states_leave() {
    let full = {
        let mut full = testing::fixtures()["FULL"].clone();
        let way = with(
            full["portforwards"]["ssh"][0].clone(),
            json!({"description": "shop tunnel"}),
        );
        full["extraCaFiles"] = json!([format!("/home/someone/{MARK}-ca.pem")]);
        full["portforwards"] = json!({"ssh": [way]});
        full
    };
    let w = world_of(&[("shop", full.clone()), ("default", full)]);
    let opening = |kind: &str, target: &str| {
        said(
            "target_opening",
            target,
            &format!("{MARK} web1.example.com:22 via bastion1"),
            ago(5000),
            kind,
        )
    };
    w.say(&[
        opening("ssh", "web1"),
        opening("pg", "pg"),
        opening("kube", "kube1"),
        opening("fwd", "shop-way"),
        line("target_up", "web1", ago(1000), "ssh"),
        ready(ago(4000)),
        call(json!({})),
        refused(json!({})),
    ]);
    w.append(&w.log_of("default"), &[opening("ssh", "web1")]);
    let found = read_projects(&kinds(), &w.env, None);
    let shop = found
        .projects
        .iter()
        .find(|p| p.name.as_deref() == Some("shop"))
        .unwrap();
    let records: Vec<Value> = shop
        .targets
        .iter()
        .filter(|t| t.item.kind != "mcp")
        .map(|t| {
            with(
                Value::Object(t.item.target.clone().unwrap()),
                json!({"kind": t.item.kind, "state": "up", "extra": MARK}),
            )
        })
        .collect();
    w.session(
        "shop",
        &with(
            live(json!(records)),
            json!({"forwards": [{"name": "shop-way", "description": MARK, "state": "up"}], "secret": MARK}),
        ),
    );
    let listen = paths::listen_dir(&w.env).unwrap();
    std::fs::create_dir_all(&listen).unwrap();
    ksp_wire::token::new_token(&w.env, time::now_ms()).unwrap();
    let client = json!({"from": "127.0.0.1", "client": "claude-code", "firstSeen": null, "lastCall": null, "calls": 2, "open": 1, "wrong": 1, "projects": ["shop"], "secret": MARK});
    let listener = json!({"version": 1, "pid": std::process::id(), "addresses": ["127.0.0.1:7777"], "tls": true, "secret": MARK, "clients": [client]});
    std::fs::write(format!("{listen}/listen.json"), js::stringify(&listener)).unwrap();
    let token = js::parse(&std::fs::read_to_string(ksp_wire::token::token_path(&w.env).unwrap()).unwrap()).unwrap();
    let s = opened_with(
        &w,
        fast(),
        &[
            json!({"project": "shop"}),
            json!({"secrets": {"project": "shop", "items": [{"name": "PG_PASS", "source": "command", "since": "2026-12-01", "value": MARK, "command": [MARK]}]}}),
            json!({"remembered": [{"name": "OLD", "since": "2026-10-03", "value": MARK}]}),
        ],
    );
    wait_for("the sessions", || {
        s.any("listener")["on"] == true && s.project("shop")["word"] == "running here"
    })
    .await;
    w.say(&[opening("ssh", "web1")]);
    wait_for("the OPENING line as it comes", || !s.changed("log").is_empty()).await;
    let mut lines = read(s.state.picture());
    lines.extend(s.changes());
    lines.retain(|l| l["t"] != "paths");
    let mut openings: Vec<(String, String)> = of_type(&lines, "log")
        .iter()
        .filter(|l| l["status"] == "OPENING")
        .map(|l| (l["project"].as_str().unwrap().into(), l["at"].as_str().unwrap().into()))
        .collect();
    openings.sort();
    openings.dedup();
    assert_eq!(openings.len(), 6);
    let records: Vec<Value> = openings.iter().map(|(p, at)| s.state.record(p, at).unwrap()).collect();
    let last = of_type(&lines, "log").last().unwrap()["at"]
        .as_str()
        .unwrap()
        .to_string();
    let older = s.state.older("shop", &last).unwrap();
    assert_eq!(older.iter().filter(|l| l["status"] == "OPENING").count(), 4);
    let all = json!([lines, records, older]);
    assert_eq!(leaks(&all), Vec::<String>::new());
    assert!(!js::stringify(&all).contains(token["sha256"].as_str().unwrap()));
    assert_eq!(
        s.any("listener"),
        json!({"t": "listener", "on": true, "addresses": ["127.0.0.1:7777"], "tls": true,
               "token": {"state": "ok", "created": token["created"], "expires": token["expires"]},
               "clients": [{"from": "127.0.0.1", "client": "claude-code", "connected": true, "lastCall": null, "calls": 2, "wrong": 1, "projects": ["shop"]}]})
    );
    assert_eq!(
        s.any("remembered"),
        json!({"t": "remembered", "items": [{"name": "OLD", "since": "2026-10-03"}]})
    );
    // Settings and rules are exactly those of fields_of and rules_of; the JSON view that of json_of.
    let kinds = kinds();
    for project in &read_projects(&kinds, &w.env, None).projects {
        let name = project.name.as_deref().unwrap_or("default");
        for target in &project.targets {
            let fields: Vec<Value> = fields_of(&target.item)
                .iter()
                .map(|f| json!({"name": f.name, "value": f.value}))
                .collect();
            let shown = s.latest("target", |l| {
                l["project"] == name
                    && l["name"] == target.name.as_deref().unwrap()
                    && l["fields"].as_array().unwrap().len() == fields.len()
            });
            assert_eq!(shown["fields"], json!(fields), "{:?}", target.name);
            let rules = rules_of(&target.item).map(|r| json!({"allow": r.allow, "block": r.block}));
            assert_eq!(shown["rules"], json!(rules), "{:?}", target.name);
            let written = target.written().cloned().map(Value::Object);
            assert_eq!(
                shown["json"],
                json_of(&target.item, written.as_ref()),
                "{:?}",
                target.name
            );
            assert_eq!(leaks(&shown["json"]), Vec::<String>::new());
        }
    }
    assert_eq!(
        s.any("forward"),
        json!({"t": "forward", "project": "shop", "name": "shop-way", "description": "shop tunnel", "port": 18082, "state": "up"})
    );
}

#[tokio::test]
async fn the_json_view_of_an_invalid_inventory_shows_no_mark() {
    let m = |n: u32| format!("{MARK}-{n}");
    let marks = json!({
        "host": m(1), "port": m(2), "user": m(3), "database": m(4), "url": m(5), "baseUrl": m(6), "tunnel": {"host": m(7), "jumps": [m(8)]},
        "jumps": [m(9)], "options": [m(10)], "headers": {"Authorization": m(11)}, "init": [m(12)], "identityFile": m(13), "folder": m(14),
        "program": m(15), "kubeconfig": m(16), "description": m(17), "passwordEnv": m(18), "allow": [m(19)], "block": [m(20)],
        "futureField": {"host": m(21), "list": [m(22)]},
    });
    let named = |name: &str| {
        let mut out = json!({"name": name});
        out.as_object_mut().unwrap().extend(marks.as_object().unwrap().clone());
        out
    };
    let w = world_of(&[(
        "later",
        json!({"targets": {"ssh": [named("web1")], "postgres": [named("pg")], "http": [named("api")]}}),
    )]);
    let s = opened(&w);
    let of = |kind: &str| s.latest("target", |l| l["project"] == "later" && l["kind"] == kind);
    wait_for("the target lines", || !of("ssh").is_null()).await;
    let mut lines = read(s.state.picture());
    lines.extend(s.changes());
    lines.retain(|l| l["t"] != "paths");
    assert_eq!(leaks(&json!(lines)), Vec::<String>::new());
    assert!(!js::stringify(&json!(lines)).contains(MARK));
    let mut hidden: Object = marks
        .as_object()
        .unwrap()
        .keys()
        .map(|k| (k.clone(), json!("[hidden]")))
        .collect();
    hidden.insert("tunnel".into(), json!({"host": "[hidden]", "jumps": "[hidden]"}));
    hidden.insert("headers".into(), json!({"Authorization": "[hidden]"}));
    hidden.insert("futureField".into(), json!({"host": "[hidden]", "list": "[hidden]"}));
    for (kind, name) in [("ssh", "web1"), ("pg", "pg"), ("http", "api")] {
        let mut want = Object::new();
        want.insert("name".into(), name.into());
        want.extend(hidden.clone());
        assert_eq!(of(kind)["json"], Value::Object(want), "{name}");
        assert_eq!(of(kind)["rules"], Value::Null);
    }
}

#[tokio::test]
async fn a_broken_inventory_session_file_and_projects_folder() {
    let w = world_of(&[
        ("shop", json!("{ not json")),
        (
            "raw",
            json!({"targets": {"ssh": [{"name": "web1", "host": "web1.example.com", "description": "web box", "bogus": true}, {"host": "x"}]}}),
        ),
        ("locked", json!({"targets": {"ssh": [web1()]}})),
    ]);
    std::fs::set_permissions(w.inventory("locked"), std::fs::Permissions::from_mode(0o000)).unwrap();
    let root = std::fs::read(w.inventory("locked")).is_ok();
    w.session("shop", &json!("{ broken"));
    w.say(&[ready(ago(60000))]);
    {
        let s = opened(&w);
        wait_for("the word", || s.project("shop")["word"] == "stopped").await;
        assert_eq!(s.project("shop")["error"], NOT_VALID);
        assert_eq!(s.project("shop")["targets"], json!([]));
        assert_eq!(s.project("raw")["error"], NOT_VALID);
        assert_eq!(s.project("raw")["targets"], json!([{"kind": "ssh", "name": "web1"}]));
        assert_eq!(
            s.latest("target", |l| l["project"] == "raw"),
            json!({"t": "target", "project": "raw", "kind": "ssh", "name": "web1", "description": null, "state": null, "since": null,
                   "otherRules": false, "running": 0, "fields": [{"name": "description", "value": "set"}], "rules": null,
                   "json": {"name": "web1", "host": "[hidden]", "description": "[hidden]", "bogus": "[hidden]"}})
        );
        if !root {
            assert_eq!(s.project("locked")["error"], CANNOT_READ);
        }
    }
    std::fs::set_permissions(w.inventory("locked"), std::fs::Permissions::from_mode(0o600)).unwrap();
    if root {
        return;
    }
    let shop = json!({"targets": {"ssh": [web1()]}});
    let folder = world_of(&[("default", shop.clone()), ("shop", shop)]);
    let projects = folder.env["KSPROXY_CONFIG_DIR"].clone() + "/projects";
    std::fs::set_permissions(&projects, std::fs::Permissions::from_mode(0o000)).unwrap();
    let f = opened(&folder);
    let listed = f.picture("projects");
    std::fs::set_permissions(&projects, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(
        listed,
        [json!({"t": "projects", "names": ["default"], "problem": true})]
    );
}

#[tokio::test]
async fn no_connection_to_the_control_socket_of_this_start_and_one_for_each_change_of_another() {
    let shop = json!({"targets": {"ssh": [web1()]}});
    let w = world_of(&[("shop", shop.clone()), ("other", shop)]);
    for name in ["shop", "other"] {
        w.append(&w.log_of(name), &[ready(ago(60000))]);
        w.session(name, &with(live(json!([record("web1")])), json!({"project": name})));
    }
    let here = server(&w.socket("shop"), true);
    let there = server(&w.socket("other"), true);
    let s = opened_with(&w, fast(), &[json!({"project": "shop"})]);
    wait_for("the word", || s.project("other")["word"] == "running elsewhere").await;
    settle(300).await;
    assert_eq!((here.load(Ordering::SeqCst), there.load(Ordering::SeqCst)), (0, 1));
    w.session(
        "other",
        &with(
            live(json!([record("web1")])),
            json!({"project": "other", "startedAt": ago(1)}),
        ),
    );
    wait_for("the second connection", || there.load(Ordering::SeqCst) == 2).await;
    settle(300).await;
    assert_eq!((here.load(Ordering::SeqCst), there.load(Ordering::SeqCst)), (0, 2));
}

#[tokio::test]
async fn told_only_good_names_sources_and_dates() {
    let w = world_of(&[("default", json!({"targets": {"ssh": [web1()]}}))]);
    let s = opened(&w);
    let items = json!([{"name": "GOOD", "source": "env"}, {"name": "bad name", "source": "env"}, {"name": "X", "source": "elsewhere"}, "no object",
                       {"name": "Y", "source": "store", "since": "yesterday"}]);
    for told in [
        json!({"project": "default"}),
        json!({"project": 7}),
        json!({"secrets": {"project": null, "items": items}}),
        json!({"secrets": {"project": 7, "items": []}}),
        json!({"secrets": {"project": "shop", "items": "none"}}),
        json!({"remembered": null}),
        json!({"stopping": false}),
    ] {
        s.state.told(&told);
    }
    wait_for("the told lines", || {
        !s.any("remembered").is_null() && s.any("secrets")["items"].as_array().is_some_and(|i| i.len() == 2)
    })
    .await;
    assert_eq!(s.any("remembered"), json!({"t": "remembered", "items": null}));
    let got: Vec<Value> = s.any("secrets")["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| json!([i["name"], i["source"], i["since"], i["state"]]))
        .collect();
    assert_eq!(
        got,
        [json!(["GOOD", "env", null, "set"]), json!(["Y", "store", null, "set"])]
    );
    assert_eq!(s.any("project")["own"], true);
    s.state.told(&json!({"stopping": true}));
    wait_for("stopping", || s.any("hello")["stopping"] == true).await;
    assert_eq!(s.state.projects(), ["default"]);
    assert_eq!(s.state.older("nothing", "1:2:3"), None);
    assert_eq!(s.state.older("default", "no place"), None);
    assert_eq!(s.state.record("default", "1:2:3"), None);
    assert_eq!(s.state.record("Bad Name", "1:2:3"), None);
}

#[tokio::test]
async fn a_project_added_later_is_read_and_followed_and_a_failed_read_is_tried_again() {
    let w = world();
    let fail = Arc::new(AtomicBool::new(false));
    let failing = Arc::clone(&fail);
    let now: Now = Arc::new(move || {
        assert!(!failing.load(Ordering::SeqCst), "now failed");
        time::now_ms()
    });
    let s = opened_with(&w, Options { now, ..fast() }, &[]);
    w.write_inventory("more", &json!({"targets": {"ssh": [web1()]}}));
    w.append(&w.log_of("more"), &[call(json!({"command": "from more"}))]);
    wait_for("the new project", || {
        s.changed("log").iter().any(|l| l["project"] == "more")
    })
    .await;
    assert_eq!(s.any("projects")["names"], json!(["more", "shop"]));
    w.append(&w.log_of("more"), &[call(json!({"command": "followed"}))]);
    wait_for("followed", || s.commands().iter().any(|c| c == "followed")).await;
    std::fs::remove_file(w.inventory("more")).unwrap();
    wait_for("gone", || s.any("projects")["names"].as_array().unwrap().len() == 1).await;
    fail.store(true, Ordering::SeqCst);
    settle(200).await;
    fail.store(false, Ordering::SeqCst);
    w.say(&[call(json!({"command": "still"}))]);
    wait_for("still read", || s.commands().iter().any(|c| c == "still")).await;
}

#[tokio::test]
async fn the_text_an_agent_typed_stands_in_its_line_and_nothing_of_the_connection() {
    let (bootstrap, host) = ("kafka-broker-mark.example.com:9093", "es-host-mark.example.com");
    let w = world_of(&[(
        "default",
        json!({"targets": {"kafka": [{"name": "kafka-prod", "bootstrap": bootstrap, "allow": ["topics --list"]}],
        "elasticsearch": [{"name": "es-prod", "url": format!("https://{host}:9200"), "allow": ["GET /"]}]}}),
    )]);
    let typed = "topics --list --bootstrap-server kafka:9093";
    w.append(&w.log_of("default"), &[
        ready(ago(60000)),
        json!({"ts": ago(900), "tool": "kafka_exec", "kind": "kafka", "target": "kafka-prod", "command": typed, "decision": "refused", "short": "option set by ksproxy", "reason": "the option --bootstrap-server is set by ksproxy for this target and cannot be given"}),
        json!({"ts": ago(800), "tool": "elasticsearch_request", "kind": "es", "target": "es-prod", "request": {"method": "GET", "path": "/"}, "decision": "allowed", "rule": "GET /", "exitCode": 0, "durationMs": 10, "httpStatus": 200}),
    ]);
    let s = opened(&w);
    let lines = read(s.state.picture());
    let text = js::stringify(&json!(lines));
    assert_eq!(of_type(&lines, "project")[0]["error"], Value::Null);
    assert!(of_type(&lines, "target").iter().all(|l| !l["rules"].is_null()));
    let of = |target: &str| {
        of_type(&lines, "log")
            .into_iter()
            .find(|l| l["target"] == target)
            .unwrap()
    };
    assert_eq!(of("kafka-prod")["command"], format!("{typed}  [option set by ksproxy]"));
    assert_eq!(of("kafka-prod")["kind"], "kfk");
    assert_eq!(of("es-prod")["kind"], "es");
    for piece in [
        bootstrap,
        "kafka-broker-mark",
        host,
        "es-host-mark",
        ":9200",
        "\"port\":9200",
    ] {
        assert!(!text.contains(piece), "{piece}");
    }
}

#[tokio::test]
async fn a_record_of_a_call_whole_with_its_detail() {
    let w = world();
    let long = format!("{} end", "y".repeat(CELL_MAX + 500));
    w.say(&[
        call(json!({"command": long, "from": "192.0.2.40", "client": "claude", "callId": "c9", "stdoutBytes": 12, "timedOut": false, "review": {"certainty": "sure", "reason": "fine"}, "host": MARK})),
        json!({"ts": ago(10), "event": "forward_connection", "kind": "fwd", "target": "way"}),
        json!("[1, 2]\n"),
        json!("not json\n"),
    ]);
    let s = opened(&w);
    let first = s.picture("log")[0].clone();
    assert_eq!(first["cut"], true);
    assert_eq!(js::len(first["command"].as_str().unwrap()), CELL_MAX);
    assert!(first["command"].as_str().unwrap().ends_with('…'));
    let at = first["at"].as_str().unwrap();
    let whole = s.state.record("shop", at).unwrap();
    assert_eq!(whole["command"], long);
    assert_eq!(
        whole["detail"],
        json!({"decision": "allowed", "rule": "uptime", "from": "192.0.2.40", "client": "claude", "callId": "c9", "exitCode": 0, "durationMs": 300, "stdoutBytes": 12, "timedOut": false, "review": {"certainty": "sure", "reason": "fine"}})
    );
    let mut parts = at.split(':');
    let (dev, ino, offset): (&str, &str, usize) = (
        parts.next().unwrap(),
        parts.next().unwrap(),
        parts.next().unwrap().parse().unwrap(),
    );
    let bytes = std::fs::read(w.log_of("shop")).unwrap();
    let lines: Vec<usize> = bytes.split(|b| *b == b'\n').map(<[u8]>::len).collect();
    let second = offset + lines[0] + 1;
    let third = second + lines[1] + 1;
    let place = |at: usize| format!("{dev}:{ino}:{at}");
    for none in [second, third, third + lines[2] + 1, 5, bytes.len() + 10, bytes.len()] {
        assert_eq!(s.state.record("shop", &place(none)), None, "{none}");
    }
    assert_eq!(
        texts(&s.state.older("shop", &place(bytes.len())).unwrap(), "status"),
        ["ok"]
    );
}

#[tokio::test]
async fn records_hold_the_bare_command() {
    let w = world();
    let base = call(
        json!({"command": "select 1", "from": "192.0.2.40", "stdoutBytes": 12, "stderrBytes": 3, "review": {"certainty": "sure", "reason": "only reads"}}),
    );
    let denied = without(
        call(
            json!({"command": "drop table x", "decision": "refused", "short": "not on allowlist", "reason": "a long reason", "from": "192.0.2.40"}),
        ),
        "rule",
    );
    w.say(&[
        base,
        denied,
        json!({"ts": ago(10), "event": "list", "from": "192.0.2.40"}),
    ]);
    let s = opened(&w);
    let lines = s.picture("log");
    assert_eq!(lines.len(), 3);
    let by = |status: &str| lines.iter().find(|l| l["status"] == status).unwrap();
    let record = |status: &str| s.state.record("shop", by(status)["at"].as_str().unwrap()).unwrap();
    let ok = record("ok");
    assert_eq!(ok["command"], "select 1");
    assert_eq!(
        json!([
            ok["detail"]["stdoutBytes"],
            ok["detail"]["stderrBytes"],
            ok["detail"]["review"]["reason"],
            ok["detail"]["from"]
        ]),
        json!([12, 3, "only reads", "192.0.2.40"])
    );
    assert_eq!(by("ok")["command"], "from 192.0.2.40  select 1  (model: only reads)");
    let refusal = record("DENIED");
    assert_eq!(refusal["command"], "drop table x");
    assert_eq!(
        json!([refusal["detail"]["short"], refusal["detail"]["reason"]]),
        json!(["not on allowlist", "a long reason"])
    );
    assert_eq!(
        by("DENIED")["command"],
        "from 192.0.2.40  drop table x  [not on allowlist]"
    );
    assert_eq!(record("LIST")["command"], "list_targets");
}

#[tokio::test]
async fn the_code_of_a_web_answer_shows_as_the_status() {
    let w = world();
    let web = |command: &str, code: i64, status: Value| {
        call(
            json!({"kind": "http", "tool": "http_request", "target": "api", "command": command, "exitCode": code, "httpStatus": status}),
        )
    };
    let mut entries = vec![web("GET /a", 0, json!(201)), web("GET /b", 1, json!(404))];
    entries
        .extend([json!(99), json!(600), json!(1.5), json!("404"), Value::Null].map(|status| web("GET /c", 1, status)));
    w.say(&entries);
    let s = opened(&w);
    let lines = s.picture("log");
    let got: Vec<Value> = lines.iter().map(|l| json!([l["status"], l["color"]])).collect();
    let mut want = vec![json!(["201", "green"]), json!(["404", "yellow"])];
    want.extend(vec![json!(["exit 1", "yellow"]); 5]);
    assert_eq!(got, want);
    let detail = |i: usize| s.state.record("shop", lines[i]["at"].as_str().unwrap()).unwrap()["detail"].clone();
    assert_eq!(detail(1)["httpStatus"], 404);
    for i in 2..7 {
        assert!(detail(i).get("httpStatus").is_none());
    }
}

#[tokio::test]
async fn older_gives_older_lines_from_older_files_too() {
    let w = world();
    let dir = w.log_dir("shop");
    let old: Vec<Value> = (0..50).map(|i| call(json!({"command": format!("old {i}")}))).collect();
    w.append(&format!("{dir}/audit-20261211-000000.log"), &old);
    std::fs::create_dir(format!("{dir}/audit-20261210-000000.log")).unwrap();
    w.say(
        &(0..300)
            .map(|i| call(json!({"command": i.to_string()})))
            .collect::<Vec<_>>(),
    );
    let s = opened(&w);
    let logs = s.picture("log");
    let older = s
        .state
        .older("shop", logs.last().unwrap()["at"].as_str().unwrap())
        .unwrap();
    assert_eq!(older.len(), OLDER_LINES);
    assert_eq!(
        json!([older[0]["command"], older[OLDER_LINES - 1]["command"]]),
        json!(["99", "298"])
    );
    let three = logs.iter().find(|l| l["command"] == "3").unwrap();
    let few = s.state.older("shop", three["at"].as_str().unwrap()).unwrap();
    let mut want: Vec<String> = (0..50).map(|i| format!("old {i}")).collect();
    want.extend(["0", "1", "2"].map(str::to_string));
    assert_eq!(texts(&few, "command"), want);
}

#[tokio::test]
async fn what_is_no_entry_an_entry_that_gives_no_cells_and_lines_read_while_closing() {
    let w = world();
    let odd = json!("{\"event\":\"target_up\",\"kind\":\"ssh\",\"target\":{\"toString\":5}}\n");
    w.say(&[odd.clone(), call(json!({"command": "one"}))]);
    let s = opened(&w);
    assert_eq!(texts(&s.picture("log"), "command"), ["one"]);
    w.say(&[json!("[1]\n"), json!("5\n"), odd, call(json!({"command": "two"}))]);
    wait_for("the next call", || s.changed("log").len() == 1).await;
    assert_eq!(texts(&s.changed("log"), "command"), ["two"]);
    w.say(&[call(json!({"command": "three"}))]);
    s.state.told(&json!({"stopping": true}));
    s.state.close();
    let seen = s.changes().len();
    settle(100).await;
    assert_eq!(s.changes().len(), seen);
}

#[tokio::test]
async fn a_log_that_is_a_folder_and_older_files_left_out_of_the_first_read() {
    let w = world();
    std::fs::create_dir_all(w.log_of("shop")).unwrap();
    let dir = w.log_dir("shop");
    std::fs::create_dir(format!("{dir}/audit-20261216-000000.log")).unwrap();
    let old = |stamp: &str| format!("{dir}/audit-{stamp}.log");
    w.append(
        &old("20261215-000000"),
        &[ready(ago(3000)), call(json!({"command": "kept"}))],
    );
    w.append(
        &old("20261214-000000"),
        &[call(json!({"command": "too old", "ts": ago(3 * 86_400_000)}))],
    );
    for stamp in ["20261214-000000", "20261215-000000"] {
        let then = std::time::SystemTime::now() - Duration::from_secs(3 * 86400);
        std::fs::File::options()
            .write(true)
            .open(old(stamp))
            .unwrap()
            .set_modified(then)
            .unwrap();
    }
    let s = opened(&w);
    let logs = s.picture("log");
    assert_eq!(texts(&logs, "command"), ["", "kept"]);
    let kept = logs[1]["at"].as_str().unwrap();
    assert_eq!(texts(&s.state.older("shop", kept).unwrap(), "command"), ["too old", ""]);
    let start = format!("{}:0", kept.rsplit_once(':').unwrap().0);
    assert_eq!(texts(&s.state.older("shop", &start).unwrap(), "command"), ["too old"]);
}

#[tokio::test]
async fn a_tick_that_waits_is_not_started_twice_and_a_read_that_throws() {
    let shop = json!({"targets": {"ssh": [web1()]}});
    let w = world_of(&[("shop", shop.clone()), ("other", shop)]);
    w.session(
        "other",
        &with(live(json!([record("web1")])), json!({"project": "other"})),
    );
    let silent = server(&w.socket("other"), false);
    {
        let s = opened_with(
            &w,
            Options {
                session: Duration::from_millis(10),
                wait: Duration::from_millis(500),
                ..fast()
            },
            &[],
        );
        wait_for("the wait", || silent.load(Ordering::SeqCst) == 1).await;
        settle(50).await;
        assert_eq!(silent.load(Ordering::SeqCst), 1);
        s.state.close();
        let seen = s.changes().len();
        settle(600).await;
        assert_eq!(s.changes().len(), seen);
    }
    let listen = paths::listen_dir(&w.env).unwrap();
    std::fs::create_dir_all(&listen).unwrap();
    let listener =
        json!({"version": 1, "pid": std::process::id(), "addresses": ["127.0.0.1:7777"], "tls": false, "clients": []});
    std::fs::write(format!("{listen}/listen.json"), js::stringify(&listener)).unwrap();
    let fail = Arc::new(AtomicBool::new(true));
    let failing = Arc::clone(&fail);
    let alive: Live = Arc::new(move |_| {
        assert!(!failing.load(Ordering::SeqCst), "no");
        true
    });
    let t = opened_with(&w, Options { live: alive, ..fast() }, &[]);
    settle(150).await;
    assert_eq!(t.any("listener")["on"], false);
    fail.store(false, Ordering::SeqCst);
    wait_for("the listener", || t.any("listener")["on"] == true).await;
    assert_eq!(
        t.any("listener")["token"],
        json!({"state": "none", "created": null, "expires": null})
    );
}

#[tokio::test]
async fn an_on_change_that_panics_does_not_stop_the_state() {
    let w = world();
    let state = State::new(w.env.clone(), kinds(), fast());
    let changes = Arc::new(Mutex::new(Vec::new()));
    let fail = Arc::new(AtomicBool::new(false));
    let (kept, failing) = (Arc::clone(&changes), Arc::clone(&fail));
    state.open(Box::new(move |change| {
        assert!(!failing.swap(false, Ordering::SeqCst), "cannot take it");
        kept.lock().unwrap().push(value_of(change));
    }));
    let has = |t: &str| changes.lock().unwrap().iter().any(|l: &Value| l["t"] == t);
    wait_for("the first tick", || has("project")).await;
    fail.store(true, Ordering::SeqCst);
    state.told(&json!({"stopping": true}));
    wait_for("the panic", || !fail.load(Ordering::SeqCst)).await;
    w.say(&[call(json!({"command": "later"}))]);
    wait_for("the next", || has("log")).await;
    assert_eq!(
        changes
            .lock()
            .unwrap()
            .iter()
            .filter(|l| l["t"] == "log")
            .map(|l| l["command"].clone())
            .collect::<Vec<_>>(),
        [json!("later")]
    );
}

#[tokio::test]
async fn a_project_added_later_keeps_only_the_lines_that_stay_and_a_removed_one_sends_nothing() {
    let w = world();
    w.say(&[call(json!({"command": "shop", "ts": ago(10)}))]);
    let s = opened_with(
        &w,
        Options {
            max_lines: 50,
            ..fast()
        },
        &[],
    );
    w.append(
        &w.log_of("more"),
        &(0..3000)
            .map(|i| call(json!({"command": format!("more {i}"), "ts": ago(100_000 - i)})))
            .collect::<Vec<_>>(),
    );
    w.write_inventory("more", &json!({"targets": {"ssh": [web1()]}}));
    wait_for("the new project", || {
        s.any("projects")["names"].as_array().unwrap().len() == 2 && s.changed("log").len() == 49
    })
    .await;
    settle(100).await;
    assert_eq!(
        texts(&s.changed("log"), "command"),
        (2951..3000).map(|i| format!("more {i}")).collect::<Vec<_>>()
    );
    assert_eq!(s.picture("log").last().unwrap()["command"], "shop");
    std::fs::remove_file(w.inventory("more")).unwrap();
    wait_for("gone", || s.any("projects")["names"].as_array().unwrap().len() == 1).await;
    let seen = s.changes().len();
    w.append(&w.log_of("more"), &[call(json!({"command": "after"}))]);
    settle(150).await;
    assert!(!s.changes()[seen..].iter().any(|l| l["project"] == "more"));
}

// Node runs this with a heap of 64 MB; the page process has that limit as a counter in its allocator. Here: what goes out
// of six full files is what the lines kept hold.
#[tokio::test]
async fn a_project_added_later_with_six_full_log_files_sends_at_most_the_lines_kept() {
    let w = world();
    let s = opened_with(
        &w,
        Options {
            session: Duration::from_millis(100),
            follow: Duration::from_millis(100),
            ..fast()
        },
        &[],
    );
    let line = js::stringify(&call(json!({"command": "u", "ts": ago(0)}))) + "\n";
    let text = line.repeat(5 * 1024 * 1024 / line.len());
    std::fs::create_dir_all(w.log_dir("late")).unwrap();
    for i in 0..5 {
        std::fs::write(format!("{}/audit-2026121{i}-000000.log", w.log_dir("late")), &text).unwrap();
    }
    std::fs::write(w.log_of("late"), &text).unwrap();
    w.write_inventory(
        "late",
        &json!({"targets": {"ssh": [{"name": "web1", "host": "web1.example.com"}]}}),
    );
    wait_for("the lines", || !s.changed("log").is_empty()).await;
    assert!(s.changes().len() < MAX_LINES + 100);
}

#[tokio::test]
async fn the_first_read_counts_the_calls_of_a_target_that_only_the_session_has() {
    let w = world();
    w.say(&[
        ready(ago(60000)),
        call(json!({"target": "app9"})),
        refused(json!({"short": "blocked", "reason": "blocked by block[0]: rm *"})),
    ]);
    w.session(
        "shop",
        &live(json!([
            record("app9"),
            with(record("web1"), json!({"block": ["other"]}))
        ])),
    );
    let s = opened(&w);
    let got: Vec<Value> = s
        .picture("counts")
        .iter()
        .map(|c| {
            json!([
                c["name"],
                c["rules"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|r| r["rule"].clone())
                    .collect::<Vec<_>>()
            ])
        })
        .collect();
    assert_eq!(got, [json!(["app9", ["allow"]]), json!(["web1", ["block"]])]);
}

#[tokio::test]
async fn the_names_start_tells_are_at_most_1000_and_no_file_of_a_secret_is_listed() {
    let w = world_of(&[(
        "shop",
        json!({"targets": {"redis": [{"name": "cache", "host": "db1", "passwordEnv": "WEB_KEY", "userEnv": "WEB_USER",
        "tunnel": {"host": "bastion1", "identityFile": format!("/home/someone/{MARK}")}}]}}),
    )]);
    let s = opened(&w);
    for i in 0..1005 {
        s.state.told(&json!({"project": format!("p{i}")}));
    }
    s.state.told(&json!({"project": "p1"}));
    assert_eq!(s.state.projects().len(), 1001);
    wait_for("the secrets", || {
        s.any("secrets")["items"].as_array().is_some_and(|i| !i.is_empty())
    })
    .await;
    assert_eq!(
        texts(s.any("secrets")["items"].as_array().unwrap(), "name"),
        ["WEB_KEY"]
    );
    assert_eq!(leaks(&json!(s.changes())), Vec::<String>::new());
}

#[tokio::test]
async fn the_paths_line_once_in_the_picture_only() {
    let (node, bin) = ("/opt/node/bin/node", "/opt/ksproxy/bin/ksproxy.js");
    let w = world_of(&[
        ("shop", json!({"targets": {"ssh": [web1()]}})),
        ("broken", json!("{ not json")),
    ]);
    w.say(&[ready(ago(60000)), call(json!({}))]);
    let s = opened_with(
        &w,
        Options {
            node: Some(node.into()),
            bin: Some(bin.into()),
            ..fast()
        },
        &[],
    );
    assert_eq!(s.picture("paths"), [json!({"t": "paths", "node": node, "bin": bin})]);
    settle(150).await;
    let at = s.picture("log")[0]["at"].as_str().unwrap().to_string();
    let mut others: Vec<Value> = read(s.state.picture())
        .into_iter()
        .filter(|l| l["t"] != "paths")
        .collect();
    others.extend(s.changes());
    others.extend(s.state.older("shop", &at).unwrap());
    others.push(s.state.record("shop", &at).unwrap());
    assert!(s.picture("project").iter().any(|l| !l["error"].is_null()));
    for line in &others {
        assert!(!js::stringify(line).contains("/opt/"), "{line}");
    }
    assert!(s.changed("paths").is_empty());
}

// The program is one file, as a program file of Node: node is that file, and there is no script.
#[tokio::test]
async fn the_paths_line_by_default_names_the_program_file() {
    let w = world();
    let s = opened(&w);
    let program = std::env::current_exe().unwrap().to_string_lossy().into_owned();
    assert_eq!(
        s.picture("paths"),
        [json!({"t": "paths", "node": program, "bin": null})]
    );
}

#[tokio::test]
async fn told_ended_the_project_is_no_longer_run_by_this_start() {
    let w = world_of(&[("shop", testing::fixtures()["FULL"].clone())]);
    let s = opened(&w);
    s.state.told(&json!({"project": "shop"}));
    s.state.told(&json!({"project": null}));
    s.state
        .told(&json!({"secrets": {"project": "shop", "items": [{"name": "PG_PASS", "source": "env"}]}}));
    wait_for("own", || s.project("shop")["own"] == true).await;
    s.state.told(&json!({"ended": 7}));
    s.state.told(&json!({"ended": "shop"}));
    s.state.told(&json!({"ended": null}));
    wait_for("not own", || s.project("shop")["own"] == false).await;
    assert!(!s.state.projects().contains(&"default".to_string()));
    wait_for("no secret set", || {
        s.latest("secrets", |l| l["project"] == "shop")["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|i| i["state"] != "set")
    })
    .await;
}

#[tokio::test]
async fn the_call_of_a_line_for_the_rule_test() {
    let w = world();
    let start = with(
        call(json!({"ruleAt": "allow[0]", "rulesVersion": "aaaaaaaaaaaaaaaa"})),
        json!({"event": "call_start"}),
    );
    w.say(&[
        start,
        refused(json!({})),
        ready(ago(5)),
        call(json!({"kind": "no"})),
        without(call(json!({})), "command"),
        call(json!({"target": 5})),
    ]);
    let s = opened(&w);
    let file = w.log_of("shop");
    let mut at = Vec::new();
    crate::read::first_read(&file, 0.0, |_, place| at.push(crate::read::place_text(place))).unwrap();
    let line = |i: usize| s.state.test_line("shop", &at[i]);
    let want = |decision: &str, rule_at: Value, version: Value| {
        Some(
            json!({"kind": "ssh", "name": "web1", "input": "uptime", "logged": {"decision": decision, "ruleAt": rule_at, "rulesVersion": version}}),
        )
    };
    assert_eq!(line(0), want("allowed", json!("allow[0]"), json!("aaaaaaaaaaaaaaaa")));
    assert_eq!(line(1), want("refused", Value::Null, Value::Null));
    for i in 2..6 {
        assert_eq!(line(i), None, "{i}");
    }
    assert_eq!(s.state.test_line("shop", "1:2:3"), None);
}

// test/web-page-safety.test.js: the lines of the golden entries of test/golden-entries.js, exported to tests/data. That
// the page draws them is JavaScript.
#[tokio::test]
async fn the_line_of_the_stream_holds_the_cells_of_log_fields() {
    let w = world_of(&[(
        "shop",
        json!({"targets": {"ssh": [{"name": "web1", "host": "web1.example.com", "allow": ["uptime"]}]}}),
    )]);
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/golden-entries.json");
    let golden = js::parse(&std::fs::read_to_string(file).unwrap()).unwrap();
    let now = time::now_ms();
    let entries: Vec<Value> = golden
        .as_array()
        .unwrap()
        .iter()
        .map(|pair| pair[1].clone())
        .filter(|entry| entry.get("ts").is_some())
        .take(120)
        .enumerate()
        .map(|(i, entry)| with(entry, json!({"ts": time::iso_string(now - (200 - i as i64) * 1000)})))
        .collect();
    w.say(&entries);
    let s = opened(&w);
    let kinds = kinds();
    let cut = |command: &str| {
        if js::len(command) > CELL_MAX {
            format!("{}…", js::slice(command, 0, Some(CELL_MAX as i64 - 1)))
        } else {
            command.to_string()
        }
    };
    let mut want: Vec<Value> = entries
        .iter()
        .filter_map(|entry| {
            let options = ksp_base::audit::FieldOptions {
                project: Some("shop"),
                several: true,
                ..Default::default()
            };
            let fields =
                ksp_base::audit::log_fields(&kinds, &ksp_wire::log_read::bare(entry.as_object().unwrap()), options)?;
            Some(json!([
                fields.kind,
                fields.name,
                fields.status,
                fields.duration,
                cut(&fields.command)
            ]))
        })
        .collect();
    assert!(want.len() > 50);
    let mut got: Vec<Value> = s
        .picture("log")
        .iter()
        .map(|l| json!([l["kind"], l["name"], l["status"], l["duration"], l["command"]]))
        .collect();
    want.sort_by_key(js::stringify);
    got.sort_by_key(js::stringify);
    assert_eq!(got, want);
}

// src/web/state.js, cellsOf: every entry is made bare, so a line of an older log names no server, in the lines that the
// page starts with and in those that come later. The words are what Node 26.15.1 gives for these entries.
#[tokio::test]
async fn the_lines_of_the_page_name_no_server() {
    let w = world();
    let text = "the first server bastion.example.com failed: no answer";
    let entries = || {
        let said =
            |event: &str| json!({"ts": ago(10), "event": event, "kind": "ssh", "target": "web1", "message": text});
        let refused = |key: &str, why: &str| {
            let base = json!({"command": "uptime", "decision": "refused", "reason": "x"});
            without(with(call(base), json!({ key: why })), "rule")
        };
        [
            said("target_down"),
            said("target_warn"),
            said("target_skipped"),
            refused("reason", text),
            refused("short", "the shared connection to bastion.example.com is closed"),
        ]
    };
    let node = [
        "its first server failed: no answer",
        "its first server failed: no answer",
        "its first server failed: no answer",
        "uptime  [its first server failed: no answer]",
        "uptime  [the shared connection of its tunnel is closed]",
    ];
    let mut want = node.to_vec();
    want.sort_unstable();
    w.say(&entries());
    let s = opened(&w);
    let sorted = |lines: Vec<Value>| {
        let mut got: Vec<String> = lines
            .iter()
            .map(|l| l["command"].as_str().unwrap().to_string())
            .collect();
        got.sort_unstable();
        got
    };
    assert_eq!(sorted(s.picture("log")), want, "the older lines");
    w.say(&entries());
    wait_for("the live lines", || s.changed("log").len() == node.len()).await;
    assert_eq!(sorted(s.changed("log")), want, "the live lines");
}

// Two targets of one name in a session of another start: the later counts.
#[tokio::test]
async fn two_records_of_one_name_in_a_session_are_one_line() {
    let w = world();
    w.say(&[ready(ago(60000))]);
    let other = with(record("app9"), json!({"allow": ["other"]}));
    w.session("shop", &live(json!([record("app9"), other])));
    let s = opened(&w);
    wait_for("the sessions", || s.picture("target").len() == 3).await;
}

// A line of the state as the value that it says.
fn value_of(line: &Arc<str>) -> Value {
    js::parse_lossy(line).unwrap()
}

fn read(lines: Vec<Arc<str>>) -> Vec<Value> {
    lines.iter().map(value_of).collect()
}

fn kept(text: &str, call_id: Option<&str>, start: bool) -> Kept {
    Kept {
        line: text.into(),
        at: text.to_owned(),
        bytes: text.len(),
        project: "shop".to_owned(),
        call_id: call_id.map(str::to_owned),
        start,
        order: 0,
        seq: 0,
    }
}

fn lines_of_ring(ring: &Ring) -> Vec<&str> {
    ring.items.iter().map(|item| &*item.line).collect()
}

#[test]
fn a_ring_holds_the_bytes_of_its_limit_and_takes_away_the_start_of_the_call_named() {
    let options = Options {
        max_bytes: 4,
        ..Options::default()
    };
    let mut ring = Ring::default();
    ring.push(kept("aa", Some("c1"), true), &options);
    ring.push(kept("bb", Some("c2"), true), &options);
    assert_eq!(lines_of_ring(&ring), ["aa", "bb"]);
    assert!(ring.drop_start("shop", "c1").is_some());
    assert_eq!(lines_of_ring(&ring), ["bb"]);
}

#[test]
fn a_session_whose_record_has_no_pid_is_not_live() {
    let live = Options::default().live;
    assert!(!live(&json!({})));
    assert!(live(&json!({"pid": std::process::id()})));
}

#[test]
fn told_names_are_variables_and_since_is_a_date() {
    let items = json!([
        {"name": "1A", "source": "env"},
        {"name": "", "source": "env"},
        {"name": "_A", "source": "env", "since": "1-bad"},
        {"name": "a".repeat(128), "source": "env", "since": "2026-01"},
        {"name": "a".repeat(129), "source": "env"},
        {"name": "B", "source": "env", "since": "2026-01-02T00:00:00Z"},
    ]);
    assert_eq!(
        told_items(Some(&items), true),
        [
            json!({"name": "_A", "source": "env", "since": null}),
            json!({"name": "a".repeat(128), "source": "env", "since": null}),
            json!({"name": "B", "source": "env", "since": "2026-01-02T00:00:00Z"}),
        ]
    );
}

#[tokio::test]
async fn at_most_max_told_projects_keep_their_secrets_and_an_ended_one_loses_them() {
    let w = world();
    let state = State::new(w.env.clone(), kinds(), fast());
    for i in 0..=MAX_TOLD {
        state.told(&json!({"secrets": {"project": format!("p{i}"), "items": []}}));
    }
    assert_eq!(state.shared.lock().told.secrets.len(), MAX_TOLD);
    state.told(&json!({"project": "p1"}));
    state.told(&json!({"project": "p2"}));
    state.told(&json!({"ended": "p1"}));
    let inner = state.shared.lock();
    assert_eq!(inner.told.own, [Some("p2".to_owned())]);
    assert!(!inner.told.secrets.contains_key(&Some("p1".to_owned())));
    assert!(inner.told.secrets.contains_key(&Some("p2".to_owned())));
}

#[tokio::test]
async fn what_the_first_read_found_is_not_sent_again_and_close_ends_the_tasks() {
    let w = world();
    let started = with(call(json!({"callId": "c1"})), json!({"event": "call_start"}));
    w.say(&[ready(ago(5000)), started, call(json!({"callId": "c1"}))]);
    let s = opened(&w);
    settle(300).await;
    let changes = s.changes();
    assert!(of_type(&changes, "unlog").is_empty(), "{changes:?}");
    assert!(of_type(&changes, "counts").is_empty(), "{changes:?}");
    let tasks = s.state.shared.lock().run.as_ref().unwrap().tasks.clone();
    s.state.close();
    wait_for("the tasks to end", || {
        tasks.iter().all(tokio::task::AbortHandle::is_finished)
    })
    .await;
}

#[tokio::test]
async fn what_start_told_goes_out_without_waiting_for_a_tick() {
    let w = world();
    let options = Options {
        follow: Duration::from_secs(3600),
        session: Duration::from_secs(3600),
        ..fast()
    };
    let s = opened_with(&w, options, &[]);
    settle(100).await;
    s.state.told(&json!({"stopping": true}));
    wait_for("stopping", || {
        s.changes()
            .iter()
            .any(|line| line["t"] == "hello" && line["stopping"] == true)
    })
    .await;
}

#[tokio::test]
async fn older_lines_and_a_record_name_their_project_as_the_stream_does() {
    let w = world();
    let refused = refused(json!({"from": "192.0.2.7"}));
    w.say(&[ready(ago(5000)), refused, call(json!({}))]);
    let s = opened(&w);
    let stream = s.picture("log");
    assert_eq!(stream.len(), 3, "{stream:?}");
    let older = s.state.older("shop", stream[2]["at"].as_str().unwrap()).unwrap();
    assert_eq!(older.iter().collect::<Vec<_>>(), stream[..2].iter().collect::<Vec<_>>());
    let record = s.state.record("shop", stream[1]["at"].as_str().unwrap()).unwrap();
    assert_eq!(record["name"], stream[1]["name"]);
}

#[tokio::test]
async fn a_line_that_is_no_call_has_no_rule_test() {
    let w = world();
    let said = said("target_warn", "web1", "a warning", ago(100), "ssh");
    w.say(&[with(said, json!({"command": "uptime"}))]);
    let s = opened(&w);
    let mut at = Vec::new();
    crate::read::first_read(&w.log_of("shop"), 0.0, |_, place| {
        at.push(crate::read::place_text(place))
    })
    .unwrap();
    assert_eq!(s.state.test_line("shop", &at[0]), None);
}

// The options of `fast`, without the ticks after the first one.
fn followed_only() -> Options {
    Options {
        session: Duration::from_secs(3600),
        ..fast()
    }
}

#[tokio::test]
async fn a_followed_call_goes_out_at_once_and_takes_its_sent_started_line_away() {
    let w = world();
    w.say(&[ready(ago(5000))]);
    let s = opened_with(&w, followed_only(), &[]);
    settle(100).await;
    w.say(&[with(call(json!({"callId": "c1"})), json!({"event": "call_start"}))]);
    wait_for("the STARTED line", || {
        s.changed("log").iter().any(|line| line["status"] == "STARTED")
    })
    .await;
    settle(100).await;
    w.say(&[call(json!({"callId": "c1"}))]);
    wait_for("the line taken away", || !s.changed("unlog").is_empty()).await;
}

#[tokio::test]
async fn only_the_counts_that_a_call_changed_are_sent_and_once() {
    let w = world();
    w.say(&[ready(ago(5000)), call(json!({})), call(json!({"target": "db1"}))]);
    let s = opened(&w);
    w.say(&[call(json!({}))]);
    wait_for("counts", || !s.changed("counts").is_empty()).await;
    w.say(&[said("target_warn", "web1", "a warning", ago(10), "ssh")]);
    wait_for("the warning", || {
        s.changed("log").iter().any(|line| line["command"] == "a warning")
    })
    .await;
    settle(100).await;
    let names: Vec<Value> = s.changed("counts").iter().map(|line| line["name"].clone()).collect();
    assert_eq!(names, [json!("web1")]);
}

#[tokio::test]
async fn a_line_of_a_target_that_is_gone_leaves_the_picture() {
    let w = world();
    w.say(&[ready(ago(5000))]);
    w.session("shop", &live(json!([record("web1"), record("extra")])));
    let s = opened(&w);
    let extra = || s.picture("target").iter().any(|line| line["name"] == "extra");
    wait_for("the target of the session", extra).await;
    w.session("shop", &live(json!([record("web1")])));
    wait_for("its line to go", || !extra()).await;
}

// What the server calls when the first tab comes and the last one goes.
#[tokio::test]
async fn the_server_opens_and_closes_the_state_through_its_trait() {
    let w = world();
    let state = State::new(w.env.clone(), kinds(), fast());
    let page: &dyn crate::server::PageState = &state;
    page.open(Box::new(|_| {}));
    assert!(!page.picture().is_empty());
    assert_eq!(page.projects(), ["shop"]);
    assert_eq!(page.older("shop", "1:2:3"), None);
    assert_eq!(page.record("shop", "1:2:3"), None);
    page.close();
    assert!(page.picture().is_empty());
}

#[test]
fn a_call_that_ends_takes_the_started_line_of_its_own_project_only() {
    let mut ring = Ring::default();
    ring.push(kept("shop", Some("c1"), true), &Options::default());
    assert!(ring.drop_start("other", "c1").is_none());
    assert!(ring.drop_start("shop", "c1").is_some());
}

#[test]
fn at_most_max_told_items_of_one_line_are_taken() {
    let items: Vec<Value> = (0..=MAX_TOLD)
        .map(|i| json!({"name": format!("N{i}"), "source": "env"}))
        .collect();
    assert_eq!(told_items(Some(&items.into()), true).len(), MAX_TOLD);
}

// A line that was taken and not flushed yet goes to every tab with the next flush: it is in no picture before that, and
// a STARTED line that no tab has had needs no unlog.
#[tokio::test]
async fn a_line_that_was_not_sent_yet_is_in_no_picture_and_is_not_taken_away() {
    let w = world();
    w.say(&[ready(ago(5000))]);
    let state = State::new(w.env.clone(), kinds(), fast());
    state.open(Box::new(|_| {}));
    let shared = &state.shared;
    let mut inner = shared.lock();
    let run = inner.run.as_mut().unwrap();
    let entry = |value: Value| value.as_object().unwrap().clone();
    let place = |offset| Place { dev: 1, ino: 2, offset };
    let started = with(call(json!({"callId": "c1"})), json!({"event": "call_start"}));
    take(
        shared,
        &mut run.sent,
        &mut run.watched[0],
        &entry(started),
        place(0),
        &mut run.ring,
    );
    drop(inner);
    let logs = |state: &State| {
        read(state.picture())
            .into_iter()
            .filter(|line| line["t"] == "log" && line["status"] == "STARTED")
            .count()
    };
    // Nothing ran a flush: this test has its runtime's one thread to itself until it waits.
    assert_eq!(logs(&state), 0);
    let mut inner = shared.lock();
    let run = inner.run.as_mut().unwrap();
    take(
        shared,
        &mut run.sent,
        &mut run.watched[0],
        &entry(call(json!({"callId": "c1"}))),
        place(1),
        &mut run.ring,
    );
    assert!(run.sent.unlogs.is_empty(), "{:?}", run.sent.unlogs);
}

#[tokio::test]
async fn the_record_of_an_opening_line_holds_no_host() {
    let w = world();
    w.say(&[said("target_opening", "web1", "web1.example.com", ago(100), "ssh")]);
    let s = opened(&w);
    let at = s.picture("log")[0]["at"].as_str().unwrap().to_owned();
    let record = s.state.record("shop", &at).unwrap();
    assert!(!js::stringify(&record).contains("example.com"), "{record}");
}

#[tokio::test]
async fn an_on_change_that_panics_on_a_followed_line_leaves_the_following_alive() {
    let w = world();
    w.say(&[ready(ago(5000))]);
    let state = State::new(w.env.clone(), kinds(), followed_only());
    let heard = Arc::new(Mutex::new(Vec::new()));
    let kept = Arc::clone(&heard);
    state.open(Box::new(move |line| {
        let line = value_of(line);
        kept.lock().unwrap().push(line["command"].clone());
        assert!(line["command"] != "panic-here", "as a tab may");
    }));
    settle(100).await;
    let has = |command: &str| heard.lock().unwrap().iter().any(|one| one == command);
    w.say(&[call(json!({"command": "panic-here"}))]);
    wait_for("the first line", || has("panic-here")).await;
    w.say(&[call(json!({"command": "after-it"}))]);
    wait_for("the next line", || has("after-it")).await;
}

#[tokio::test]
async fn the_page_of_start_reads_own_targets_from_the_file_and_the_log_and_finds_their_kind_for_a_rule_test() {
    let shop = json!({"name": "shop-eu", "allow": ["orders list"], "env": {"T": {"fromEnv": "T_EU"}}});
    let w = world_of(&[(
        "default",
        json!({"kinds": {"shop": {"program": "shopctl"}}, "targets": {"shop": [shop]}}),
    )]);
    let own =
        |name: &str| json!({"kind": "shop", "name": name, "description": "", "allow": ["orders list"], "state": "up"});
    let session = |targets: Value| {
        json!({"version": 1, "pid": std::process::id(), "startedAt": ago(60000),
            "kinds": [{"name": "shop", "label": "shop"}], "targets": targets})
    };
    w.session("default", &session(json!([own("shop-eu")])));
    w.append(
        &w.log_of("default"),
        &[
            json!({"ts": ago(50), "event": "call", "tool": "shop_exec", "kind": "shop", "target": "shop-eu",
            "command": "orders list", "decision": "allowed"}),
        ],
    );
    let s = opened(&w);
    let line = s.latest("target", |line| line["kind"] == "shop");
    assert_eq!((&line["name"], &line["like"]), (&json!("shop-eu"), &json!("cmd")));
    let at = s.picture("log")[0]["at"].as_str().unwrap().to_owned();
    assert_eq!(
        s.state.test_line("default", &at),
        Some(json!({"kind": "shop", "name": "shop-eu", "input": "orders list",
            "logged": {"decision": "allowed", "ruleAt": null, "rulesVersion": null}}))
    );
    let of = |name: &str| s.state.kind_of_label("default", "shop", name);
    assert_eq!(of("shop-eu").as_deref(), Some("shop"));
    // A target that only the session has is found too.
    w.session("default", &session(json!([own("shop-eu"), own("shop-us")])));
    wait_for("the target of the session", || of("shop-us").is_some()).await;
    assert_eq!(of("x"), None);
    assert_eq!(s.state.kind_of_label("shop", "shop", "shop-eu"), None);
    s.state.close();
    assert_eq!(of("shop-eu"), None);
}
