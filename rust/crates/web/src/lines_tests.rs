// test/web-state-parts.test.js (the lines) and the recorded answers of src/web/lines.js.
use super::*;
use ksp_base::answers::{self, is_undefined};
use ksp_base::js;
use serde_json::{Value, json};

// What is undefined in a recorded call is left out.
fn plain(value: &Value) -> Value {
    match value {
        Value::Array(items) => items.iter().map(plain).collect(),
        Value::Object(object) => Value::Object(
            object
                .iter()
                .filter(|(_, one)| !is_undefined(one))
                .map(|(k, v)| (k.clone(), plain(v)))
                .collect(),
        ),
        other => other.clone(),
    }
}

type Port = fn(&Value) -> Value;

#[test]
fn answers_as_node() {
    let ports: [(&str, Port); 12] = [
        ("countsLine", counts_line),
        ("forwardLine", forward_line),
        ("helloLine", hello_line),
        ("listenerLine", listener_line),
        ("logLine", log_line),
        ("pathsLine", paths_line),
        ("projectLine", project_line),
        ("projectsLine", projects_line),
        ("recordLine", record_line),
        ("rememberedLine", remembered_line),
        ("secretsLine", secrets_line),
        ("targetLine", target_line),
    ];
    for (name, port) in ports {
        answers::check("web.lines", name, |a| Ok(port(&plain(&a[0]))));
    }
}

fn cells(command: &str) -> Value {
    json!({"time": "14:00:00", "date": "2026-12-15", "kind": "ssh", "name": "web1", "target": "web1", "status": "ok", "duration": "0.1s", "command": command})
}

fn log(command: &str) -> Value {
    log_line(&json!({"project": "p", "at": "1:1:1", "ms": 1, "cells": cells(command)}))
}

fn record(command: &str) -> Value {
    record_line(&json!({"project": "p", "at": "1:1:1", "cells": cells(command), "entry": {}}))
}

#[test]
fn the_command_of_a_log_line_is_whole_up_to_3500_characters() {
    assert_eq!(CELL_MAX, 3500);
    let x = |n: usize| "x".repeat(n);
    for command in [String::new(), "uptime".into(), x(300), x(301), x(CELL_MAX)] {
        let line = log(&command);
        assert_eq!(
            (line["command"].as_str().unwrap(), &line["cut"]),
            (command.as_str(), &json!(false))
        );
    }
    let over = log(&x(CELL_MAX + 1));
    assert_eq!(over["command"], format!("{}…", x(CELL_MAX - 1)));
    assert_eq!(over["cut"], true);
    // A character of two code units that would be split by the cut is left out whole; one that ends before it stays.
    let split = log(&format!("{}😀tail", x(CELL_MAX - 2)));
    assert_eq!(split["command"], format!("{}…", x(CELL_MAX - 2)));
    assert_eq!(split["cut"], true);
    let before = log(&format!("{}😀tail", x(CELL_MAX - 3)));
    assert_eq!(before["command"], format!("{}😀…", x(CELL_MAX - 3)));
    assert_eq!(js::len(before["command"].as_str().unwrap()), CELL_MAX);
    let long = record(&"y".repeat(40000));
    assert_eq!(js::len(long["command"].as_str().unwrap()), 32 * 1024);
    assert_eq!(long["cut"], true);
    assert_eq!(js::len(record(&"y".repeat(27000))["command"].as_str().unwrap()), 27000);
}

fn tree(json: Value) -> Value {
    target_line(&json!({"project": "p", "kind": "ssh", "name": "n", "fields": [], "rules": null, "json": json}))["json"]
        .clone()
}

