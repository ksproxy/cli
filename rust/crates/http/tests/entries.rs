//! `validate`, `record` and the other functions of the kinds that take a target, against the Node version on entries and
//! targets made at random from raw JSON texts, broken ones too (random/entries.mjs). `validate` answers as Node does, and
//! so does every other function on a target that `validate` gave; on a target that was edited by hand, and where Node
//! throws, nothing panics and `decide` allows nothing that Node does not. A
//! small file for each kind stands in random/; KSPROXY_RANDOM_ENTRIES names a folder with larger ones,
//! `<kind>-<n>.jsonl`:
//!
//! ```bash
//! node random/entries.mjs http /tmp/entries/http-1.jsonl seed-1 100000
//! KSPROXY_RANDOM_ENTRIES=/tmp/entries cargo test --release -p ksp-http --test entries -- --nocapture
//! ```

mod common;

use common::{env, object, opened, record_ctx, texts};
use ksp_base::traits::{Kind, ValidateCtx};
use ksp_base::{Env, answers, js};
use ksp_http::elasticsearch::ELASTICSEARCH;
use ksp_http::http::Http;
use ksp_http::rabbitmq::RABBITMQ;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader, Read};

fn files(kind: &str) -> Vec<Box<dyn Read>> {
    let open = |path: std::path::PathBuf| std::fs::File::open(path).expect("the calls");
    let Some(dir) = std::env::var_os("KSPROXY_RANDOM_ENTRIES") else {
        let path = format!("{}/tests/random/{kind}-entries.jsonl.gz", env!("CARGO_MANIFEST_DIR"));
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

/// What Rust answers to one call, as a value.
fn answer(kind: &dyn Kind, function: &str, a: &[Value]) -> Value {
    let target = object(&a[0]);
    let none = Env::default();
    match function {
        "validate" => {
            let reviewers =
                object(&json!({ "main": { "baseUrl": "https://api.example.com/v1", "model": "m", "keyEnv": "K" } }));
            let mut seen = BTreeSet::new();
            let mut ctx = ValidateCtx {
                reviewers: &reviewers,
                seen_ports: &mut seen,
            };
            let place = format!("{} \"one\"", kind.names().key);
            match kind.validate(&target, &place, &mut ctx) {
                Ok(target) => target.into(),
                Err(error) => json!({ "refused": error.0 }),
            }
        }
        "secrets" => {
            let secrets = kind.secrets(&target);
            let mut out = json!({ "env": secrets.env, "files": secrets.files });
            if !secrets.users.is_empty() {
                out["users"] = secrets.users.into();
            }
            out
        }
        "ruleWarnings" => kind.rule_warnings(&target).into(),
        "openingMessage" => kind.opening_message(&target, None).into(),
        "record" => kind.record(&opened(target), &record_ctx(&none, a[1] == true)).into(),
        "tunnelTo" => kind.tunnel_to(&target, &none).unwrap_or_else(|e| e).into(),
        "tunnelChecksCertificate" => kind.tunnel_checks_certificate(&target).into(),
        "hiddenNow" => kind.hidden_now(&opened(target)).into(),
        "valueProblem" => kind.value_problem(&target, &env(&a[1]), false).into(),
        "hiddenForms" => kind.hidden_forms(&target, &env(&a[1])).into(),
        "agentSection" => kind.agent_section(&target).into(),
        "decide" => kind.decide(&target, &a[1], &none).to_json(),
        other => panic!("no function {other}"),
    }
}

/// Lists whose order is that of an object in Node and by name in `Env`: the same texts in any order.
fn in_any_order(function: &str, value: Value) -> Value {
    if function != "hiddenForms" {
        return value;
    }
    let mut list = texts(&value);
    list.sort();
    list.into()
}

fn check(kind: &dyn Kind, name: &str) {
    let mut counts: BTreeMap<String, (usize, usize, usize)> = BTreeMap::new();
    let mut wrong: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for file in files(name) {
        for line in BufReader::new(file).lines() {
            let line = js::parse_lossy(&line.expect("a line")).expect("JSON");
            let function = line["f"].as_str().unwrap_or_default().to_owned();
            let count = counts.entry(function.clone()).or_default();
            count.0 += 1;
            // A text that `js::parse` refuses never becomes a target.
            let args: Result<Vec<Value>, _> = texts(&line["a"]).iter().map(|a| js::parse(a)).collect();
            let Ok(args) = args else {
                count.2 += 1;
                continue;
            };
            let got = answer(kind, &function, &args);
            let want = line
                .get("r")
                .and_then(Value::as_str)
                .map(|r| js::parse_lossy(r).expect("JSON"));
            // What a hand can edit: no panic, and nothing is allowed that Node refuses.
            let edited = line["b"] == true;
            let fault = match want {
                Some(want) if edited => function == "decide" && got["allowed"] == true && want["allowed"] != true,
                // Node throws: nothing is accepted and nothing allowed.
                None => {
                    count.1 += 1;
                    match function.as_str() {
                        // With the very text of Node.
                        "validate" => got.get("refused") != line.get("x"),
                        "decide" => got["allowed"] == true,
                        _ => false,
                    }
                }
                Some(want) => {
                    let got = js::stringify(&in_any_order(&function, answers::in_node_words(got.clone())));
                    got != js::stringify(&in_any_order(&function, want))
                }
            };
            let found = wrong.entry(function.clone()).or_default();
            if fault && found.len() < 3 {
                found.push(format!(
                    "{function} {}\n  node {}\n  rust {}",
                    js::stringify(&line["a"]),
                    line.get("r")
                        .or(line.get("x"))
                        .and_then(Value::as_str)
                        .unwrap_or_default(),
                    js::stringify(&got)
                ));
            }
        }
    }
    for (function, (calls, thrown, unread)) in &counts {
        println!("{name} {function}: {calls} calls, {thrown} where Node throws, {unread} not read here");
    }
    let wrong: Vec<String> = wrong.into_values().flatten().collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(counts.contains_key("validate"));
}

#[test]
fn http_targets_as_node() {
    check(&Http, "http");
}

#[test]
fn elasticsearch_targets_as_node() {
    check(&ELASTICSEARCH, "elasticsearch");
}

#[test]
fn rabbitmq_targets_as_node() {
    check(&RABBITMQ, "rabbitmq");
}
