//! The mongodb kind against the Node version on calls made at random (random/mongodb.mjs): documents in every spelling,
//! targets of broken and wrong types and connection strings. Never a call that is allowed here and refused there, and
//! what is sent is what Node sends. A small file of them stands in random/; KSPROXY_RANDOM names a folder with larger
//! ones:
//!
//! ```bash
//! node tests/random/mongodb.mjs /tmp/r/mongodb-1.jsonl seed-1 100000
//! KSPROXY_RANDOM=/tmp/r cargo test --release -p ksp-data --test mongodb_random -- --nocapture
//! ```

use ksp_base::traits::Kind;
use ksp_base::{allowlist, js};
use ksp_data::mongodb::MongodbKind;
use ksp_data::mongodb::document;
use serde_json::{Value, json};

mod common;
mod mongodb_calls;
use common::{env, lines, object, random_files, text};
use mongodb_calls::call;

fn rules(value: Option<&Value>) -> bool {
    value
        .and_then(Value::as_array)
        .is_some_and(|list| list.iter().all(Value::is_string))
}

/// Whether the lists of the target are what an inventory gives.
fn whole(target: &Value) -> bool {
    rules(target.get("allow")) && target.get("block").is_none_or(|block| rules(Some(block)))
}

/// What the connection string of a `uri` line gives.
fn of_uri(uri: &str) -> Value {
    let target = object(&json!({ "kind": "mongodb", "name": "m", "uriEnv": "U" }));
    let secrets = env(&json!({ "U": uri }));
    let pieces = document::uri_pieces(uri).map_or(Value::Null, |p| {
        json!({ "scheme": p.scheme, "auth": p.auth, "hosts": p.hosts, "path": p.path, "query": p.query, "fragment": p.fragment })
    });
    let to = MongodbKind.tunnel_to(&target, &secrets);
    let mut got = json!({
        "parts": document::password_parts(uri),
        "pieces": pieces,
        "hidden": MongodbKind.hidden_forms(&target, &secrets),
        "problem": MongodbKind.value_problem(&target, &secrets, false),
        "to": match &to {
            Ok(address) => json!(address),
            Err(error) => json!({ "error": error }),
        },
    });
    if to.is_ok() {
        got["through"] = json!(document::through_tunnel(uri, "127.0.0.1:50001"));
    }
    if !got["pieces"].is_null() {
        got["address"] = match document::service_address(uri) {
            Ok(address) => json!(address),
            Err(error) => json!({ "error": error }),
        };
    }
    got
}

#[test]
fn random_calls_of_the_kind_answer_as_node() {
    let (mut count, mut stricter, mut unread, mut allowed) = (0, 0, 0, 0);
    let mut wrong = Vec::new();
    let mut unparsed = Vec::new();
    for file in random_files("mongodb") {
        for line in lines(&file) {
            count += 1;
            // What Node gives can hold half a surrogate pair, where it cuts a text in two.
            let case = js::parse_lossy(&line).expect("JSON");
            let function = text(&case["f"]);
            let written = case["raw"].as_array().expect("the arguments").iter();
            // Text that this reader refuses (half a surrogate pair, DIFFERENCES.md) is refused as a whole.
            let Ok(raw) = written.map(|a| js::parse(text(a))).collect::<Result<Vec<Value>, _>>() else {
                unparsed.push(line.clone());
                continue;
            };
            let target = raw[0].clone();
            let got = if function == "uri" {
                Ok(of_uri(text(&target)))
            } else {
                let args = match function {
                    "validate" => vec![
                        target.clone(),
                        "mongodb \"m\"".into(),
                        json!({ "reviewers": { "r1": { "baseUrl": "http://127.0.0.1:1/v1", "model": "m" } } }),
                    ],
                    "record" => vec![
                        json!({ "target": target, "program": "/usr/bin/mongosh" }),
                        json!({ "reviewed": raw[1], "env": {} }),
                    ],
                    _ => raw.clone(),
                };
                let run = || call(function, &args);
                if case["marked"] == true {
                    allowlist::marked(run)
                } else {
                    run()
                }
            };
            let want = case.get("want").map(|want| {
                let mut want = want.clone();
                // A variable that a broken target names by something else than a text names none.
                if function == "secrets"
                    && let Some(list) = want.get_mut("env").and_then(Value::as_array_mut)
                {
                    list.retain(Value::is_string);
                }
                want
            });
            // A call that is null throws in Node, without a short text.
            let got = got.map(|mut got| {
                if function == "decide" && raw.get(1).is_some_and(Value::is_null) {
                    got.as_object_mut().map(|o| o.shift_remove("short"));
                }
                got
            });
            let same = match (&got, &want) {
                (Ok(got), Some(want)) => js::stringify(got) == js::stringify(want),
                (Err(message), None) => case["threw"] == json!(message),
                _ => false,
            };
            if same {
                if let Some(sent) = case.get("sent") {
                    allowed += 1;
                    let mut document = document::read_command(&raw[1]).expect("allowed");
                    document::bound_command(&mut document, case["timeout"].as_u64().expect("a time"));
                    if js::stringify(&document) != text(sent) {
                        wrong.push(format!("{line}\n  Rust sends: {}", js::stringify(&document)));
                    }
                }
                continue;
            }
            let loose = !matches!(function, "validate" | "uri") && (!whole(&target) || want.is_none());
            match &got {
                Ok(got) if function == "decide" && got["allowed"] == false && loose => stricter += 1,
                _ if function != "decide" && loose => unread += 1,
                _ => wrong.push(format!(
                    "{line}\n  Rust: {}",
                    got.as_ref().map_or_else(Clone::clone, js::stringify)
                )),
            }
        }
    }
    println!("{} not read here, the first: {:?}", unparsed.len(), unparsed.first());
    println!(
        "{count} calls, {allowed} sent; broken targets: {stricter} only refused here, {unread} texts not compared"
    );
    assert!(
        wrong.is_empty(),
        "{} of {count} differ; the first:\n{}",
        wrong.len(),
        wrong.iter().take(5).cloned().collect::<Vec<_>>().join("\n")
    );
    assert!(count > 1000, "too few calls: {count}");
}
