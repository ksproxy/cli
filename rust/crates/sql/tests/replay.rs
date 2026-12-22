//! Every call that the JavaScript tests make to the modules of this part (cases/record.sh), against what Node answered.

use ksp_base::js;
use ksp_base::traits::Kind;
use serde_json::Value;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;

mod common;
#[path = "common/kinds.rs"]
mod kinds;

fn calls(kind: &dyn Kind, file: &std::path::Path, count: &mut u64, wrong: &mut Vec<String>) {
    let open = std::fs::File::open(file).expect("the file");
    for line in BufReader::new(flate2::read::MultiGzDecoder::new(open)).lines() {
        let line = line.expect("a line");
        if line.is_empty() {
            continue;
        }
        let case = js::parse(&line).expect("JSON");
        let function = case[0].as_str().expect("a function");
        // openingMessage with a bundle of extra CAs is in the recorded answers (answers_postgres.rs).
        if function == "openingMessage" && kinds::texts(&case[1]).len() > 1 {
            continue;
        }
        let args: Vec<Value> = kinds::texts(&case[1])
            .iter()
            .map(|a| js::parse(a).expect("an argument"))
            .collect();
        let mut answer = kinds::run(kind, function, &args);
        if function == "decide"
            && let Some(node) = kinds::node_gives_up(&args[0], &args[1], &answer["r"])
        {
            answer["r"] = node;
        }
        let got = js::stringify(&answer);
        *count += 1;
        if Some(got.as_str()) != case[2].as_str() && wrong.len() < 10 {
            wrong.push(format!("{line}\n  here: {got}"));
        }
    }
}

#[test]
fn the_calls_of_the_javascript_tests_answer_as_node() {
    let (mut count, mut read) = (0, 0);
    let mut wrong = Vec::new();
    let file = PathBuf::from(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/cases/kinds.engines.sql.jsonl.gz"
    ));
    common::replay(&file, &mut count, &mut read, &mut wrong);
    let kind = ksp_sql::postgres::kind();
    let file = PathBuf::from(format!(
        "{}/tests/cases/kinds.postgres.index.jsonl.gz",
        env!("CARGO_MANIFEST_DIR")
    ));
    calls(&kind, &file, &mut count, &mut wrong);
    println!("{count} answers compared");
    assert!(count > 0 && wrong.is_empty(), "{}", wrong.join("\n"));
}
