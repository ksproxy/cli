//! `decide` of the kinds on the http engine against the Node version on calls made at random from raw JSON texts
//! (random/make.mjs): never a call that is allowed here and refused there. A small file for each kind stands in random/;
//! KSPROXY_RANDOM names a folder with larger ones, `<kind>-<n>.jsonl`:
//!
//! ```bash
//! node random/make.mjs http /tmp/random/http-1.jsonl seed-1 100000
//! KSPROXY_RANDOM=/tmp/random cargo test --release -p ksp-http --test random -- --nocapture
//! ```

mod common;

use common::{object, trace_first};
use ksp_base::allowlist::marked;
use ksp_base::traits::Kind;
use ksp_base::{Env, Object, answers, js};
use ksp_http::elasticsearch::ELASTICSEARCH;
use ksp_http::http::Http;
use ksp_http::rabbitmq::RABBITMQ;
use serde_json::Value;
use std::io::{BufRead, BufReader, Read};

fn files(kind: &str) -> Vec<Box<dyn Read>> {
    let open = |path: std::path::PathBuf| std::fs::File::open(path).expect("the calls");
    let Some(dir) = std::env::var_os("KSPROXY_RANDOM") else {
        let path = format!("{}/tests/random/{kind}.jsonl.gz", env!("CARGO_MANIFEST_DIR"));
        return vec![Box::new(flate2::read::GzDecoder::new(open(path.into())))];
    };
    let names = std::fs::read_dir(dir)
        .expect("the folder")
        .map(|entry| entry.expect("a file").path());
    let of_kind = names.filter(|path| {
        path.file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with(&format!("{kind}-")))
    });
    of_kind.map(|path| Box::new(open(path)) as Box<dyn Read>).collect()
}

/// A list of a session file that was edited, which Rust takes for no list at all: `allow` that is neither "any" nor a
/// list of texts, `block` with an entry that is no text. Rust then refuses whole (rust/DIFFERENCES.md).
fn edited(target: &Object) -> bool {
    let texts = |list: &Value| list.as_array().is_some_and(|l| l.iter().all(Value::is_string));
    let allow = target.get("allow");
    let allow_fine = allow.is_some_and(|a| a == "any" || texts(a));
    let block_fine = target.get("block").is_none_or(|b| !b.is_array() || texts(b));
    !(allow_fine && block_fine)
}

fn check(kind: &dyn Kind, name: &str) {
    let (mut calls, mut unread, mut thrown, mut slow, mut allowed) = (0, 0, 0, 0, 0);
    let mut wrong: Vec<String> = Vec::new();
    for file in files(name) {
        for line in BufReader::new(file).lines() {
            let line = js::parse(&line.expect("a line")).expect("JSON");
            let text = |key: &str| line[key].as_str().unwrap_or_default();
            calls += 1;
            // A text that `js::parse` refuses never becomes a call.
            let (Ok(target), Ok(input)) = (js::parse(text("t")), js::parse(text("i"))) else {
                unread += 1;
                continue;
            };
            let target = object(&target);
            let run = || kind.decide(&target, &input, &Env::default()).to_json();
            let got = if line["m"] == true {
                trace_first(marked(run))
            } else {
                run()
            };
            let allows = got["allowed"] == Value::Bool(true);
            allowed += usize::from(allows);
            let got = js::stringify(&answers::in_node_words(got));
            let fault = match line.get("r").and_then(Value::as_str) {
                None => {
                    thrown += 1;
                    allows
                }
                Some(want) if want == got => false,
                Some(want) if edited(&target) => allows && !want.starts_with("{\"allowed\":true"),
                // Node gives a match 100 ms and ksproxy here 400 (rust/DIFFERENCES.md).
                Some(want) if want.contains("took longer than 100 ms") => {
                    slow += 1;
                    false
                }
                Some(_) => true,
            };
            if fault && wrong.len() < 10 {
                wrong.push(format!(
                    "t={} i={} m={}\n  node {}\n  rust {got}",
                    text("t"),
                    text("i"),
                    line["m"] == true,
                    line.get("r").and_then(Value::as_str).unwrap_or(text("x"))
                ));
            }
        }
    }
    println!(
        "{name}: {calls} calls, {allowed} allowed, {thrown} where Node throws, {unread} not read here, {slow} too slow in Node"
    );
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(calls > 0 && slow <= calls / 1000);
}

#[test]
fn http_decides_as_node() {
    check(&Http, "http");
}

#[test]
fn elasticsearch_decides_as_node() {
    check(&ELASTICSEARCH, "elasticsearch");
}

#[test]
fn rabbitmq_decides_as_node() {
    check(&RABBITMQ, "rabbitmq");
}
