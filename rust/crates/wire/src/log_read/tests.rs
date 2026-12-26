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

const HOST: &str = "bastion1.example.com";

fn shown(message: &str) -> String {
    let out = bare(&object(json!({"event": "target_warn", "message": message})));
    out["message"].as_str().unwrap().to_owned()
}

// The cases of test/start-screen-history.test.js on `bare`.
#[test]
fn a_server_that_a_line_names_is_left_out() {
    let cases = [
        (
            format!("the shared connection to {HOST} is gone: the target stays down until ksproxy start is run again"),
            "the shared connection of its tunnel is gone: the target stays down until ksproxy start is run again",
        ),
        (
            format!("the route failed: the shared connection to deploy@{HOST} does not answer"),
            "the route failed: the shared connection of its tunnel does not answer",
        ),
        (
            format!("the first server {HOST} failed: no answer"),
            "its first server failed: no answer",
        ),
        (
            format!(
                "the shared connections to {HOST} and web1 would use the same socket; write one of them in another form"
            ),
            "the shared connections of two tunnels would use the same socket; write one of them in another form",
        ),
        (
            format!("url: plain http: anyone on the way to {HOST} can read them; use https"),
            "url: plain http: anyone on the way to the server can read them; use https",
        ),
        (
            format!("the browser login: anyone on the way to {HOST} and web1.example.com can read them"),
            "the browser login: anyone on the way to the server can read them",
        ),
        (
            format!("the certificate was checked against the CA in \"caFile\" and the host name {HOST}; check it"),
            "the certificate was checked against the CA in \"caFile\" and the host name of the server; check it",
        ),
        ("the host name was not found".into(), "the host name was not found"),
    ];
    for (text, want) in cases {
        for event in ["target_down", "call"] {
            let entry = json!({"event": event, "short": text, "message": text, "reason": text, "command": text});
            let expected = json!({"event": event, "short": want, "message": want, "reason": want, "command": text});
            // As text: the order of the keys counts too.
            assert_eq!(js::stringify(&bare(&object(entry)).into()), js::stringify(&expected));
        }
    }
    let odd = object(json!({"event": "call", "reason": {"toString": 1}, "short": 7, "message": null}));
    assert_eq!(bare(&odd), odd);
    let opening =
        object(json!({"event": "target_opening", "message": 7, "reason": format!("the first server {HOST}")}));
    assert_eq!(
        Value::from(bare(&opening)),
        json!({"event": "target_opening", "reason": "its first server"})
    );
}

#[test]
fn a_server_that_a_cut_text_names_is_left_out() {
    let (a, b) = (&HOST[..7], &HOST[..12]);
    let cases = [
        (
            format!("url: plain http: anyone on the way to {a}…"),
            "url: plain http: anyone on the way to the server…",
        ),
        (
            format!("url: plain http: anyone on the way to {HOST} can rea…"),
            "url: plain http: anyone on the way to the server can rea…",
        ),
        (format!("and the host name {b}…"), "and the host name of the server…"),
        (
            format!("the shared connection to {a}…"),
            "the shared connection of its tunnel…",
        ),
        (
            format!("the route failed: the shared connection to {HOST} does not an…"),
            "the route failed: the shared connection of its tunnel does not an…",
        ),
        (format!("the first server {a}…"), "its first server…"),
        (
            format!("the shared connections to {HOST} and web…"),
            "the shared connections of two tunnels…",
        ),
    ];
    for (text, want) in cases {
        assert_eq!(shown(&text), want);
    }
    for same in [
        "anyone on the way to the login server can read them",
        "anyone on the way to the server can read them",
        "the shared connection to …",
        "the first server ",
    ] {
        assert_eq!(shown(same), same);
    }
}

