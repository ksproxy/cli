use super::*;
use crate::log_format::{Format, MAX_NAME, PrinterOptions};
use crate::testing::Dir;
use ksp_base::{answers, stand_ins};
use serde_json::json;
use std::fs;

fn object(value: Value) -> Object {
    value.as_object().cloned().unwrap_or_default()
}

fn printer() -> LogPrinter {
    LogPrinter::new(
        &stand_ins::kinds(),
        PrinterOptions {
            format: Format::Default,
            project: None,
            several: false,
            verbose: true,
            max_name: MAX_NAME,
            rule_text: None,
        },
    )
}

// The logs of a state folder.
fn world() -> (Dir, Env, String) {
    let dir = Dir::new("read");
    let logs = dir.path("st/logs");
    fs::create_dir_all(&logs).unwrap();
    let env = dir.env();
    (dir, env, logs)
}

fn put(logs: &str, name: &str, entries: &[Value]) -> String {
    let file = format!("{logs}/{name}");
    let text: String = entries.iter().map(|entry| js::stringify(entry) + "\n").collect();
    fs::write(&file, text).unwrap();
    file
}

fn call(n: usize) -> Value {
    json!({
        "ts": format!("2026-11-20T12:00:{n:02}.000Z"), "event": "call", "tool": "ssh_exec", "kind": "ssh",
        "target": "web1", "command": format!("cmd-{n}"), "decision": "allowed", "rule": "x", "exitCode": 0,
    })
}

fn with(mut entry: Value, key: &str, value: impl Into<Value>) -> Value {
    entry[key] = value.into();
    entry
}

fn commands(rows: &[(Object, String)]) -> Vec<String> {
    let word = |entry: &Object| {
        ["command", "event"]
            .iter()
            .find_map(|key| entry.get(*key)?.as_str().map(str::to_owned))
    };
    rows.iter().map(|(entry, _)| word(entry).unwrap()).collect()
}

#[test]
fn the_recorded_answers() {
    answers::check("log-read", "bare", |a| {
        Ok(bare(a[0].as_object().ok_or("no entry")?).into())
    });
    let shown = |one: &Selected| json!({"kind": one.kind, "name": one.name});
    answers::check("log-read", "selectionOf", |a| {
        let selection = selection_of(&stand_ins::kinds(), a[0].as_object().ok_or("no session")?);
        Ok(selection.map_or(Value::Null, |list| list.iter().map(shown).collect()))
    });
    answers::check("log-read", "lineSubjects", |a| {
        let subjects = line_subjects(&stand_ins::kinds(), a[0].as_object().ok_or("no session")?).ok_or("threw")?;
        let one = |subject: &Subject| match subject {
            Subject::Target(target) => json!({"target": target}),
            Subject::Skipped(entry) => json!({"skipped": shown(entry)}),
        };
        Ok(subjects.iter().map(one).collect())
    });
}

#[test]
fn a_call_has_the_event_call_or_none() {
    let is = |entry: Value| is_call(&object(entry));
    assert!(is(json!({})) && is(json!({"event": "call"})));
    assert!(!is(json!({"event": null})) && !is(json!({"event": "call_start"})) && !is(json!({"event": ["call"]})));
}

#[test]
fn the_rows_of_a_file() {
    let (_dir, _env, logs) = world();
    let denied = |n| with(call(n), "decision", "refused");
    let file = put(
        &logs,
        "audit.log",
        &[
            denied(1),
            with(call(2), "from", "192.0.2.7"),
            json!({"ts": "x", "event": "list"}),
            json!({"event": "mystery"}),
            with(denied(3), "from", "192.0.2.7"),
            with(json!({"event": "list"}), "decision", "refused"),
        ],
    );
    let rows = |options| commands(&log_rows(&file, options, &printer(), &mut HashSet::new()));
    let all = RowOptions::default();
    assert_eq!(rows(all), ["cmd-1", "cmd-2", "list", "cmd-3", "list"]);
    assert_eq!(rows(RowOptions { denied: true, ..all }), ["cmd-1", "cmd-3"]);
    assert_eq!(
        rows(RowOptions {
            from: Some("192.0.2.7"),
            ..all
        }),
        ["cmd-2", "cmd-3"]
    );
    assert_eq!(
        rows(RowOptions {
            from: Some("192.0.2.7"),
            denied: true,
            json: true
        }),
        ["cmd-3"]
    );
    assert_eq!(
        rows(RowOptions { json: true, ..all }),
        ["cmd-1", "cmd-2", "list", "mystery", "cmd-3", "list"]
    );
    assert!(log_rows("/nowhere/x", all, &printer(), &mut HashSet::new()).is_empty());
}

