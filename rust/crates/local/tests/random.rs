//! `decide`, `validate` and the folder rules against the Node version on calls made at random (random/make.mjs): never a call that is
//! allowed here and refused there. A small file of them stands in random/; KSPROXY_RANDOM names a folder with larger
//! ones:
//!
//! ```bash
//! node random/make.mjs /tmp/random/1.jsonl seed-1 100000
//! KSPROXY_RANDOM=/tmp/random cargo test --release -p ksp-local --test random -- --nocapture
//! ```
//!
//! What differs between systems is compared on the system itself: `random/system.sh`.

#![allow(unsafe_code)]

use ksp_base::{allowlist, js};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;

mod common;
use common::{Scratch, call, decide_on};

fn files() -> Vec<PathBuf> {
    match std::env::var_os("KSPROXY_RANDOM") {
        Some(dir) => fs::read_dir(dir)
            .expect("the folder")
            .map(|entry| entry.expect("a file").path())
            .collect(),
        None => vec![PathBuf::from(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/random/calls.jsonl"
        ))],
    }
}

/// The names of the spellings of the folder (random/make.mjs) and what they stand for, the longest first.
fn spellings(scratch: &Scratch) -> [(&'static str, String); 4] {
    let data = "/System/Volumes/Data";
    let by_tmp = match scratch.path.strip_prefix("/private/tmp/") {
        Some(rest) => format!("/tmp/{rest}"),
        None => scratch.path.clone(),
    };
    [
        ("@E", format!("{data}{by_tmp}")),
        ("@D", format!("{data}{}", scratch.path)),
        ("@B", scratch.path.clone()),
        ("@T", by_tmp),
    ]
}

fn here(text: &str, scratch: &Scratch) -> String {
    let spell = |text: String, (name, at): &(&str, String)| text.replace(name, at);
    spellings(scratch).iter().fold(text.to_owned(), spell)
}

fn back(text: &str, scratch: &Scratch) -> String {
    let name = |text: String, (name, at): &(&str, String)| text.replace(at.as_str(), name);
    spellings(scratch).iter().fold(text.to_owned(), name)
}

fn build(folder: &Value, scratch: &Scratch) {
    let texts = |key: &str| folder[key].as_array().expect("a list").iter();
    for dir in texts("dirs") {
        scratch.dir(dir.as_str().expect("a folder"));
    }
    for file in texts("files") {
        scratch.file(file.as_str().expect("a file"), "x\n");
    }
    for link in texts("links") {
        let to = here(link[1].as_str().expect("an end"), scratch);
        scratch.link(&to, link[0].as_str().expect("a link"));
    }
}

/// Whether the answer here lets an agent read or run more than the answer of Node does.
fn looser(function: &str, node: Option<&Value>, got: &Value) -> bool {
    let texts = |v: &Value| -> BTreeSet<String> {
        let list = v.as_array().map(Vec::as_slice).unwrap_or_default();
        list.iter().map(js::stringify).collect()
    };
    let Some(node) = node else {
        return got["allowed"] == true || got["ok"] == true || got.get("target").is_some();
    };
    match function {
        "decide" => got["allowed"] == true && (node["allowed"] != true || got["argv"] != node["argv"]),
        "open" => got["ok"] == true && node["ok"] != true,
        "forCheck" => got.get("target").is_some() && node.get("target").is_none(),
        // A protected path that is missing, or a folder of PATH that Node drops.
        "record" => {
            let path = |v: &Value| -> BTreeSet<String> {
                let path = v["path"].as_str().unwrap_or_default();
                path.split(':').map(str::to_owned).collect()
            };
            !texts(&node["protected"]).is_subset(&texts(&got["protected"])) || !path(got).is_subset(&path(node))
        }
        _ => false,
    }
}

#[test]
fn random_calls_answer_as_node() {
    let mut count = 0;
    let mut stricter = 0;
    let mut kinds: BTreeMap<(String, bool), (usize, Vec<String>)> = BTreeMap::new();
    let files = files();
    let scratches: Vec<Scratch> = (0..files.len()).map(|n| Scratch::new(&format!("random-{n}"))).collect();
    for (file, scratch) in files.iter().zip(&scratches) {
        let text = fs::read_to_string(file).expect("the calls");
        let mut lines = text.lines();
        let head = js::parse(lines.next().expect("the folder line")).expect("JSON");
        build(&head["folder"], scratch);
        let platform = head["platform"].clone();
        // SAFETY: the one test of this program, which starts no thread, so nothing reads the environment meanwhile.
        unsafe { std::env::set_var("HOME", scratch.at("home")) };
        for line in lines {
            count += 1;
            let case = js::parse(line).expect("JSON");
            let function = case["f"].as_str().expect("a function").to_owned();
            let raw: Vec<Value> = case["raw"]
                .as_array()
                .expect("the arguments")
                .iter()
                .map(|a| js::parse(&here(a.as_str().expect("a text"), scratch)).expect("JSON"))
                .collect();
            let got = match function.as_str() {
                "validate" => {
                    let ctx = json!({ "reviewers": {} });
                    call("validate", &[raw[0].clone(), "local \"infra\"".into(), ctx])
                }
                "decide" => {
                    let env = common::env(&raw[2]);
                    let run = || decide_on(&raw[0], &raw[1], &env, &platform);
                    Ok(if case["marked"] == true {
                        allowlist::marked(run)
                    } else {
                        run()
                    })
                }
                other => call(other, &raw),
            };
            let got = match got {
                Ok(value) => js::parse(&back(&js::stringify(&value), scratch)).expect("JSON"),
                Err(message) => json!({ "threw": back(&message, scratch) }),
            };
            // Node takes the folder that it runs in for an empty `cwd`; here such a target allows nothing
            // (DIFFERENCES.md).
            let empty = function == "decide" && raw[0]["cwd"] == "";
            let want = case.get("want").filter(|_| !empty);
            let same = match want {
                Some(want) => js::stringify(&got) == js::stringify(want),
                // Where Node throws, the call must be refused here.
                None if function == "decide" => {
                    stricter += 1;
                    got["allowed"] == false
                }
                None => got["threw"] == case["threw"],
            };
            if !same {
                let found = kinds
                    .entry((function.clone(), looser(&function, want, &got)))
                    .or_default();
                found.0 += 1;
                if found.1.len() < 8 {
                    found.1.push(format!("{line}\n  here: {}", js::stringify(&got)));
                }
            }
        }
    }
    println!("{count} calls, {stricter} where only a refusal is asked");
    for ((function, looser), (differ, examples)) in &kinds {
        let how = if *looser { "LOOSER than Node" } else { "another answer" };
        println!("{function}: {differ} with {how}\n{}", examples.join("\n"));
    }
    assert!(kinds.is_empty(), "differences, listed above");
    assert!(count > 1000, "too few calls: {count}");
}
