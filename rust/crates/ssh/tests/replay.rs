//! The calls that the JavaScript tests of the kind make (cases/record.sh), against what Node answered. CASES.md names
//! the JavaScript tests.

use ksp_base::{allowlist, answers, js, paths};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;

mod common;
use common::{call, lines, node_ran_out_of_time, none_differ, text};

/// The calls of one file, in how many tests.
fn replay(part: usize) -> (usize, BTreeMap<String, usize>) {
    let name = format!("tests/cases/calls-{part}.jsonl.gz");
    let home = paths::home_dir().expect("a home folder");
    let mut values = Vec::new();
    let (mut count, mut tests, mut wrong) = (0, BTreeMap::new(), Vec::new());
    for line in lines(&Path::new(env!("CARGO_MANIFEST_DIR")).join(name)) {
        if let Some(value) = line.get("value") {
            values.push(value.clone());
            continue;
        }
        let whole = |v: &Value| {
            let number = v.get("$n").and_then(Value::as_u64);
            number.map_or_else(|| v.clone(), |n| values[usize::try_from(n).expect("a place")].clone())
        };
        let function = text(&line["f"]);
        let args: Vec<Value> = line["a"].as_array().expect("the arguments").iter().map(whole).collect();
        let want = line.get("r").map(whole);
        count += 1;
        *tests
            .entry(format!("{}: {}", text(&line["file"]), text(&line["test"])))
            .or_default() += 1;
        // Node marked the call when its answer has a trace.
        let marking = want.as_ref().is_some_and(|want| want.get("trace").is_some());
        let run = || call(function, &args);
        let got = if marking { allowlist::marked(run) } else { run() };
        let got = got.map(|got| match function {
            "decide" => node_ran_out_of_time(&args[0], &args[1], answers::in_node_words(got)),
            // A path below `~/` is under the home folder of the process that runs this.
            _ => js::parse(&js::stringify(&got).replace(&format!("\"{home}/"), &format!("\"{}/", text(&line["home"]))))
                .expect("JSON"),
        });
        let same = match (&want, &got) {
            (Some(want), Ok(got)) => js::stringify(got) == js::stringify(want),
            // Where Node throws, a call is refused here.
            (None, Ok(got)) => function == "decide" && got["allowed"] == false,
            (None, Err(message)) => line["threw"] == json!(message),
            (Some(_), Err(_)) => false,
        };
        if !same {
            wrong.push(format!(
                "{} / {}: {function} {}\n  Node: {}\n  Rust: {got:?}",
                text(&line["file"]),
                text(&line["test"]),
                js::stringify(&json!(args)),
                js::stringify(want.as_ref().unwrap_or(&line["threw"])),
            ));
        }
    }
    none_differ(count, &wrong);
    (count, tests)
}

/// One test for each file, so that they run at the same time. KSPROXY_CASES=1 prints the counts for CASES.md.
macro_rules! parts {
    ($($name:ident $part:literal),*) => {
        $(#[test]
        fn $name() {
            let (count, tests) = replay($part);
            assert!(count > 500, "too few calls: {count}");
            if std::env::var_os("KSPROXY_CASES").is_some() {
                tests.iter().for_each(|(test, count)| println!("CASE\t{test}\t{count}"));
            }
        })*
    };
}

parts!(
    part_1_answers_as_node 1,
    part_2_answers_as_node 2,
    part_3_answers_as_node 3,
    part_4_answers_as_node 4,
    part_5_answers_as_node 5
);