#[test]
fn the_start_of_a_call_is_shown_until_its_end_was_read() {
    let (_dir, _env, logs) = world();
    let start =
        |id: &str| json!({"event": "call_start", "kind": "ssh", "command": format!("start-{id}"), "callId": id});
    let newer = put(
        &logs,
        "audit.log",
        &[
            with(call(1), "callId", "a"),
            start("b"),
            start("c"),
            with(call(2), "callId", "c"),
        ],
    );
    let older = put(
        &logs,
        "audit-20261120-100000.log",
        &[start("a"), start("d"), with(start("e"), "callId", 7)],
    );
    let mut ended = HashSet::new();
    let mut read = |file: &str, json| {
        let options = RowOptions {
            json,
            ..RowOptions::default()
        };
        commands(&log_rows(file, options, &printer(), &mut ended))
    };
    assert_eq!(read(&newer, false), ["cmd-1", "start-b", "cmd-2"]);
    assert_eq!(read(&older, false), ["start-d", "start-e"]);
    assert_eq!(read(&older, true), ["start-a", "start-d", "start-e"]);
    assert_eq!(ended, HashSet::from(["a".to_owned(), "c".to_owned()]));
}

#[test]
fn the_calls_of_the_session_are_counted_across_a_rotation() {
    let (_dir, env, logs) = world();
    assert_eq!(last_call_summary(&env), Ok(None));
    put(&logs, "audit-20261120-090000.log", &[call(1)]);
    let start = json!({"ts": "2026-11-20T12:00:02.500Z", "event": "session_start"});
    put(&logs, "audit-20261120-100000.log", &[call(2), start.clone(), call(3)]);
    put(&logs, "audit-20261120-110000.log", &[call(4)]);
    put(
        &logs,
        "audit.log",
        &[
            call(5),
            json!({"event": "list"}),
            call(6),
            json!({"event": "session_end"}),
        ],
    );
    let entries = session_entries(&env).unwrap();
    // The oldest file is not read: the one after it holds the start.
    assert_eq!(entries.len(), 8);
    assert_eq!(entries[0]["command"], "cmd-2");
    let at = clock(Some(&"2026-11-20T12:00:06.000Z".into()));
    let summary = format!("  last call {at} \u{b7} 4 calls this session");
    assert_eq!(last_call_summary(&env), Ok(Some(summary)));
    // The last start counts, and a call without a time has dashes.
    put(&logs, "audit.log", &[call(5), start.clone(), json!({"command": "x"})]);
    let summary = "  last call --:--:-- \u{b7} 1 calls this session".to_owned();
    assert_eq!(last_call_summary(&env), Ok(Some(summary)));
    put(&logs, "audit.log", &[call(5), start]);
    assert_eq!(last_call_summary(&env), Ok(None));
}

#[test]
fn a_file_that_is_not_needed_is_not_read() {
    let (_dir, env, logs) = world();
    put(&logs, "audit-20261120-100000.log", &[call(1)]);
    put(
        &logs,
        "audit-20261120-110000.log",
        &[json!({"event": "session_start"}), call(2)],
    );
    put(&logs, "audit-old.log", &[call(3)]);
    let names: Vec<Value> = session_entries(&env).unwrap().into_iter().map(Into::into).collect();
    assert_eq!(names, [json!({"event": "session_start"}), call(2)]);
}

