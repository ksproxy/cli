//! Every call that the JavaScript tests make to the modules of this part (cases/record.sh), against what Node answered.

use ksp_base::js;
use ksp_base::traits::Kind;
use serde_json::Value;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

mod common;
#[path = "common/kinds.rs"]
mod kinds;

/// The links of a recorded `decide` of a sqlite target: the fourth argument.
fn links_of(case: &Value) -> Option<Vec<(String, Option<String>)>> {
    let at = match case[0].as_str()? {
        "decide" => 3,
        "fileProblem" => 2,
        _ => return None,
    };
    let links = case[1].as_array()?.get(at)?.as_str()?;
    let links = js::parse(links).ok()?;
    let pairs: Vec<(String, Option<String>)> = links
        .as_array()?
        .iter()
        .filter_map(|pair| Some((pair[0].as_str()?.to_owned(), pair[1].as_str().map(str::to_owned))))
        .collect();
    (!pairs.is_empty()).then_some(pairs)
}

/// Moves the call into a new folder, every "/tmp/ks" with it, and makes the links there.
fn relocate(case: &mut Value, links: &[(String, Option<String>)]) -> PathBuf {
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    let scratch = std::env::temp_dir().join(format!("ksp-sql-replay-{}-{number}", std::process::id()));
    std::fs::create_dir_all(&scratch).expect("a folder");
    let scratch = scratch.canonicalize().expect("its real path");
    let there = |text: &str| text.replace("/tmp/ks", &format!("{}/ks", scratch.display()));
    let moved: Vec<Value> = kinds::texts(&case[1]).iter().map(|a| there(a).into()).collect();
    let answer = there(case[2].as_str().expect("an answer"));
    case[1] = moved.into();
    case[2] = answer.into();
    for (from, to) in links {
        let from = PathBuf::from(there(from));
        std::fs::create_dir_all(from.parent().expect("a folder")).expect("folders");
        let to = match to {
            Some(to) => {
                let to = PathBuf::from(there(to));
                std::fs::create_dir_all(to.parent().expect("a folder")).expect("folders");
                if !to.exists() {
                    std::fs::write(&to, "x").ok();
                }
                to
            }
            // A link that leads nowhere that can be resolved: to itself.
            None => from.clone(),
        };
        std::os::unix::fs::symlink(to, &from).ok();
    }
    scratch
}

static NEXT: AtomicU32 = AtomicU32::new(0);

fn calls(kind: &dyn Kind, file: &std::path::Path, count: &mut u64, wrong: &mut Vec<String>) {
    let open = std::fs::File::open(file).expect("the file");
    for line in BufReader::new(flate2::read::MultiGzDecoder::new(open)).lines() {
        let line = line.expect("a line");
        if line.is_empty() {
            continue;
        }
        let case = js::parse(&line).expect("JSON");
        // A call with links on disk is played in a folder of its own, where they are made again.
        let mut case = case.clone();
        let scratch = links_of(&case).map(|links| relocate(&mut case, &links));
        let function = case[0].as_str().expect("a function").to_owned();
        let args: Vec<Value> = kinds::texts(&case[1])
            .iter()
            .map(|a| js::parse(a).expect("an argument"))
            .collect();
        let mut answer = kinds::run(kind, &function, &args);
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
        if let Some(scratch) = scratch {
            std::fs::remove_dir_all(scratch).ok();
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
    calls(
        &ksp_sql::sqlite::Sqlite,
        &file("kinds.sqlite.index"),
        &mut count,
        &mut wrong,
    );
    println!("{count} answers compared");
    assert!(count > 0 && wrong.is_empty(), "{}", wrong.join("\n"));
}
