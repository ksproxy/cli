//! The calls that the JavaScript tests of the kind make (cases/record.sh), each in the folder it was made in, against
//! what Node answered. One test, as it sets HOME for the calls; CASES.md names the JavaScript tests.

// Recorded on Linux: another system resolves the folders, and compares their names, in its own way.
#![cfg(target_os = "linux")]
#![allow(unsafe_code)]

use ksp_base::{allowlist, js};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::os::unix::fs::PermissionsExt;

mod common;
use common::{Scratch, call, node_ran_out_of_time, text};

/// The length of `/var/tmp/ksp-local-record.XXXXXX/tmp`, where record.sh makes the folders.
const RECORDED_LENGTH: usize = 36;

/// Root reads and searches a folder that its owner may not: what Node answered as another user cannot be had.
fn needs_another_user(function: &str, args: &[Value]) -> bool {
    // SAFETY: geteuid takes nothing and cannot fail.
    let root = unsafe { libc::geteuid() } == 0;
    root && function == "decide" && text(&args[1]).split([' ', '/']).any(|part| part == "locked")
}

fn build(scratch: &Scratch, entries: &Value) {
    let entries = entries.as_array().map(Vec::as_slice).unwrap_or_default();
    for entry in entries {
        let name = text(&entry[1]);
        match text(&entry[0]) {
            "d" => {
                scratch.dir(name);
            }
            "f" => {
                scratch.file(name, "x\n");
            }
            _ => scratch.link(&text(&entry[2]).replace("@B", &scratch.path), name),
        }
    }
    // After the entries: a folder may be one that cannot be read.
    for entry in entries.iter().rev().filter(|e| e[0] != "l") {
        let mode = u32::try_from(entry[2].as_u64().unwrap_or(0o755)).unwrap_or(0o755);
        fs::set_permissions(scratch.at(text(&entry[1])), fs::Permissions::from_mode(mode)).expect("the mode");
    }
}

#[test]
fn the_calls_of_the_javascript_tests_answer_as_node() {
    let file = fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/cases/calls.jsonl")).expect("the calls");
    let mut values = Vec::new();
    let process_folder = js::path::cwd().expect("the folder");
    let mut folders: BTreeMap<u64, Scratch> = BTreeMap::new();
    let mut tests = BTreeSet::new();
    let (mut calls, mut other_platform, mut as_root, mut wrong) = (0, 0, 0, Vec::new());
    for line in file.lines() {
        let line = js::parse(line).expect("JSON");
        if let Some(value) = line.get("value") {
            values.push(js::stringify(value));
            continue;
        }
        let number = |v: &Value| v.get("$").and_then(Value::as_u64);
        let tree = number(&line["tree"]);
        let layout = |id: u64| js::parse(&values[usize::try_from(id).expect("a place")]).expect("JSON");
        let scratch = folders.entry(tree.unwrap_or(u64::MAX)).or_insert_with(|| {
            // As long as the folder of the recording, since some cases are about the length of a path.
            let name = format!("replay-{}", tree.map_or_else(String::new, |t| t.to_string()));
            let scratch = Scratch::of_length(&name, RECORDED_LENGTH);
            build(&scratch, &tree.map_or_else(|| line["tree"].clone(), layout));
            scratch
        });
        let here = |v: &Value| {
            let written = number(v).map_or_else(
                || js::stringify(v),
                |id| values[usize::try_from(id).expect("a place")].clone(),
            );
            js::parse(&written.replace("@B", &scratch.path).replace("@T", &process_folder)).expect("JSON")
        };
        let function = text(&line["f"]);
        let args: Vec<Value> = line["a"].as_array().expect("the arguments").iter().map(here).collect();
        // The kind decides for the system it runs on.
        if function == "decide" && args[3].as_str().is_some_and(|p| p != "linux") {
            other_platform += 1;
            continue;
        }
        if needs_another_user(function, &args) {
            as_root += 1;
            continue;
        }
        calls += 1;
        tests.insert(format!("{}: {}", text(&line["file"]), text(&line["test"])));
        // SAFETY: the one test of this program, which starts no thread, so nothing reads the environment meanwhile.
        unsafe { std::env::set_var("HOME", text(&here(&line["home"]))) };
        // Node marked the call when its answer has a trace.
        let marking = line.get("r").is_some_and(|r| here(r).get("trace").is_some());
        let run = || call(function, &args);
        let got = if marking { allowlist::marked(run) } else { run() };
        let got = got.map(|got| match function {
            "decide" => node_ran_out_of_time(&args[0], &args[1], got),
            _ => got,
        });
        let same = match (line.get("r"), &got) {
            (Some(want), Ok(got)) => js::stringify(got) == js::stringify(&here(want)),
            // Where Node throws, a call is refused here.
            (None, Ok(got)) => function == "decide" && got["allowed"] == false,
            (None, Err(message)) => here(&line["threw"]) == json!(message),
            (Some(_), Err(_)) => false,
        };
        if !same {
            wrong.push(format!(
                "{} / {}: {function} {}\n  Node: {}\n  Rust: {got:?}",
                text(&line["file"]),
                text(&line["test"]),
                js::stringify(&json!(args)),
                line.get("r")
                    .map_or_else(|| js::stringify(&line["threw"]), |r| js::stringify(&here(r))),
            ));
        }
    }
    println!(
        "{calls} calls of {} tests; left out: {other_platform} of another system, {as_root} that root cannot make",
        tests.len()
    );
    assert!(
        wrong.is_empty(),
        "{} of {calls} differ; the first:\n{}",
        wrong.len(),
        wrong.iter().take(8).cloned().collect::<Vec<_>>().join("\n")
    );
    assert!(calls > 3000, "too few calls: {calls}");
}
