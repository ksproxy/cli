//! The printer of the log lines against Node: what the JavaScript tests asked of it (`tests/cases/record.sh`) and random
//! calls (`tests/random/log-format.mjs`). Both were made with TZ=UTC, so each test runs itself again with it.

mod common;

use ksp_base::text::sanitize_for_terminal;
use ksp_base::{Env, Object, exec, js, stand_ins};
use ksp_wire::log_format::{
    Format, LineOptions, LogPrinter, MAX_NAME, Named, PrinterOptions, RuleFinder, Said, fit_name, parse_log_format,
    places_of,
};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;

// Whether this is the run in UTC; else it makes that run, and fails when that fails.
fn in_utc(test: &str) -> bool {
    if std::env::var("KSP_IN_UTC").is_ok() {
        return true;
    }
    let mut env = Env::from_process();
    env.insert("TZ".into(), "UTC".into());
    env.insert("KSP_IN_UTC".into(), "1".into());
    let program = std::env::current_exe().unwrap();
    let args = ["--exact", test, "--nocapture"];
    let ran = exec::run_sync(program.to_str().unwrap(), &args, &env, Duration::from_secs(300));
    let (code, out) = ran.unwrap();
    let out = String::from_utf8_lossy(&out);
    assert!(code == Some(0) && out.contains("1 passed"), "{out}");
    false
}

fn text(value: Option<&Value>) -> Option<&str> {
    value.and_then(Value::as_str)
}

fn flag(value: &Value, key: &str) -> bool {
    value.get(key) == Some(&Value::Bool(true))
}

// A number that JSON does not hold is written as text with "$": Infinity is the largest number here.
fn count(value: Option<&Value>) -> Option<u64> {
    match value? {
        Value::String(text) if text == "$Infinity" => Some(u64::MAX),
        value => value.as_u64(),
    }
}

fn read_format(line: &Value) -> Format {
    let format = &line["options"]["format"];
    if flag(line, "isDefault") {
        return Format::Default;
    }
    if flag(format, "json") {
        return Format::Json;
    }
    // Written again as a pattern.
    let one = |part: &Value| match text(part.get("field")) {
        Some(field) => format!("{{{field}}}"),
        None => part["text"].as_str().unwrap().replace('{', "{{").replace('}', "}}"),
    };
    let pattern: String = format["parts"].as_array().unwrap().iter().map(one).collect();
    parse_log_format(&pattern).unwrap()
}

// Plays one printer again; gives the lines that it compared and those where Node threw.
fn play(line: &Value) -> (usize, usize) {
    let options = &line["options"];
    let rules: Vec<(Value, Value)> = line["rules"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|rule| (rule[0].clone(), rule[1].clone()))
        .collect();
    let rule_text: Option<RuleFinder> = (!rules.is_empty()).then(|| {
        let find = move |kind: &str, target: &Value, version: &Value, at: &str| {
            let asked = js::stringify(&json!([kind, target, version, at]));
            let found = rules.iter().find(|(args, _)| js::stringify(args) == asked);
            found
                .unwrap_or_else(|| panic!("not asked by Node: {asked}"))
                .1
                .as_str()
                .map(str::to_owned)
        };
        Arc::new(find) as RuleFinder
    });
    let mut printer = LogPrinter::new(
        &stand_ins::kinds(),
        PrinterOptions {
            format: read_format(line),
            project: text(options.get("project")),
            several: flag(options, "several"),
            verbose: flag(options, "verbose"),
            max_name: count(options.get("maxName")).map_or(MAX_NAME, |max| max as usize),
            rule_text,
        },
    );
    let (mut compared, mut threw) = (0, 0);
    for call in line["calls"].as_array().unwrap() {
        let how = &call[2];
        let got = match call[0].as_str().unwrap() {
            "names" => {
                let names = call[1]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter_map(|item| match text(item.get("name")) {
                        Some(name) => Some(Named::Whole(name)),
                        None => Some(Named::Target {
                            project: text(item.get("project")),
                            target: text(item.get("target"))?,
                        }),
                    });
                printer.set_names(names);
                continue;
            }
            "threw" => {
                threw += 1;
                continue;
            }
            "said" => {
                let said = |key: &str| call[1].get(key).map_or_else(|| "undefined".into(), js::to_text);
                let (kind, target, words) = (said("kind"), said("target"), said("text"));
                let said = Said {
                    ts: call[1]["ts"].as_str().unwrap(),
                    kind: &kind,
                    target: &target,
                    text: &words,
                };
                Value::from(printer.said(said, count(how.get("width")).map(|w| w as usize), flag(how, "showId")))
            }
            // The kinds that a test adds to the list.
            "line" if matches!(text(call[1].get("kind")), Some("vlt" | "stp")) => continue,
            _ => {
                let how = LineOptions {
                    width: count(how.get("width")).filter(|width| *width != u64::MAX),
                    color: flag(how, "color"),
                    name: text(how.get("name")),
                    show_id: flag(how, "showId"),
                };
                printer
                    .line(call[1].as_object().unwrap(), how)
                    .map_or(Value::Null, Into::into)
            }
        };
        assert_eq!(got, call[3], "{} of {}", js::stringify(call), js::stringify(options));
        compared += 1;
    }
    (compared, threw)
}