fn subjects(session: Value) -> Option<Vec<String>> {
    let session = object(session);
    let subjects = line_subjects(&stand_ins::kinds(), &session)?;
    let one = |subject: &Subject| match subject {
        Subject::Target(target) => js::stringify(target),
        Subject::Skipped(entry) => format!("skipped {}:{}", entry.kind, entry.name),
    };
    Some(subjects.iter().map(one).collect())
}

// The cases of test/reconnect-agent.test.js on the lines of status.
#[test]
fn the_lines_are_in_the_order_of_the_selection() {
    let (tools, web, more) = (
        json!({"kind": "local", "name": "tools"}),
        json!({"kind": "ssh", "name": "web1"}),
        json!({"kind": "ssh", "name": "web1", "n": 2}),
    );
    let targets = json!([web, tools, more]);
    let text = |value: &Value| js::stringify(value);
    let flare = json!({"kind": "mcp", "name": "cloudflare"});
    let got = subjects(json!({"targets": targets, "selected": [flare, tools, flare, tools]}));
    let expected = ["skipped mcp:cloudflare".into(), text(&tools), text(&web), text(&more)];
    assert_eq!(got.unwrap(), expected);
    let plain = [text(&web), text(&tools), text(&more)];
    let bad = [
        json!(null),
        json!({}),
        json!("x"),
        json!([null]),
        json!([tools, {"kind": "nope", "name": "a"}]),
        json!([tools, {"kind": "ssh", "name": "Web 1"}]),
        json!([tools, {"kind": "ssh"}]),
        json!([tools, {"kind": ["ssh"], "name": "web1"}]),
    ];
    for selected in bad {
        let got = subjects(json!({"targets": targets, "selected": selected}));
        assert_eq!(got.unwrap(), plain, "{selected}");
    }
    assert_eq!(subjects(json!({"targets": targets})).unwrap(), plain);
}

#[test]
fn a_session_that_node_cannot_read_has_no_lines() {
    let selected = json!([{"kind": "ssh", "name": "web1"}]);
    for targets in [
        json!(null),
        json!({}),
        json!("x"),
        json!([null]),
        json!([{"kind": {"toString": 1}}]),
    ] {
        assert_eq!(
            subjects(json!({"targets": targets, "selected": selected})),
            None,
            "{targets}"
        );
    }
    assert_eq!(subjects(json!({"selected": selected})), None);
    assert_eq!(subjects(json!({"targets": [null]})).unwrap(), ["null"]);
    // A list with one text is that text in JavaScript.
    let odd = subjects(json!({"targets": [{"kind": ["ssh"], "name": "web1"}, 7], "selected": selected}));
    assert_eq!(odd.unwrap(), [r#"{"kind":["ssh"],"name":"web1"}"#, "7"]);
}

// test/own-log.test.js, and entries of `kinds` that a changed file can hold.
#[test]
fn the_selection_knows_the_own_kinds_that_the_session_names() {
    let selected = json!([{"kind": "ssh", "name": "web1"}, {"kind": "shop", "name": "shop-eu"}]);
    let known = |kinds: Value| {
        let session = object(json!({"selected": selected, "targets": [], "kinds": kinds}));
        selection_of(&stand_ins::kinds(), &session).map(|list| list.len())
    };
    assert_eq!(known(json!([{"name": "shop", "label": "shop"}])), Some(2));
    assert_eq!(known(json!([null, 7, {"name": 7}, {"name": "shop"}])), Some(2));
    for kinds in [
        json!("shop"),
        json!({"shop": {}}),
        json!([]),
        json!([{"name": "store"}]),
        json!([{"name": "shop", "label": "ssh"}]),
        json!([{"name": "shop", "description": 1}]),
    ] {
        assert_eq!(known(kinds.clone()), None, "{kinds}");
    }
    // The file says which own kinds there are, not the caller.
    let given = ksp_base::own::kinds_of_session(&stand_ins::kinds(), &json!({"kinds": [{"name": "shop"}]}));
    let session = object(json!({"selected": selected, "targets": []}));
    assert_eq!(selection_of(&given, &session), None);
}
