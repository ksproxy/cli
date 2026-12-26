use super::*;
use ksp_base::answers::{self, Thrown};
use ksp_base::stand_ins;
use serde_json::json;

fn format_json(format: &Format) -> Value {
    let parts = match format {
        Format::Json => return json!({"json": true}),
        Format::Dated => unreachable!("no pattern reads as it"),
        Format::Default => default_parts(false),
        Format::Pattern(parts) => parts,
    };
    let part = |part: &Part| match part {
        Part::Text(text) => json!({"text": text}),
        Part::Field(field) => json!({"field": field.name()}),
    };
    json!({"parts": parts.iter().map(part).collect::<Vec<_>>()})
}

fn parse(text: &str) -> Value {
    match parse_log_format(text) {
        Ok(format) => json!({"format": format_json(&format)}),
        Err(error) => json!({"error": error}),
    }
}

fn object(value: Value) -> Object {
    value.as_object().cloned().unwrap_or_default()
}

fn pattern(text: &str) -> Format {
    parse_log_format(text).unwrap()
}

fn printer(format: Format, options: impl FnOnce(&mut PrinterOptions)) -> LogPrinter {
    let mut with = PrinterOptions {
        format,
        project: None,
        several: false,
        verbose: false,
        max_name: MAX_NAME,
        rule_text: None,
    };
    options(&mut with);
    LogPrinter::new(&stand_ins::kinds(), with)
}

#[test]
fn the_recorded_answers() {
    answers::check("log-format", "parseLogFormat", |a| {
        Ok(parse(a[0].as_str().ok_or("not text")?))
    });
    answers::check("log-format", "idOf", |a| {
        Ok::<_, Thrown>(id_of(a[0].as_object()).into())
    });
}

#[test]
fn an_id_is_16_hex_characters() {
    assert_eq!(id_of(None), "");
    let id = |value: Value| id_of(Some(&object(json!({"callId": value})))).to_owned();
    assert_eq!(id("3f9a1c0b7d2e4a65".into()), "3f9a1c0b");
    let wrong = [
        "3F9A1C0B7D2E4A65",
        "3f9a1c0b",
        "3f9a1c0b7d2e4a650",
        "3f9a\u{1b}[31m1c0b7d2e4a65",
        "é9a1c0b7d2e4a65",
    ];
    for text in wrong {
        assert_eq!(id(text.into()), "", "{text}");
    }
    assert_eq!((id(7.into()), id_of(Some(&Object::new()))), (String::new(), ""));
    assert_eq!(ID_WIDTH, 8);
}

#[test]
fn json_and_the_default_format() {
    assert_eq!(pattern("json"), Format::Json);
    let default = "{time}  {kind}  {name}  {status}  {duration}  {command}";
    assert_eq!(parse(default)["format"], format_json(&Format::Default));
    // A pattern that is written as the default one is no default: it gets no id column.
    assert_ne!(pattern(default), Format::Default);
    let entry = object(json!({"event": "list", "ts": "x"}));
    let how = LineOptions {
        show_id: true,
        ..LineOptions::default()
    };
    let line = |format| printer(format, |_| {}).line(&entry, how).unwrap();
    assert_eq!(line(Format::Default), format!("          {}", line(pattern(default))));
}

#[test]
fn the_fields_in_their_order() {
    let names = FIELDS.map(Field::name).join(" ");
    assert_eq!(names, "id time date kind project target name status duration command");
}