#[test]
fn what_the_javascript_tests_asked() {
    if !in_utc("what_the_javascript_tests_asked") {
        return;
    }
    let sums = common::lines("tests/cases/log-format.jsonl.gz")
        .iter()
        .map(play)
        .fold((0, 0), |sum, one| (sum.0 + one.0, sum.1 + one.1));
    // The two where Node throws are an entry whose target is {"toString":1}: CASES.md.
    assert!(sums.0 > 2000 && sums.1 == 2, "{sums:?}");
}

#[test]
fn random_printers() {
    if !in_utc("random_printers") {
        return;
    }
    let mut compared = 0;
    for line in common::random_lines("log-format") {
        let input = |key: &str| line[key].as_str().unwrap();
        if let Some(given) = line.get("pattern") {
            let got = parse_log_format(given.as_str().unwrap());
            let error = got.as_ref().err().map_or(Value::Null, |error| error.as_str().into());
            assert_eq!(error, line["error"], "{given}");
            compared += 1;
        } else if line.get("fit").is_some() {
            let width = line["width"].as_u64().unwrap() as usize;
            let got = fit_name(input("fit"), input("project"), input("target"), width);
            assert_eq!(got, line["got"], "{line}");
            compared += 1;
        } else {
            compared += play(&line).0;
        }
    }
    assert!(compared > 10_000, "{compared}");
}

// Every sign of Unicode, as runs of signs with the same places.
#[test]
fn the_places_of_every_sign() {
    let mut last = 0;
    let runs = common::random_lines("log-places");
    for run in &runs {
        let (from, to) = (run["from"].as_u64().unwrap() as u32, run["to"].as_u64().unwrap() as u32);
        assert_eq!(from, last);
        for sign in (from..to).filter_map(char::from_u32) {
            assert_eq!(
                places_of(sign) as u64,
                run["places"].as_u64().unwrap(),
                "U+{:X}",
                sign as u32
            );
        }
        last = to;
    }
    assert_eq!(last, 0x110000);
}

#[test]
fn a_json_line_holds_no_sign_of_the_terminal() {
    let printer = LogPrinter::new(
        &stand_ins::kinds(),
        PrinterOptions {
            format: Format::Json,
            project: None,
            several: false,
            verbose: false,
            max_name: MAX_NAME,
            rule_text: None,
        },
    );
    let command: String = (0..0x3000).filter_map(char::from_u32).step_by(7).take(1900).collect();
    let mut entry = Object::new();
    entry.insert("command".into(), command.clone().into());
    let line = printer.line(&entry, LineOptions::default()).unwrap();
    assert_eq!(sanitize_for_terminal(&line), line);
    assert_eq!(js::parse(&line).unwrap()["command"], command);
}