// What the look-aheads and the bounds of the regexes of Node do at their edges.
#[test]
fn the_edges_of_a_named_server() {
    let long = |n| "a".repeat(n);
    let way = "anyone on the way to ";
    let same = [
        format!("{way}web1 cannot, can_ and can1"),
        format!("{way}web1\ncan … can"),
        format!("{way}{} can", long(301)),
        format!("{way}the server-2 can"),
        format!("{way} can"),
        format!("{way}…"),
        format!("the host name {};", long(301)),
        // The limit ends inside the pair, so no `;` follows what it took.
        format!("the host name {}\u{1f600};", long(299)),
        "the host name of the server-2;".into(),
        "the host name web1 x;".into(),
    ];
    for text in same {
        assert_eq!(shown(&text), text);
    }
    let changed = [
        (format!("{way}the servers can"), format!("{way}the server can")),
        (format!("{way}…… can"), format!("{way}the server… can")),
        (format!("{way}  can"), format!("{way}the server can")),
        (format!("{way}web1 cannot can"), format!("{way}the server can")),
        (format!("{way}{} can", long(300)), format!("{way}the server can")),
        (format!("{way}\n{way}web1 can"), format!("{way}\n{way}the server can")),
        (format!("the first server {}", long(301)), "its first servera".into()),
        (
            "the first server web1\u{feff}x".into(),
            "its first server\u{feff}x".into(),
        ),
        (
            "the shared connections to web1 and …".into(),
            "the shared connections of two tunnels and …".into(),
        ),
        // The limit counts UTF-16 units, and may cut a pair: Node leaves the half, which is U+FFFD here.
        (
            format!("the first server {}\u{1f600}b", long(299)),
            "its first server\u{fffd}b".into(),
        ),
        (
            format!("the first server {}\u{1f600}b", long(298)),
            "its first serverb".into(),
        ),
        (
            format!("the shared connections to {}\u{1f600} and x", long(299)),
            "the shared connections of two tunnels\u{fffd} and x".into(),
        ),
        // One regex after the other: what the first one leaves is read by the next.
        (
            "the first server the first server web1".into(),
            "its first server first server web1".into(),
        ),
    ];
    for (text, want) in changed {
        assert_eq!(shown(&text), want, "{text}");
    }
}

#[test]
fn a_long_line_of_near_matches_takes_no_long_time() {
    let words = [
        "anyone on the way to ",
        "anyone on the way to the server",
        "anyone on the way to x can",
        " can",
        "the host name ",
        "the host name x",
        "the shared connection to ",
        "the shared connections to x and ",
        "the first server ",
        "the ",
    ];
    for words in words {
        let message = words.repeat((1 << 20) / words.len());
        let from = std::time::Instant::now();
        shown(&message);
        let took = from.elapsed();
        println!("{took:?}: {words}");
        // Milliseconds in a release build. The limit is wide for a busy machine: without the bounds it takes hours.
        assert!(took.as_secs() < 5, "{words}: {took:?}");
    }
}

fn last(env: &Env, count: usize) -> Vec<String> {
    let rows = last_rows(env, count, |entry| !event_is(entry, "mystery"));
    let word = |entry: &Object| entry["command"].as_str().unwrap().to_owned();
    rows.iter().map(word).collect()
}

#[test]
fn the_last_rows_come_from_the_newest_files() {
    let (_dir, env, logs) = world();
    assert!(last(&env, 500).is_empty());
    let many = |from: usize, count: usize| -> Vec<Value> {
        (from..from + count)
            .map(|n| json!({"event": "call", "command": format!("n{n}")}))
            .collect()
    };
    put(&logs, "audit-20261220-100000.log", &many(0, 10));
    put(&logs, "audit-20261221-100000.log", &many(10, 300));
    put(&logs, "audit-old.log", &many(900, 9));
    let expected = |from: usize, to: usize| -> Vec<String> { (from..to).map(|n| format!("n{n}")).collect() };
    // There need be no current file.
    assert_eq!(last(&env, 500), expected(0, 310));
    put(&logs, "audit.log", &many(310, 300));
    assert_eq!(last(&env, 500), expected(110, 610));
    assert_eq!(last(&env, 300), expected(310, 610));
    assert_eq!(last(&env, 1), ["n609"]);
    assert!(last(&env, 0).is_empty());
}

