//! The SQL kinds against the Node version on entries, targets and statements made at random (random/kinds.mjs). No call
//! that is allowed here may be refused there. KSPROXY_RANDOM_KINDS names a folder with larger files than those in
//! random/:
//!
//! ```bash
//! node random/kinds.mjs postgres seed-1 100000 > /tmp/random/postgres-1.jsonl
//! KSPROXY_RANDOM_KINDS=/tmp/random cargo test --release -p ksp-sql --test random_kinds -- --nocapture
//! ```
//!
//! A file's name starts with the kind.

use ksp_base::js;
use ksp_base::traits::Kind;
use ksp_sql::sqlite::Sqlite;
use ksp_sql::{mysql, postgres};
use serde_json::Value;
use std::io::{BufRead, BufReader, Read};
use std::path::PathBuf;

#[path = "common/kinds.rs"]
mod kinds;
use kinds::{run, texts};

fn files() -> Vec<PathBuf> {
    match std::env::var_os("KSPROXY_RANDOM_KINDS") {
        Some(dir) => std::fs::read_dir(dir)
            .expect("the folder")
            .map(|entry| entry.expect("a file").path())
            .collect(),
        None => ["postgres", "mysql", "sqlite"]
            .iter()
            .map(|name| PathBuf::from(format!("{}/tests/random/{name}.jsonl.gz", env!("CARGO_MANIFEST_DIR"))))
            .collect(),
    }
}

fn kind_of(file: &std::path::Path) -> Box<dyn Kind> {
    let name = file.file_name().expect("a name").to_string_lossy();
    match name.split(['-', '.']).next() {
        Some("postgres") => Box::new(postgres::kind()),
        Some("mysql") => Box::new(mysql::kind()),
        Some("sqlite") => Box::new(Sqlite),
        _ => panic!("a file of no kind: {name}"),
    }
}

#[test]
fn random_calls_answer_as_node() {
    let (mut count, mut allowed, mut stricter, mut reworded, mut thrown) = (0u64, 0u64, 0u64, 0u64, 0u64);
    let mut wrong = Vec::new();
    for file in files() {
        let kind = kind_of(&file);
        let open = std::fs::File::open(&file).expect("the file");
        let lines: Box<dyn Read> = if file.extension().is_some_and(|e| e == "gz") {
            Box::new(flate2::read::MultiGzDecoder::new(open))
        } else {
            Box::new(open)
        };
        for line in BufReader::new(lines).lines() {
            let line = line.expect("a line");
            if line.is_empty() {
                continue;
            }
            let case = js::parse(&line).expect("JSON");
            let function = case[0].as_str().expect("a function");
            let args: Vec<Value> = texts(&case[1])
                .iter()
                .map(|a| js::parse(a).expect("an argument"))
                .collect();
            let home = ksp_base::paths::home_dir().expect("a home folder");
            let want = case[2]
                .as_str()
                .expect("an answer")
                .replace("/nonexistent-ks/home", &home);
            let want = js::parse(&want).expect("JSON");
            let got = run(kind.as_ref(), function, &args);
            count += 1;
            let decides = function == "decide" || function == "markedDecide";
            allowed += u64::from(decides && got["r"]["allowed"] == true);
            if js::stringify(&got) == js::stringify(&want) {
                continue;
            }
            // What only shows or names things is never given a target that was edited by hand: it must not fail on one,
            // and need not say the same.
            let edited = !decides && !["validate", "wordPlaces"].contains(&function) && !typed(&args[0]);
            if edited {
                continue;
            }
            // Where the JavaScript throws, a decision is a refusal here; what the other functions give for such a target,
            // which the inventory never makes, is shown to the owner only.
            if want.get("e").is_some() && function != "validate" {
                thrown += 1;
                if !decides || got["r"]["allowed"] == false {
                    continue;
                }
            }
            // A target that was edited by hand may be refused here where the JavaScript goes on.
            if decides && got["r"]["allowed"] == false && !whole(&args[0]) {
                if want["r"]["allowed"] == true {
                    stricter += 1;
                } else {
                    reworded += 1;
                }
                continue;
            }
            if wrong.len() < 20 {
                wrong.push(format!("{line}\n  here: {}", js::stringify(&got)));
            }
        }
    }
    println!(
        "{count} answers compared, {allowed} allowed, {thrown} thrown in Node; of targets edited by hand: {stricter} refused only here, {reworded} refused by both in other words"
    );
    assert!(count > 0 && wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Whether the lists of the target are lists of texts, as the inventory makes them.
fn whole(target: &Value) -> bool {
    ["allow", "block"].iter().all(|key| {
        target
            .get(*key)
            .and_then(Value::as_array)
            .is_some_and(|list| list.iter().all(Value::is_string))
    })
}

/// Whether each field of the target that a text is made of has the type that the inventory gives it.
fn typed(target: &Value) -> bool {
    let is = |key: &str, of: fn(&Value) -> bool| target.get(key).is_some_and(of);
    if target["kind"] == "sqlite" {
        return ["name", "file", "description"]
            .iter()
            .all(|key| is(key, Value::is_string))
            && whole(target);
    }
    [
        "kind",
        "name",
        "host",
        "database",
        "user",
        "passwordEnv",
        "tls",
        "description",
    ]
    .iter()
    .all(|key| is(key, Value::is_string))
        && is("port", Value::is_u64)
        && (is("caFile", Value::is_null) || is("caFile", Value::is_string))
        && whole(target)
}
