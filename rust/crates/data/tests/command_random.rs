//! The command kind against the Node version on calls made at random (random/command.mjs), with targets of broken and
//! wrong types and words that name files in and around the state folder: never a call that is allowed here and refused
//! there. A small file of them stands in random/; KSPROXY_RANDOM names a folder with larger ones:
//!
//! ```bash
//! node tests/random/command.mjs /tmp/r/command-1.jsonl seed-1 100000
//! KSPROXY_RANDOM=/tmp/r cargo test --release -p ksp-data --test command_random -- --nocapture
//! ```

// Recorded on Linux: another system resolves the folders, and compares their names, in its own way.
#![cfg(target_os = "linux")]

use ksp_base::{allowlist, js, paths};
use serde_json::{Value, json};

mod command_calls;
mod common;
use command_calls::call;
use common::{Scratch, lines, random_files, text};

fn build(folder: &Value, scratch: &Scratch) {
    let list = |key: &str| folder[key].as_array().expect("a list").clone();
    for dir in list("dirs") {
        scratch.dir(text(&dir));
    }
    for file in list("files") {
        scratch.file(text(&file), "x\n", 0o644);
    }
    for link in list("links") {
        scratch.link(&text(&link[1]).replace("@B", &scratch.path), text(&link[0]));
    }
}

fn rules(value: Option<&Value>) -> bool {
    value
        .and_then(Value::as_array)
        .is_some_and(|list| list.iter().all(Value::is_string))
}

/// Whether the lists of the target are what an inventory gives: where they are not, only a refusal is asked of a
/// decision, and nothing of a text that shows them.
fn whole(target: &Value) -> bool {
    let allow = target["allow"] == "any" || rules(target.get("allow"));
    let texts = |key: &str| target.get(key).is_none_or(|v| rules(Some(v)));
    let object = |key: &str| target.get(key).is_none_or(Value::is_object);
    allow && texts("block") && texts("args") && object("env") && object("plainEnv")
}

#[test]
fn random_calls_of_the_kind_answer_as_node() {
    let (mut count, mut stricter, mut unread, mut urls) = (0, 0, 0, 0);
    let mut wrong = Vec::new();
    for (n, file) in random_files("command").iter().enumerate() {
        let all = lines(file);
        let head = js::parse(&all[0]).expect("JSON");
        let length = usize::try_from(head["length"].as_u64().expect("a length")).expect("a length");
        let scratch = Scratch::sized(n, length);
        assert_eq!(
            scratch.path.len(),
            length,
            "the temporary folder is too long for this file"
        );
        build(&head["folder"], &scratch);
        let here = |text: &str| js::parse(&text.replace("@B", &scratch.path)).expect("JSON");
        let back = |value: &Value| js::stringify(value).replace(&scratch.path, "@B");
        for line in &all[1..] {
            count += 1;
            let case = js::parse(line).expect("JSON");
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
                    "command \"c\"".into(),
                    json!({ "reviewers": { "r1": { "baseUrl": "http://127.0.0.1:1/v1", "model": "m" } } }),
                ],
                "record" => vec![
                    json!({ "target": target, "program": "/usr/bin/x" }),
                    json!({ "reviewed": raw[2], "env": {} }),
                ],
                _ => raw,
            };
            let run = || call(function, &args);
            let got = if case["marked"] == true {
                allowlist::marked(run)
            } else {
                run()
            };
            // `~/` is under the home of this process; Node had one in the scratch folder.
            let home = paths::home_dir().expect("a home folder");
            let tilde = function == "validate" && case["raw"][0].as_str().is_some_and(|raw| raw.contains("~/"));
            let back = |value: &Value| {
                let text = back(value);
                if !tilde {
                    return text;
                }
                let under = text.replace(&format!("{home}/"), "@B/home/");
                under.replace(&format!("\"{home}\""), "\"@B/home\"")
            };
            // A variable that a broken env names by something else than a text names none.
            let want = case.get("want").map(|want| {
                let mut want = want.clone();
                if function == "secrets"
                    && let Some(list) = want.get_mut("env").and_then(Value::as_array_mut)
                {
                    list.retain(Value::is_string);
                }
                want
            });
            let same = match (&got, &want) {
                (Ok(got), Some(want)) => back(got) == js::stringify(want),
                (Err(message), None) => case["threw"] == json!(message.replace(&scratch.path, "@B")),
                _ => false,
            };
            if same {
                continue;
            }
            // A host of a `file:` URL that Node cannot read is skipped by Node, and checked as a path here
            // (DIFFERENCES.md): such a word is refused here, where Node may refuse another one, or none.
            let odd_host = case["raw"][1]
                .as_str()
                .is_some_and(|raw| raw.contains("file:") && raw.contains('%'));
            if odd_host
                && function == "decide"
                && got
                    .as_ref()
                    .is_ok_and(|got| got["allowed"] == false && got["short"] == "ksproxy files")
            {
                urls += 1;
                continue;
            }
            let loose = function != "validate" && (!whole(&target) || want.is_none());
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
    println!("{urls} refused here over the host of a file: URL");
    assert!(
        wrong.is_empty(),
        "{} of {count} differ; the first:\n{}",
        wrong.len(),
        wrong.iter().take(5).cloned().collect::<Vec<_>>().join("\n")
    );
    assert!(count > 1000, "too few calls: {count}");
}