#[test]
fn the_json_of_a_target_line_is_built_value_by_value_and_capped() {
    for none in [json!(null), json!("text"), json!(["a"])] {
        assert_eq!(tree(none), Value::Null);
    }
    let long = format!("k{}", "x".repeat(300));
    let odd = json!({"name": "web1", "port": 5, "ratio": 1.5, "off": false, "none": null, "list": ["a", 5, "b", null],
                     "nested": {"deeper": {"x": "y"}}, long: "long"});
    let want = json!({"name": "web1", "port": 5, "ratio": 1.5, "off": false, "none": "[hidden]", "list": ["a", "b"],
                      "nested": {"deeper": {"x": "y"}}, format!("k{}…", "x".repeat(198)): "long"});
    assert_eq!(js::stringify(&tree(odd)), js::stringify(&want));
    let proto = tree(js::parse(r#"{"__proto__":{"host":"[hidden]"},"name":"n"}"#).unwrap());
    assert_eq!(
        proto.as_object().unwrap().keys().collect::<Vec<_>>(),
        ["__proto__", "name"]
    );
    let huge = tree(json!({"a": "x".repeat(40000), "rules": vec!["r"; 1500]}));
    assert_eq!(js::len(huge["a"].as_str().unwrap()), 32 * 1024);
    assert!(huge["a"].as_str().unwrap().ends_with('…'));
    assert_eq!(huge["rules"].as_array().unwrap().len(), 1000);
    let many: ksp_base::Object = (0..3000).map(|i| (format!("k{i}"), json!({"a": {"b": 1}}))).collect();
    assert_eq!(tree(Value::Object(many)).as_object().unwrap().len(), 1000);
    let mut deep = json!("end");
    for _ in 0..20 {
        deep = json!({"a": deep});
    }
    let text = js::stringify(&tree(json!({"deep": deep})));
    assert!(!text.contains("end") && text.contains("[hidden]"));
}

#[test]
fn the_lines_take_only_values_of_the_right_type_by_name() {
    let same = |got: Value, want: Value| assert_eq!(js::stringify(&got), js::stringify(&want));
    same(
        project_line(
            &json!({"project": "shop", "word": 5, "own": "yes", "error": null, "startedAt": {}, "calls": -1, "lastCall": null,
                             "more": 1.5, "targets": [{"kind": "ssh", "name": "web1", "host": "x"}], "forwards": ["a", 7, null], "extra": "x"}),
        ),
        json!({"t": "project", "project": "shop", "word": null, "own": false, "error": null, "startedAt": null, "calls": 0,
               "lastCall": null, "more": 0, "targets": [{"kind": "ssh", "name": "web1"}], "forwards": ["a"]}),
    );
    assert_eq!(
        project_line(&json!({"project": "p", "targets": [], "forwards": "none"}))["forwards"],
        json!([])
    );
    same(
        target_line(
            &json!({"project": "p", "kind": "ssh", "name": "n", "fields": [{"name": "a", "value": "b", "host": "x"}],
                            "rules": {"allow": ["x", 5], "block": [], "extra": 1}}),
        ),
        json!({"t": "target", "project": "p", "kind": "ssh", "name": "n", "description": null, "state": null, "since": null,
               "otherRules": false, "running": 0, "fields": [{"name": "a", "value": "b"}], "rules": {"allow": ["x"], "block": []}, "json": null}),
    );
    same(
        counts_line(
            &json!({"project": "p", "kind": "ssh", "name": "n", "hours": [[1.5, "a", 2]], "minutes": [], "rules": [["allow", 1, 0]]}),
        ),
        json!({"t": "counts", "project": "p", "kind": "ssh", "name": "n", "hours": [{"at": null, "allowed": 0, "denied": 2}],
               "minutes": [], "rules": [{"rule": "allow", "allowed": 1, "denied": 0}]}),
    );
    same(
        secrets_line(&json!({"project": "p", "items": [{"name": "A", "usedBy": [{"kind": "ssh", "name": "w", "host": "x"}], "value": "x"}]}))["items"].clone(),
        json!([{"name": "A", "source": null, "since": null, "state": null, "usedBy": [{"kind": "ssh", "name": "w"}]}]),
    );
    same(
        remembered_line(&json!({"items": [{"name": "A", "since": "2026-01-01", "value": "x"}]})),
        json!({"t": "remembered", "items": [{"name": "A", "since": "2026-01-01"}]}),
    );
    same(
        listener_line(&json!({"record": null, "token": null})),
        json!({"t": "listener", "on": false}),
    );
}

#[test]
fn paths_line_takes_node_and_bin_field_by_field() {
    let both = json!({"node": "/opt/node/bin/node", "bin": "/opt/ksproxy/bin/ksproxy.js", "host": "x"});
    assert_eq!(
        paths_line(&both),
        json!({"t": "paths", "node": "/opt/node/bin/node", "bin": "/opt/ksproxy/bin/ksproxy.js"})
    );
    assert_eq!(
        paths_line(&json!({"node": 1, "bin": null})),
        json!({"t": "paths", "node": null, "bin": null})
    );
}
