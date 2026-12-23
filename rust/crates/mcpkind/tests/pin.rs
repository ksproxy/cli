//! `pin_problem` against Node on random commands (random/pin.mjs). `KSP_RANDOM_PIN=FILE` runs another file.

use flate2::read::GzDecoder;
use ksp_base::js;
use ksp_mcpkind::pin::pin_problem;
use std::io::{BufRead, BufReader};

#[test]
fn random_commands_are_judged_as_node_judges_them() {
    let committed = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/random/pin.jsonl.gz");
    let path = std::env::var("KSP_RANDOM_PIN").unwrap_or_else(|_| committed.to_owned());
    let file = std::fs::File::open(&path).expect("the file of random commands");
    let (mut count, mut passed, mut differences) = (0, 0, Vec::new());
    for line in BufReader::new(GzDecoder::new(file)).lines() {
        let case = js::parse(&line.expect("a line")).expect("JSON");
        let words = case[0].as_array().expect("argv");
        let argv: Vec<String> = words
            .iter()
            .map(|word| word.as_str().expect("a word").to_owned())
            .collect();
        let got = pin_problem(&argv);
        count += 1;
        passed += usize::from(got.is_none());
        if got.as_deref() != case[1].as_str() {
            differences.push(format!("{}\n  Rust {got:?}", js::stringify(&case)));
        }
    }
    let shown: Vec<&str> = differences.iter().take(8).map(String::as_str).collect();
    assert!(
        differences.is_empty(),
        "{} of {count} differ:\n{}",
        differences.len(),
        shown.join("\n")
    );
    println!("{count} commands, {passed} may run");
    assert!(
        count >= 5_000 && passed > count / 20 && passed < count * 19 / 20,
        "{count} {passed}"
    );
}
