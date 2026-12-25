//! Random log folders and session files against the answers of Node (`tests/random/log-read.mjs`, and for `bare` and
//! `last_rows` also `src/log_read/random.mjs`).

mod common;

use ksp_base::{Env, exec, js, paths, stand_ins, time};
use ksp_wire::log_format::{Format, LineOptions, LogPrinter, MAX_NAME, PrinterOptions};
use ksp_wire::log_read::{RowOptions, Subject, bare, is_call, last_call_summary, last_rows, line_subjects, log_rows};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::fs;
use std::time::Duration;

fn printer(format: Format) -> LogPrinter {
    let options = PrinterOptions {
        format,
        project: None,
        several: false,
        verbose: true,
        max_name: MAX_NAME,
        rule_text: None,
    };
    LogPrinter::new(&stand_ins::kinds(), options)
}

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
    let printer = printer(Format::Default);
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

// One log folder: the rows that Node gives, how often it asked whether a row shows, and the first of their lines.
fn last(line: &Value, root: &str, printer: &LogPrinter) {
    let dir = format!("{root}/{}", paths::random_hex(6).unwrap());
    let env = Env::from([("KSPROXY_STATE_DIR".into(), dir.clone())]);
    fs::create_dir_all(format!("{dir}/logs")).unwrap();
    for file in line["files"].as_array().unwrap() {
        let bytes = js::base64_decode(file[1].as_str().unwrap());
        fs::write(format!("{dir}/logs/{}", file[0].as_str().unwrap()), bytes).unwrap();
    }
    if let Some(folder) = line.get("folder").and_then(Value::as_str) {
        fs::create_dir(format!("{dir}/logs/{folder}")).unwrap();
    }
    let before = line["before"].as_i64().unwrap();
    let mut asked = 0;
    let rows = last_rows(&env, line["count"].as_u64().unwrap() as usize, |entry| {
        asked += 1;
        let port = matches!(
            entry.get("event").and_then(Value::as_str),
            Some("portforward_open" | "portforward_close")
        );
        entry.get("ts").and_then(time::date_ms).is_some_and(|at| at < before)
            && !port
            && printer.line(entry, LineOptions::default()).is_some()
    });
    fs::remove_dir_all(&dir).unwrap();
    let first = rows.iter().take(20);
    let got = json!({
        "asked": asked,
        "rows": rows.iter().map(|entry| entry.get("n").cloned().unwrap_or_default()).collect::<Value>(),
        "lines": first.map(|entry| printer.line(entry, LineOptions::default())).collect::<Vec<_>>(),
    });
    for (key, value) in got.as_object().unwrap() {
        assert_eq!(value, &line[key], "{key} of {}", js::stringify(line));
    }
}

/// KSP_LAST_ROWS: another file that `src/log_read/random.mjs` made.
#[test]
fn random_named_servers_and_last_rows() {
    let name = "random_named_servers_and_last_rows";
    let Ok(zone) = std::env::var("KSP_ZONE") else {
        // The local time of a process is that of its TZ: a run of its own for each.
        for zone in ["UTC", "Etc/GMT-14"] {
            let mut env = Env::from_process();
            env.insert("TZ".into(), zone.into());
            env.insert("KSP_ZONE".into(), zone.into());
            let program = std::env::current_exe().unwrap();
            let args = ["--exact", name, "--nocapture"];
            let (code, out) = exec::run_sync(program.to_str().unwrap(), &args, &env, Duration::from_secs(300)).unwrap();
            let out = String::from_utf8_lossy(&out);
            assert!(code == Some(0) && out.contains("1 passed"), "{zone}: {out}");
        }
        return;
    };
    let printer = printer(Format::Dated);
    let root = std::env::temp_dir().join(format!("kw-last-{}", paths::random_hex(4).unwrap()));
    let root = root.to_str().unwrap();
    let lines = match std::env::var("KSP_LAST_ROWS") {
        // `lines` joins what it gets to the folder of the crate.
        Ok(file) => common::lines(&format!("../../../../../../../../../../../..{file}")),
        Err(_) => common::lines("src/log_read/random.jsonl.gz"),
    };
    let (mut texts, mut folders) = (0, 0);
    for line in &lines {
        if let Some(entry) = line.get("bare") {
            texts += 1;
            let got: Value = bare(entry.as_object().unwrap()).into();
            assert_eq!(
                js::stringify(&got),
                js::stringify(&line["gives"]),
                "{}",
                js::stringify(entry)
            );
        } else if line["tz"] == zone.as_str() {
            folders += 1;
            last(line, root, &printer);
        }
    }
    println!("{zone}: {texts} lines, {folders} log folders");
    assert!(texts > 5000 && folders > 500);
    fs::remove_dir_all(root).unwrap();
}
