//! `decide` and `validate` against the Node version on calls made at random (random/make.mjs): never a call that is
//! allowed here and refused there. A small file of them stands in random/; KSPROXY_RANDOM names a folder with larger
//! ones:
//!
//! ```bash
//! node random/make.mjs /tmp/random/1.jsonl seed-1 100000
//! KSPROXY_RANDOM=/tmp/random cargo test --release -p ksp-local --test random -- --nocapture
//! ```

use ksp_base::traits::{Kind, ValidateCtx};
use ksp_base::{Env, Object, allowlist, js};
use ksp_local::LocalKind;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

mod common;
use common::{Scratch, decision};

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

fn build(folder: &Value, scratch: &Scratch) {
    let texts = |key: &str| folder[key].as_array().expect("a list").iter();
    for dir in texts("dirs") {
        scratch.dir(dir.as_str().expect("a folder"));
    }
    for file in texts("files") {
        scratch.file(file.as_str().expect("a file"), "x\n");
    }
    for link in texts("links") {
        let to = link[1].as_str().expect("an end").replace("@B", &scratch.path);
        scratch.link(&to, link[0].as_str().expect("a link"));
    }
}

#[test]
fn random_calls_answer_as_node() {
    let mut count = 0;
    let mut stricter = 0;
    let mut wrong = Vec::new();
    for (n, file) in files().iter().enumerate() {
        let text = fs::read_to_string(file).expect("the calls");
        let mut lines = text.lines();
        let scratch = Scratch::new(&format!("random-{n}"));
        let head = js::parse(lines.next().expect("the folder line")).expect("JSON");
        build(&head["folder"], &scratch);
        let here = |text: &str| js::parse(&text.replace("@B", &scratch.path)).expect("JSON");
        for line in lines {
            count += 1;
            let case = js::parse(line).expect("JSON");
            let raw: Vec<Value> = case["raw"]
                .as_array()
                .expect("the arguments")
                .iter()
                .map(|a| here(a.as_str().expect("a text")))
                .collect();
            let object = |v: &Value| -> Object { v.as_object().cloned().unwrap_or_default() };
            let got = if case["f"] == "validate" {
                let reviewers = Object::new();
                let mut seen_ports = BTreeSet::new();
                let mut ctx = ValidateCtx {
                    reviewers: &reviewers,
                    seen_ports: &mut seen_ports,
                };
                match LocalKind.validate(&object(&raw[0]), "local \"infra\"", &mut ctx) {
                    Ok(target) => Ok(Value::Object(target)),
                    Err(e) => Err(e.0),
                }
            } else {
                let mut env = Env::new();
                for (name, value) in object(&raw[2]) {
                    env.insert(name, value.as_str().expect("a text").to_owned());
                }
                let run = || LocalKind.decide(&object(&raw[0]), &raw[1], &env);
                Ok(decision(if case["marked"] == true {
                    allowlist::marked(run)
                } else {
                    run()
                }))
            };
            let got = match got {
                Ok(value) => js::parse(&js::stringify(&value).replace(&scratch.path, "@B")).expect("JSON"),
                Err(message) => json!({ "threw": message.replace(&scratch.path, "@B") }),
            };
            // Node takes the folder that it runs in for an empty `cwd`; here such a target allows nothing
            // (DIFFERENCES.md).
            let want = case
                .get("want")
                .filter(|_| raw[0]["cwd"] != "" || case["f"] == "validate");
            let same = match want {
                Some(want) => js::stringify(&got) == js::stringify(want),
                // Where Node throws, the call must be refused here.
                None if case["f"] == "decide" => {
                    stricter += 1;
                    got["allowed"] == false
                }
                None => got["threw"] == case["threw"],
            };
            if !same {
                wrong.push(format!("{line}\n  Rust: {}", js::stringify(&got)));
            }
        }
    }
    println!("{count} calls, {stricter} where only a refusal is asked");
    assert!(
        wrong.is_empty(),
        "{} of {count} differ; the first:\n{}",
        wrong.len(),
        wrong.iter().take(5).cloned().collect::<Vec<_>>().join("\n")
    );
    assert!(count > 1000, "too few calls: {count}");
}
