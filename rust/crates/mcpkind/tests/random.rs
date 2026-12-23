//! The `decide` of the kind against Node on random targets and calls from raw JSON text (random/decide.mjs).
//! `KSP_RANDOM=FILE` runs another file of the same form. The same targets, broken ones too, then go to the other
//! functions of the kind, which may refuse nothing here but must not stop.

use flate2::read::GzDecoder;
use ksp_base::{allowlist, js};
use ksp_mcpkind::index;
use serde_json::{Map, Value, json};
use std::io::{BufRead, BufReader};

fn others(target: &Map<String, Value>) {
    let names = ["get".to_owned()];
    let secrets = [("TOKEN".to_owned(), " value ".to_owned())];
    let mut target = target.clone();
    for field in ["command", "url", "env", "secretHeaders", "tools"] {
        let value = target.get("allow").cloned().unwrap_or_default();
        target.insert(field.to_owned(), value);
        index::record_of(&target, &names);
        index::agent_section(&target);
        index::opening_message(&target);
        index::rule_warnings(&target);
        index::secrets(&target);
        index::hidden_forms(&target, &secrets);
        index::value_problem(&target, &secrets);
        index::list_fields(&target);
    }
}

#[test]
fn random_calls_are_decided_as_node_decides_them() {
    let committed = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/random/decide.jsonl.gz");
    let path = std::env::var("KSP_RANDOM").unwrap_or_else(|_| committed.to_owned());
    let file = std::fs::File::open(&path).expect("the file of random calls");
    let (mut count, mut allowed, mut differences) = (0, 0, Vec::new());
    for line in BufReader::new(GzDecoder::new(file)).lines() {
        let case = js::parse(&line.expect("a line")).expect("JSON");
        let raw = |i: usize| js::parse(case[i].as_str().expect("a text")).expect("the text is JSON");
        let (target, input) = (raw(0), raw(1));
        let target = target.as_object().expect("an object");
        let run = || index::decide(target, &input).to_json();
        let got = if case[2] == true { allowlist::marked(run) } else { run() };
        count += 1;
        allowed += usize::from(got["allowed"] == true);
        // Where Node throws, the call is refused with the text of the error.
        let want = match case.get(4).and_then(Value::as_str) {
            Some(thrown) => json!({ "allowed": false, "reason": thrown, "short": thrown }),
            None => case[3].clone(),
        };
        let (got, want) = (js::stringify(&got), js::stringify(&want));
        if count % 20 == 0 {
            others(target);
        }
        if got != want {
            differences.push(format!("{} {}\n  Node {want}\n  Rust {got}", case[0], case[1]));
        }
    }
    let shown: Vec<&str> = differences.iter().take(8).map(String::as_str).collect();
    assert!(
        differences.is_empty(),
        "{} of {count} differ:\n{}",
        differences.len(),
        shown.join("\n")
    );
    println!("{count} calls, {allowed} allowed");
    assert!(
        count >= 10_000 && allowed > count / 20 && allowed < count * 19 / 20,
        "{count} {allowed}"
    );
}
