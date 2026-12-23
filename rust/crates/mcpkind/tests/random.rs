//! `decide_call` against Node on random targets and calls from raw JSON text (random/decide.mjs). `KSP_RANDOM=FILE` runs
//! another file of the same form.

use flate2::read::GzDecoder;
use ksp_base::{allowlist, js};
use ksp_mcpkind::rules::decide_call;
use serde_json::Value;
use std::io::{BufRead, BufReader};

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
        let run = || decide_call(target, &input).map(|decision| decision.to_json());
        let got = if case[2] == true { allowlist::marked(run) } else { run() };
        count += 1;
        let (got, want) = match got {
            Ok(got) => {
                allowed += usize::from(got["allowed"] == true);
                (js::stringify(&got), js::stringify(&case[3]))
            }
            Err(thrown) => (
                thrown,
                case.get(4)
                    .and_then(Value::as_str)
                    .map_or_else(|| js::stringify(&case[3]), str::to_owned),
            ),
        };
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
