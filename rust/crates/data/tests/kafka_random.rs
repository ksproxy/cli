//! The kafka kind against the Node version on calls made at random (random/kafka.mjs), with targets of broken and
//! wrong types and client files made at random: never a call that is allowed here and refused there. A small file of
//! them stands in random/; KSPROXY_RANDOM names a folder with larger ones:
//!
//! ```bash
//! node tests/random/kafka.mjs /tmp/r/kafka-1.jsonl seed-1 100000
//! KSPROXY_RANDOM=/tmp/r cargo test --release -p ksp-data --test kafka_random -- --nocapture
//! ```

// Recorded on Linux: another system resolves the folders, and compares their names, in its own way.
#![cfg(target_os = "linux")]

use ksp_base::{allowlist, js, paths};
use serde_json::{Value, json};

mod common;
mod kafka_calls;
use common::{Scratch, lines, random_files, text};
use kafka_calls::call;

fn rules(value: Option<&Value>) -> bool {
    value
        .and_then(Value::as_array)
        .is_some_and(|list| list.iter().all(Value::is_string))
}

/// Whether the fields of the target are what an inventory and an open give: where they are not, only a refusal is asked
/// of a decision, and nothing of a text that shows them.
fn whole(target: &Value) -> bool {
    let text = |key: &str| target.get(key).is_some_and(Value::is_string);
    let path = |key: &str| target.get(key).is_some_and(|v| v.is_string() || v.is_null());
    rules(target.get("allow"))
        && target.get("block").is_none_or(|block| rules(Some(block)))
        && target["programs"].is_object()
        && text("bootstrap")
        && path("clientConfig")
        && path("binDir")
}

#[test]
fn random_calls_of_the_kind_answer_as_node() {
    let (mut count, mut stricter, mut unread) = (0, 0, 0);
    let mut wrong = Vec::new();
    for (n, file) in random_files("kafka").iter().enumerate() {
        let all = lines(file);
        let head = js::parse(&all[0]).expect("JSON");
        let length = usize::try_from(head["length"].as_u64().expect("a length")).expect("a length");
        let scratch = Scratch::sized(n, length);
        assert_eq!(
            scratch.path.len(),
            length,
            "the temporary folder is too long for this file"
        );
        scratch.dir("bin");
        for bin in head["folder"]["bins"].as_array().expect("the programs") {
            scratch.file(text(bin), "#!/bin/sh\n", 0o755);
        }
        let here = |text: &str| js::parse(&text.replace("@B", &scratch.path)).expect("JSON");
        let back = |value: &Value| js::stringify(value).replace(&scratch.path, "@B");
        for line in &all[1..] {
            count += 1;
            // An escape of a client file can leave half a pair in what Node gives: U+FFFD here (DIFFERENCES.md).
            let case = js::parse_lossy(line).expect("JSON");
            let function = text(&case["f"]);
            let raw: Vec<Value> = case["raw"]
                .as_array()
                .expect("the arguments")
                .iter()
                .map(|a| here(text(a)))
                .collect();
            let target = raw[0].clone();
            let args = match function {
                "validate" => vec![
                    target.clone(),
                    "kafka \"k\"".into(),
                    json!({ "reviewers": { "r1": { "baseUrl": "http://127.0.0.1:1/v1", "model": "m" } } }),
                ],
                "record" => vec![
                    json!({ "target": target, "programs": target.get("programs") }),
                    json!({ "reviewed": raw[1], "env": {} }),
                ],
                "forCheck" => vec![
                    target.clone(),
                    json!({ "env": { "KSPROXY_STATE_DIR": scratch.at("st"), "KSPROXY_CONFIG_DIR": scratch.at("cfg"),
                        "HOME": scratch.path, "PATH": scratch.at("bin") } }),
                ],
                "hiddenNow" => {
                    // The client file holds the text of the call, byte for byte.
                    std::fs::write(scratch.at("c.properties"), text(&raw[0])).expect("the client file");
                    vec![json!({ "target": { "clientConfig": scratch.at("c.properties") } })]
                }
                _ => raw,
            };
            let run = || call(function, &args);
            let got = if case["marked"] == true {
                allowlist::marked(run)
            } else {
                run()
            };
            // A record of a target without the field: the JavaScript gives no `programs`.
            let got = got.map(|mut got| {
                if function == "record" && target.get("programs").is_none() {
                    got.as_object_mut().map(|o| o.shift_remove("programs"));
                }
                got
            });
            // `~/` is under the home of this process; Node had one in the scratch folder.
            let tilde = function == "validate" && case["raw"][0].as_str().is_some_and(|raw| raw.contains('~'));
            let home = paths::home_dir().expect("a home folder");
            let back = |value: &Value| {
                let text = back(value);
                if !tilde {
                    return text;
                }
                let under = text.replace(&format!("{home}/"), "@B/home/");
                under.replace(&format!("\"{home}\""), "\"@B/home\"")
            };
            let want = case.get("want");
            let same = match (&got, want) {
                (Ok(got), Some(want)) => back(got) == js::stringify(want),
                (Err(message), None) => case["threw"] == json!(message.replace(&scratch.path, "@B")),
                _ => false,
            };
            if same {
                continue;
            }
            let loose = !matches!(function, "validate" | "hiddenNow") && (!whole(&target) || want.is_none());
            match &got {
                Ok(got) if function == "decide" && got["allowed"] == false && loose => stricter += 1,
                _ if function != "decide" && loose => unread += 1,
                _ => wrong.push(format!(
                    "{line}\n  Rust: {}",
                    got.as_ref().map_or_else(Clone::clone, back)
                )),
            }
        }
    }
    println!("{count} calls; broken targets: {stricter} only refused here, {unread} texts not compared");
    assert!(
        wrong.is_empty(),
        "{} of {count} differ; the first:\n{}",
        wrong.len(),
        wrong.iter().take(5).cloned().collect::<Vec<_>>().join("\n")
    );
    assert!(count > 1000, "too few calls: {count}");
}
