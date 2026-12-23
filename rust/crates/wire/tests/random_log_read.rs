//! Random log folders and session files against the answers of Node (`tests/random/log-read.mjs`).

mod common;

use ksp_base::{Env, js, paths, stand_ins};
use ksp_wire::log_format::{Format, LogPrinter, MAX_NAME, PrinterOptions};
use ksp_wire::log_read::{RowOptions, Subject, bare, is_call, last_call_summary, line_subjects, log_rows};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::fs;

fn logs(line: &Value, root: &str, printer: &LogPrinter) {
    let dir = format!("{root}/{}", paths::random_hex(6).unwrap());
    let env = Env::from([("KSPROXY_STATE_DIR".into(), dir.clone())]);
    fs::create_dir_all(format!("{dir}/logs")).unwrap();
    let files = line["files"].as_array().unwrap();
    for file in files {
        fs::write(
            format!("{dir}/logs/{}", file[0].as_str().unwrap()),
            file[1].as_str().unwrap(),
        )
        .unwrap();
    }
    let options = RowOptions {
        denied: line["options"]["denied"] == true,
        json: line["options"]["json"] == true,
        from: line["options"].get("from").and_then(Value::as_str),
    };
    let mut ended = HashSet::new();
    let rows: Vec<_> = files
        .iter()
        .map(|file| {
            log_rows(
                &format!("{dir}/logs/{}", file[0].as_str().unwrap()),
                options,
                printer,
                &mut ended,
            )
        })
        .collect();
    let mut ended: Vec<String> = ended.into_iter().collect();
    ended.sort();
    let of = |one: &dyn Fn(&(ksp_base::Object, String)) -> Value| -> Value {
        rows.iter()
            .map(|list| list.iter().map(one).collect::<Value>())
            .collect()
    };
    let got = json!({
        "rows": of(&|(_, raw)| raw.as_str().into()),
        "calls": of(&|(entry, _)| is_call(entry).into()),
        "bare": of(&|(entry, _)| bare(entry).into()),
        "ended": ended,
        "summary": last_call_summary(&env).map_or_else(|error| json!({"threw": error}), Into::into),
    });
    for (key, value) in got.as_object().unwrap() {
        assert_eq!(
            js::stringify(value),
            js::stringify(&line[key]),
            "{key} of {}",
            js::stringify(line)
        );
    }
}

fn session(line: &Value) {
    let one = |subject: Subject| match subject {
        Subject::Target(target) => json!({"target": target}),
        Subject::Skipped(entry) => json!({"skipped": {"kind": entry.kind, "name": entry.name}}),
    };
    let got = line_subjects(&stand_ins::kinds(), line["session"].as_object().unwrap());
    let got = got.map_or(Value::Null, |list| list.into_iter().map(one).collect());
    assert_eq!(
        js::stringify(&got),
        js::stringify(&line["subjects"]),
        "{}",
        js::stringify(&line["session"])
    );
}

#[test]
fn random_logs_and_sessions() {
    if !common::in_utc("random_logs_and_sessions") {
        return;
    }
    let printer = LogPrinter::new(
        &stand_ins::kinds(),
        PrinterOptions {
            format: Format::Default,
            project: None,
            several: false,
            verbose: true,
            max_name: MAX_NAME,
            rule_text: None,
        },
    );
    let root = format!(
        "{}/kw-read-{}",
        fs::canonicalize("/tmp").unwrap().display(),
        paths::random_hex(4).unwrap()
    );
    let lines = common::random_lines("log-read");
    assert!(lines.len() > 5000);
    for line in &lines {
        match line.get("session") {
            Some(_) => session(line),
            None => logs(line, &root, &printer),
        }
    }
    fs::remove_dir_all(root).unwrap();
}