#[test]
fn an_entry_is_not_changed_and_the_project_of_the_printer_wins() {
    let shop = printer(Format::Json, |with| with.project = Some("shop"));
    let entry = object(json!({"ts": "t", "event": "list", "project": "other", "7": 1}));
    let line = shop.line(&entry, LineOptions::default()).unwrap();
    assert_eq!(line, r#"{"7":1,"project":"shop","ts":"t","event":"list"}"#);
    assert_eq!(entry["project"], "other");
}

#[test]
fn a_verbose_line_asks_for_the_text_of_its_rule() {
    let rule_text: RuleFinder = Arc::new(|_, _, _, at| Some(format!("the rule at {at}")));
    let entry = object(json!({
        "event": "call", "kind": "ssh", "target": "web1", "command": "uptime", "decision": "allowed", "exitCode": 0,
        "ruleAt": "allow:0", "rulesVersion": "0123456789ab",
    }));
    let line = |verbose| {
        let one = printer(pattern("{command}"), |with| {
            with.verbose = verbose;
            with.rule_text = Some(rule_text.clone());
        });
        one.line(&entry, LineOptions::default()).unwrap()
    };
    assert_eq!(line(false), "uptime");
    assert_eq!(line(true), "uptime  (rule: allow:0 the rule at allow:0)");
}

#[test]
fn a_line_of_no_place_is_nothing_or_the_ellipsis() {
    let piece = |text: &str| Piece {
        text: text.into(),
        status: false,
    };
    assert_eq!(render(&[piece("ab")], Some(0), false), "…");
    assert_eq!(render(&[piece("ab")], Some(1), false), "…");
    assert_eq!(render(&[piece("a")], Some(1), false), "a");
    assert_eq!(render(&[piece("   ")], Some(0), true), "");
    assert_eq!(render(&[], None, true), "");
}

// test/log-format.test.js: the state words of a target that a health check or a reconnect writes, with a text behind.
fn states() -> [(Value, &'static str, &'static str); 4] {
    let ts = "2026-12-14T19:00:59.000Z";
    let up = |kind: &str, more: Value| {
        let mut entry = object(json!({"ts": ts, "target": "docs", "event": "target_up", "kind": kind}));
        entry.extend(object(more));
        Value::from(entry)
    };
    [
        (
            json!({"ts": ts, "target": "docs", "event": "target_down", "kind": "mcp", "message": "no answer", "from": "192.0.2.7"}),
            "DOWN",
            "no answer",
        ),
        (
            json!({"ts": ts, "target": "docs", "event": "target_recovered", "kind": "mcp", "message": "back again"}),
            "UP",
            "back again",
        ),
        (
            up(
                "mcp",
                json!({"description": "The docs server", "count": "2 of 3 tools"}),
            ),
            "UP",
            "The docs server, 2 of 3 tools",
        ),
        (up("fwd", json!({"count": "127.0.0.1:18080"})), "UP", "127.0.0.1:18080"),
    ]
}

#[test]
fn the_default_line_ends_after_down_or_up_without_verbose() {
    for (entry, status, text) in states() {
        let line = |verbose, how| {
            printer(Format::Default, |with| with.verbose = verbose)
                .line(&object(entry.clone()), how)
                .unwrap()
        };
        let how = LineOptions::default();
        assert!(
            line(false, how).ends_with(&format!("  {status}")),
            "{}",
            line(false, how)
        );
        assert!(line(true, how).ends_with(&format!("  {text}")), "{}", line(true, how));
        let with_id = line(false, LineOptions { show_id: true, ..how });
        assert!(with_id.ends_with(&format!("  {status}")), "{with_id}");
        let coloured = line(false, LineOptions { color: true, ..how });
        assert!(coloured.ends_with(&format!("m{status}\u{1b}[0m")), "{coloured}");
    }
}

#[test]
fn every_other_state_line_keeps_its_text() {
    for (event, status) in [
        ("target_skipped", "SKIPPED"),
        ("target_warn", "WARN"),
        ("target_review", "REVIEW"),
        ("target_reconnect", "REOPEN"),
        ("target_opening", "OPENING"),
        ("session_closing", "CLOSING"),
        ("session_end", "CLOSED"),
        ("session_start", "READY"),
        ("session_exposed", "EXPOSED"),
        ("session_unexposed", "CLOSED"),
        ("doctor_ok", "OK"),
        ("doctor_fail", "FAIL"),
    ] {
        let entry = object(json!({"ts": "x", "event": event, "kind": "mcp", "target": "docs", "message": "why"}));
        let line = printer(Format::Default, |_| {})
            .line(&entry, LineOptions::default())
            .unwrap();
        let words = js::split_space(&line);
        assert!(words.ends_with(&[status, "why"]), "{line}");
    }
}

#[test]
fn a_pattern_and_json_give_the_text_of_a_down_and_up_line() {
    let default = "{time}  {kind}  {name}  {status}  {duration}  {command}";
    for (entry, status, text) in states() {
        for verbose in [false, true] {
            let line = |format| {
                let one = printer(format, |with| with.verbose = verbose);
                one.line(&object(entry.clone()), LineOptions::default()).unwrap()
            };
            assert!(line(pattern(default)).ends_with(text));
            let short = line(pattern("{status}|{command}"));
            assert!(
                short.starts_with(&format!("{status:<8}|")) && short.ends_with(text),
                "{short}"
            );
            let mut whole = object(json!({"project": "default"}));
            whole.extend(object(entry.clone()));
            assert_eq!(line(Format::Json), js::stringify(&whole.into()));
        }
    }
}
