use super::*;
use crate::testing::Dir;
use crate::token::{new_token, revoke_token, token_path};
use ksp_base::{answers, js, session, time};
use serde_json::json;
use std::fs;

const CALL: &str = "2026-11-24T09:05:07.000Z";

fn world() -> (Dir, Env, String) {
    let dir = Dir::new("status");
    fs::create_dir_all(dir.path("st/listen")).unwrap();
    let (env, file) = (dir.env(), dir.path("st/listen/listen.json"));
    (dir, env, file)
}

fn with(mut value: Value, changes: Value) -> Value {
    for (key, change) in changes.as_object().unwrap() {
        value[key] = change.clone();
    }
    value
}

fn client(changes: Value) -> Value {
    let client = json!({
        "from": "192.0.2.31", "client": "claude-code 2.1", "firstSeen": CALL, "lastCall": CALL, "calls": 3,
        "projects": ["shop", "default"], "open": 1, "wrong": 0,
    });
    with(client, changes)
}

fn quiet(changes: Value) -> Value {
    let quiet = json!({
        "from": "192.0.2.50", "client": "unknown", "open": 0, "lastCall": null, "firstSeen": null, "calls": 0,
        "projects": [], "wrong": 2,
    });
    with(client(quiet), changes)
}

fn record(changes: Value) -> Value {
    let record = json!({
        "version": 1, "pid": std::process::id(), "addresses": ["192.0.2.20:7777", "127.0.0.1:7777"], "tls": false,
        "clients": [client(json!({})), quiet(json!({}))],
    });
    with(record, changes)
}

fn write(file: &str, value: &Value) {
    fs::write(file, js::stringify(value)).unwrap();
}

fn lines(env: &Env) -> Vec<String> {
    listener_lines(env, time::now_ms())
}

fn ms(text: &str) -> i64 {
    time::date_ms(&text.into()).unwrap()
}

#[test]
fn the_recorded_answers() {
    let env = |value: &Value| -> Env {
        let vars = value.as_object().unwrap().iter();
        vars.filter_map(|(key, value)| Some((key.clone(), value.as_str()?.to_owned())))
            .collect()
    };
    answers::check("listen-status", "listenerLines", |a| Ok(lines(&env(&a[0])).into()));
    answers::check("listen-status", "readListener", |a| {
        Ok(read_listener(&env(&a[0]), session::is_live).map_or(Value::Null, Into::into))
    });
}

#[test]
fn the_listener_the_token_and_each_client() {
    let (_dir, env, file) = world();
    new_token(&env, ms("2026-11-01T10:00:00.000Z")).unwrap();
    write(&file, &record(json!({})));
    let at = time::local(ms(CALL));
    let at = format!(
        "{}-{:02}-{:02} {:02}:{:02}:{:02}",
        at.year, at.month, at.day, at.hour, at.minute, at.second
    );
    let expected = [
        "listening on 192.0.2.20:7777, 127.0.0.1:7777 (http)".to_owned(),
        "token from 2026-11-01, expires 2027-11-01".into(),
        format!("  192.0.2.31  claude-code 2.1  connected  last call {at}  3 calls  projects shop, default"),
        "  192.0.2.50  unknown  not connected  last call never  0 calls".into(),
        "  refused 2 wrong tokens from 192.0.2.50".into(),
    ];
    assert_eq!(listener_lines(&env, ms(CALL)), expected);
    let refused = json!([
        quiet(json!({"wrong": 1})),
        quiet(json!({"wrong": 12, "from": "192.0.2.51"}))
    ]);
    write(&file, &record(json!({"tls": true, "clients": refused})));
    let got = lines(&env);
    assert_eq!(got[0], "listening on 192.0.2.20:7777, 127.0.0.1:7777 (https)");
    let expected = [
        "  refused 1 wrong token from 192.0.2.50",
        "  refused 12 wrong tokens from 192.0.2.51",
    ];
    assert_eq!(got[4..], expected);
}

#[test]
fn each_state_of_the_token() {
    let (_dir, env, file) = world();
    write(&file, &record(json!({"clients": []})));
    let token = || lines(&env)[1].clone();
    assert_eq!(token(), "no token");
    new_token(&env, ms("2020-01-01T00:00:00.000Z")).unwrap();
    assert_eq!(token(), "token expired");
    new_token(&env, time::now_ms()).unwrap();
    revoke_token(&env, time::now_ms()).unwrap();
    assert_eq!(token(), "token revoked");
    fs::write(token_path(&env).unwrap(), "not json").unwrap();
    assert_eq!(token(), "token file cannot be read");
}

