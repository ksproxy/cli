//! The redis kind against the Node version on calls made at random (random/redis.mjs), with targets of broken and
//! wrong types: never a call that is allowed here and refused there. A small file of them stands in random/;
//! KSPROXY_RANDOM names a folder with larger ones:
//!
//! ```bash
//! node tests/random/redis.mjs /tmp/r/redis-kind-1.jsonl seed-1 100000
//! KSPROXY_RANDOM=/tmp/r cargo test --release -p ksp-data --test redis_random -- --nocapture
//! ```

use ksp_base::{allowlist, js};
use serde_json::{Value, json};

mod common;
mod redis_calls;
use common::{lines, random_files, text};
use redis_calls::call;

fn rules(value: Option<&Value>) -> bool {
    value
        .and_then(Value::as_array)
        .is_some_and(|list| list.iter().all(Value::is_string))
}

/// Whether the lists of the target are what an inventory gives: where they are not, only a refusal is asked of a
/// decision, and nothing of a text that shows them.
fn whole(target: &Value) -> bool {
    let allow = target["allow"] == "any" || rules(target.get("allow"));
    allow && target.get("block").is_none_or(|block| rules(Some(block)))
}

/// The names of variables are texts here; a target that holds something else names none, but for `uriEnv`, whose
/// value names the variable as JavaScript writes it.
fn only_names(target: &Value, named: &Value) -> Value {
    let mut out = named.clone();
    if let Some(name) = target.get("uriEnv")
        && let Some(first) = out.pointer_mut("/env/0")
    {
        *first = js::to_text(name).into();
    }
    for key in ["env", "users"] {
        if let Some(list) = out.get_mut(key).and_then(Value::as_array_mut) {
            list.retain(Value::is_string);
            if key == "users" && list.is_empty() {
                out.as_object_mut().map(|o| o.shift_remove("users"));
            }
        }
    }
    out
}

#[test]
fn random_calls_of_the_kind_answer_as_node() {
    let (mut count, mut stricter, mut unread) = (0, 0, 0);
    let mut wrong = Vec::new();
    for file in random_files("redis-kind") {
        for line in lines(&file) {
            count += 1;
            let case = js::parse(&line).expect("JSON");
            let function = text(&case["f"]);
            let mut args: Vec<Value> = case["raw"]
                .as_array()
                .expect("the arguments")
                .iter()
                .map(|a| js::parse(text(a)).expect("JSON"))
                .collect();
            let target = args[0].clone();
            args = match function {
                "validate" => vec![
                    target.clone(),
                    "redis \"c\"".into(),
                    json!({ "reviewers": { "r1": { "baseUrl": "http://127.0.0.1:1/v1", "model": "m" } } }),
                ],
                "record" => vec![json!({ "target": target }), json!({ "reviewed": args[2] })],
                _ => args,
            };
            let run = || call(function, &args);
            let got = if case["marked"] == true {
                allowlist::marked(run)
            } else {
                run()
            };
            let want = case.get("want").map(|want| match function {
                "secrets" => only_names(&target, want),
                _ => want.clone(),
            });
            let same = match (&got, &want) {
                (Ok(got), Some(want)) => js::stringify(got) == js::stringify(want),
                (Err(message), None) => case["threw"] == json!(message),
                _ => false,
            };
            if same {
                continue;
            }
            // A host that is no text names no server: Node writes it into the address when it is a list.
            if function == "tunnelTo"
                && !target["host"].is_string()
                && got.as_ref().is_ok_and(|g| g["error"].is_string())
            {
                stricter += 1;
                continue;
            }
            // Where a list of a target is not one, Node goes on with what it holds, or throws: a call must then be
            // refused here, and the texts may differ.
            let loose = function != "validate" && (!whole(&target) || want.is_none());
            match &got {
                Ok(got) if function == "decide" && got["allowed"] == false && loose => stricter += 1,
                _ if function != "decide" && loose => unread += 1,
                _ => wrong.push(format!("{line}\n  Rust: {got:?}")),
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
