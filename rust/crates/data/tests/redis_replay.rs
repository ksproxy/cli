//! The calls that the JavaScript tests make to the redis kind (cases/record.sh redis), against what Node answered.
//! CASES.md names the JavaScript tests.

use ksp_base::{allowlist, js};
use serde_json::{Value, json};
use std::collections::BTreeSet;

mod common;
mod redis_calls;
use common::{lines, node_ran_out_of_time, text};
use redis_calls::call;

#[test]
fn the_calls_of_the_javascript_tests_answer_as_node() {
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/cases/redis.jsonl.gz");
    let mut values = Vec::new();
    let (mut calls, mut tests, mut wrong) = (0, BTreeSet::new(), Vec::new());
    for line in lines(&file) {
        let line = js::parse(&line).expect("JSON");
        if let Some(value) = line.get("value") {
            values.push(value.clone());
            continue;
        }
        let here = |v: &Value| match v.get("$").and_then(Value::as_u64) {
            Some(id) => values[usize::try_from(id).expect("a place")].clone(),
            None => v.clone(),
        };
        let function = text(&line["f"]);
        let args: Vec<Value> = line["a"].as_array().expect("the arguments").iter().map(here).collect();
        calls += 1;
        tests.insert(format!("{}: {}", text(&line["file"]), text(&line["test"])));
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
        wrong.iter().take(8).cloned().collect::<Vec<_>>().join("\n")
    );
    assert!(calls > 1000, "too few calls: {calls}");
}
