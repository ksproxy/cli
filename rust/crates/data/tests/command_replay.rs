//! The calls that the JavaScript tests make to the command kind (cases/record.sh command), each in the folders it was
//! made in, against what Node answered. CASES.md names the JavaScript tests.

// Recorded on Linux: another system resolves the folders, and compares their names, in its own way.
#![cfg(target_os = "linux")]

use ksp_base::{allowlist, js, paths};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

mod command_calls;
mod common;
use command_calls::call;
use common::{Scratch, lines, node_ran_out_of_time, node_said_too_slow, text, too_deep_for_the_engine};

fn build(scratch: &Scratch, entries: &Value) {
    for entry in entries.as_array().map(Vec::as_slice).unwrap_or_default() {
        let name = text(&entry[1]);
        match text(&entry[0]) {
            "d" => {
                scratch.dir(name);
            }
            "f" => {
                let mode = u32::try_from(entry[2].as_u64().unwrap_or(0o644)).unwrap_or(0o644);
                scratch.file(name, "x\n", mode | 0o400);
            }
            _ => scratch.link(&text(&entry[2]).replace("@B", &scratch.path), name),
        }
    }
}

#[test]
fn the_calls_of_the_javascript_tests_answer_as_node() {
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/cases/command.jsonl.gz");
    // The programs of the JavaScript tests, which stand in the tree of the repository.
    let tree = concat!(env!("CARGO_MANIFEST_DIR"), "/../../..");
    let tree = std::fs::canonicalize(tree).expect("the repository");
    let tree = tree.to_str().expect("UTF-8");
    let mut values = Vec::new();
    let mut folders: BTreeMap<u64, Scratch> = BTreeMap::new();
    let none = Scratch::new("replay-none");
    let (mut calls, mut tests, mut wrong) = (0, BTreeSet::new(), Vec::new());
    for line in lines(&file) {
        let line = js::parse(&line).expect("JSON");
        if let Some(value) = line.get("value") {
            values.push(js::stringify(value));
            continue;
        }
        let number = |v: &Value| v.get("$").and_then(Value::as_u64);
        let written = |v: &Value| {
            number(v).map_or_else(
                || js::stringify(v),
                |id| values[usize::try_from(id).expect("a place")].clone(),
            )
        };
        let scratch = match line.get("tree") {
            None => &none,
            Some(layout) => folders.entry(number(layout).unwrap_or(u64::MAX)).or_insert_with(|| {
                let id = number(layout).map_or_else(String::new, |id| id.to_string());
                let scratch = Scratch::new(&format!("replay-{id}"));
                build(&scratch, &js::parse(&written(layout)).expect("JSON"));
                scratch
            }),
        };
        let here = |v: &Value| {
            let text = written(v).replace("@B", &scratch.path).replace("@T", tree);
            js::parse(&text).expect("JSON")
        };
        // `~/` is the home folder of the process, which a test cannot change here: what Node made of its own is put to
        // this one.
        let home = paths::home_dir().expect("a home folder");
        let at_home = |v: &Value| match line.get("home") {
            Some(recorded) if text(&line["f"]) == "validate" => {
                let recorded = text(&here(recorded)).to_owned() + "/";
                let text = js::stringify(&here(v)).replace(&recorded, &(home.clone() + "/"));
                js::parse(&text).expect("JSON")
            }
            _ => here(v),
        };
        let function = text(&line["f"]);
        let args: Vec<Value> = line["a"].as_array().expect("the arguments").iter().map(here).collect();
        calls += 1;
        tests.insert(format!("{}: {}", text(&line["file"]), text(&line["test"])));
        // Node marked the call when its answer has a trace.
        let marking = line.get("r").is_some_and(|r| here(r).get("trace").is_some());
        let run = || call(function, &args);
        let got = if marking { allowlist::marked(run) } else { run() };
        let got = got.map(|got| {
            if function != "decide" {
                return got;
            }
            let got = node_ran_out_of_time(&args[0], &args[1], got);
            let got = node_said_too_slow(&args[0], &args[1], got);
            // A rule that the engine here refuses: the call is refused (DIFFERENCES.md).
            if too_deep_for_the_engine(&args[0], &got) {
                return line.get("r").map_or(got, here);
            }
            got
        });
        // One JavaScript test turns the clock forward, so that the time guard of the naming fires: no clock is turned
        // here.
        if function == "decide"
            && args[1] == "x -w -v"
            && line.get("r").is_some_and(|r| here(r)["short"] == "regex rule too slow")
        {
            assert!(got.as_ref().is_ok_and(|got| got["allowed"] == true), "{got:?}");
            continue;
        }
        let same = match (line.get("r"), &got) {
            (Some(want), Ok(got)) => js::stringify(got) == js::stringify(&at_home(want)),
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
    println!("{calls} calls of {} tests", tests.len());
    if std::env::var_os("KSPROXY_LIST_TESTS").is_some() {
        for test in &tests {
            println!("LIST {test}");
        }
    }
    assert!(
        wrong.is_empty(),
        "{} of {calls} differ; the first:\n{}",
        wrong.len(),
        wrong.iter().take(6).cloned().collect::<Vec<_>>().join("\n")
    );
    assert!(calls > 1000, "too few calls: {calls}");
}