#[test]
fn the_last_rows_have_no_start_of_a_call_that_ended() {
    let (_dir, env, logs) = world();
    let start = |id: Value| json!({"event": "call_start", "command": format!("start {id}"), "callId": id});
    let end = |id: Value| json!({"event": "call", "command": format!("end {id}"), "callId": id});
    put(
        &logs,
        "audit-20261221-100000.log",
        &[start("a".into()), start("b".into()), start(7.into())],
    );
    let hidden = json!({"event": "mystery", "callId": "b"});
    put(
        &logs,
        "audit.log",
        &[
            end("a".into()),
            hidden,
            end(7.into()),
            end("c".into()),
            start("c".into()),
        ],
    );
    let all = [
        "start \"b\"",
        "start 7",
        "end \"a\"",
        "end 7",
        "end \"c\"",
        "start \"c\"",
    ];
    assert_eq!(last(&env, 9), all);
    // A row that `shows` does not take is not counted, and the end of a call that it does not take still counts.
    let starts = last_rows(&env, 2, |entry| event_is(entry, "call_start"));
    assert_eq!(
        starts.iter().map(|entry| &entry["callId"]).collect::<Vec<_>>(),
        [&json!(7), &json!("c")]
    );
}

#[test]
fn no_row_is_asked_for_past_the_count() {
    let (_dir, env, logs) = world();
    put(&logs, "audit-20261221-100000.log", &[call(1)]);
    put(&logs, "audit.log", &[call(2), call(3), call(4)]);
    let mut asked = 0;
    let rows = last_rows(&env, 2, |_| {
        asked += 1;
        true
    });
    assert_eq!((rows.len(), asked), (2, 2));
}

// The entries read from the end are those of the whole file, wherever the parts that are read at once meet.
#[test]
fn the_entries_from_the_end_are_those_of_the_whole_file() {
    let (_dir, _env, logs) = world();
    let file = format!("{logs}/audit.log");
    let same = |what: &str| {
        let mut whole: Vec<Object> = read_audit_entries(&file).into_iter().map(|(entry, _)| entry).collect();
        whole.reverse();
        let from_end: Vec<Object> = backwards::entries(&file).collect();
        assert!(from_end == whole, "{what}: {} of {}", from_end.len(), whole.len());
        whole.len()
    };
    assert_eq!(same("no file"), 0);
    let step = 128 * 1024;
    let line = "{\"command\":\"caf\u{e9} \u{1f600} \\ud83d\\ude00 \\ud800 \\uDC00x\"}\n";
    // Each border between two parts falls on each byte of a line, those of a sign and the line break too.
    for extra in 0..=line.len() {
        fs::write(&file, line.repeat(2 * step / line.len() + 2) + &" ".repeat(extra)).unwrap();
        assert!(same(&format!("{extra} more")) > 2 * step / line.len());
    }
    let long = |n: usize| format!("{{\"n\":{n},\"command\":\"{}\"}}", "\u{4e2d}".repeat(n / 3));
    let mut odd = Vec::new();
    for n in [1, step - 1, step, step + 1, 3 * step, 10 * step, 5] {
        odd.extend_from_slice(long(n).as_bytes());
        odd.extend_from_slice(b"\n\n{\"a\":\"\xe4\xb8\n{\"b\":\"\xff\xf0\x9f\"}\r\n[1]\n");
    }
    fs::write(&file, &odd).unwrap();
    assert_eq!(same("long lines"), 14);
    // Cut at both ends, so that it begins and ends inside a line.
    for cut in [1, 7, 40, step / 2, step] {
        fs::write(&file, &odd[cut..odd.len() - cut.min(30)]).unwrap();
        same(&format!("cut at {cut}"));
    }
    for text in ["", "\n", "{}", "{}\n", "\n{}", "\u{feff}{}"] {
        fs::write(&file, text).unwrap();
        same(text);
    }
    fs::remove_file(&file).unwrap();
    fs::create_dir(&file).unwrap();
    assert_eq!(same("a folder"), 0);
    assert_eq!(backwards::entries("/dev/null").count(), 0);
}
