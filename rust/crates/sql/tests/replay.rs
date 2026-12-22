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
        let mut want = case[2].as_str().expect("an answer").to_owned();
        // "~/" is the home folder of this process, not the one of the test that was recorded.
        if case[1]
            .as_array()
            .is_some_and(|args| args.iter().any(|a| a.as_str().is_some_and(|a| a.contains("~/"))))
        {
            let home = ksp_base::paths::home_dir().expect("a home folder");
            want = want.replace("/tmp/ksp-guard-tmp/home", &home);
        }
        if got != want && wrong.len() < 10 {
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
    let file = |module: &str| PathBuf::from(format!("{}/tests/cases/{module}.jsonl.gz", env!("CARGO_MANIFEST_DIR")));
    let (postgres, mysql) = (ksp_sql::postgres::kind(), ksp_sql::mysql::kind());
    calls(&postgres, &file("kinds.postgres.index"), &mut count, &mut wrong);
    calls(&mysql, &file("kinds.mysql.index"), &mut count, &mut wrong);
    println!("{count} answers compared");
    assert!(count > 0 && wrong.is_empty(), "{}", wrong.join("\n"));
}
