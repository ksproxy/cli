use super::*;
use ksp_base::answers::{self, Thrown};
use ksp_base::stand_ins;
use serde_json::json;

fn format_json(format: &Format) -> Value {
    let parts = match format {
        Format::Json => return json!({"json": true}),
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
    answers::check("log-format", "idOf", |a| Ok(id_of(a[0].as_object()).into()));
    answers::check("log-format", "placesOf", |a| {
        let sign = a[0].as_str().and_then(|text| text.chars().next()).ok_or("no sign")?;
        Ok::<_, Thrown>(places_of(sign).into())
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