#[test]
fn a_dead_listener_and_a_wrong_shape_give_nothing() {
    let (_dir, env, file) = world();
    let bad = [
        record(json!({"processStartedAt": 0})),
        json!([]),
        record(json!({"version": 2})),
        record(json!({"pid": "x"})),
        record(json!({"pid": null})),
        record(json!({"addresses": []})),
        record(json!({"addresses": [1]})),
        record(json!({"addresses": "x"})),
        record(json!({"tls": "yes"})),
        record(json!({"clients": {}})),
        record(json!({"clients": [null]})),
        record(json!({"clients": [client(json!({"calls": -1}))]})),
        record(json!({"clients": [client(json!({"open": 1.5}))]})),
        record(json!({"clients": [client(json!({"wrong": null}))]})),
        record(json!({"clients": [client(json!({"lastCall": "yesterday"}))]})),
        record(json!({"clients": [client(json!({"firstSeen": 7}))]})),
        record(json!({"clients": [client(json!({"projects": [3]}))]})),
        record(json!({"clients": [client(json!({"from": 4}))]})),
        record(json!({"clients": [client(json!({"client": null}))]})),
    ];
    for value in &bad {
        write(&file, value);
        assert_eq!(read_listener(&env, session::is_live), None, "{value}");
        assert!(lines(&env).is_empty());
    }
    fs::write(&file, "this is not JSON").unwrap();
    assert!(lines(&env).is_empty());
    let started = session::process_start_time(std::process::id() as i32);
    write(&file, &record(json!({"processStartedAt": started})));
    assert_eq!(lines(&env).len(), 5);
    fs::remove_file(&file).unwrap();
    assert!(lines(&env).is_empty());
    fs::create_dir(&file).unwrap();
    assert!(lines(&env).is_empty());
}

#[test]
fn every_text_is_cleaned() {
    let (_dir, env, file) = world();
    let bad = client(json!({"from": "a\u{1b}b", "client": "c\u{7}", "projects": ["p\nq"], "wrong": 1}));
    write(
        &file,
        &record(json!({"addresses": ["\u{1b}[31m192.0.2.1:1"], "clients": [bad]})),
    );
    let text = lines(&env).join("|");
    assert!(!text.chars().any(char::is_control));
    for shown in [
        "\\u001b[31m192.0.2.1:1",
        "a\\u001bb  c\\u0007",
        "p\\u000aq",
        "token from a\\u001bb",
    ] {
        assert!(text.contains(shown), "{text}");
    }
}

#[test]
fn live_gets_the_pid_and_the_start_time() {
    let (_dir, env, file) = world();
    write(&file, &record(json!({"processStartedAt": 12345})));
    let mut asked = None;
    let got = read_listener(&env, |one| {
        asked = Some(one.clone());
        false
    });
    assert_eq!(got, None);
    assert_eq!(
        asked,
        Some(json!({"pid": std::process::id(), "processStartedAt": 12345}))
    );
    write(&file, &record(json!({})));
    let got = read_listener(&env, |one| *one == json!({"pid": std::process::id()}));
    assert_eq!(js::stringify(&got.unwrap().into()), js::stringify(&record(json!({}))));
}

#[test]
fn a_pipe_in_the_place_of_the_file_is_not_waited_for() {
    let (_dir, env, file) = world();
    let path = std::ffi::CString::new(file).unwrap();
    // SAFETY: the path is a C string that lives until the call returns.
    assert_eq!(unsafe { libc::mkfifo(path.as_ptr(), 0o600) }, 0);
    let (send, ended) = std::sync::mpsc::channel();
    std::thread::spawn(move || send.send(read_listener(&env, |_| true)));
    let got = ended
        .recv_timeout(std::time::Duration::from_secs(30))
        .expect("it waits at the pipe");
    assert_eq!(got, None);
}

// test/listen-status.test.js, "status says what expose serves of each project, cleaned; counts of another shape are
// left out"
#[test]
fn status_says_what_expose_serves_of_each_project() {
    let (_dir, env, file) = world();
    let counts = json!([{"project": "default", "targets": "2 of 6 targets: local/work, ssh/dev"}, {"project": "sta\u{1b}ging", "targets": "all 3 targets"}]);
    write(&file, &record(json!({"clients": [], "counts": counts})));
    assert_eq!(
        lines(&env)[2..],
        [
            "exposed default: 2 of 6 targets: local/work, ssh/dev",
            "exposed sta\\u001bging: all 3 targets",
        ]
    );
    for bad in [
        json!(5),
        json!([null]),
        json!([{"project": "a"}]),
        json!([{"targets": "x"}]),
        // One bad row, and no row is shown.
        json!([{"project": "a", "targets": "x"}, null]),
    ] {
        write(&file, &record(json!({"clients": [], "counts": bad.clone()})));
        assert_eq!(lines(&env).len(), 2, "{}", js::stringify(&bad));
    }
}

// src/tools.js, withListenerKey: the key file of a listener that runs, by signal 0 alone.
#[test]
fn the_key_file_of_a_listener_that_runs() {
    let (_dir, env, file) = world();
    assert_eq!(key_file(&env), None);
    write(
        &file,
        &record(json!({"keyFile": "/made-up/key.pem", "processStartedAt": 1})),
    );
    assert_eq!(key_file(&env), Some("/made-up/key.pem".to_owned()));
    for none in [json!(null), json!(5), json!(["/x"])] {
        write(&file, &record(json!({"keyFile": none})));
        assert_eq!(key_file(&env), None);
    }
    write(
        &file,
        &record(json!({"keyFile": "/made-up/key.pem", "pid": 2_147_483_000})),
    );
    assert_eq!(key_file(&env), None, "a listener that is gone");
}
