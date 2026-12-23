//! The kind against the Node version on calls made at random (random/make-calls.mjs), with targets that were edited by
//! hand among them: never a call that is allowed here and refused there. KSPROXY_RANDOM names a folder with larger files.

use ksp_base::{allowlist, answers, js, paths};
use serde_json::{Value, json};

mod common;
use common::{call, lines, none_differ, random_files, text};

/// The answer of Node for a call that it gave up on after 100 ms can be another one here (DIFFERENCES.md).
fn ran_out_of_time(want: &Value) -> bool {
    let reason = text(&want["reason"]);
    reason.contains("took longer than 100 ms") || reason.contains("was too slow on this command")
}

#[test]
fn random_calls_answer_as_node() {
    let (mut count, mut threw, mut slow, mut allowed, mut wrong) = (0, 0, 0, 0, Vec::new());
    let home = paths::home_dir().expect("a home folder");
    for case in random_files("calls").iter().flat_map(|file| lines(file)) {
        count += 1;
        let function = text(&case["f"]);
        let raw = case["raw"].as_array().expect("the arguments");
        let args: Vec<Value> = raw.iter().map(|a| js::parse(text(a)).expect("JSON")).collect();
        let run = || call(function, &args);
        let got = if case["marked"] == true {
            allowlist::marked(run)
        } else {
            run()
        };
        let want = case
            .get("want")
            .map(|want| js::parse(&js::stringify(want).replace("/home/of/node", &home)).expect("JSON"));
        // A list of rules that is a text: Node takes each of its characters for a rule, here it allows nothing. A name
        // that is no text: Node starts no program with it either.
        let odd_list = function == "decide" && args[0]["allow"].as_str().is_some_and(|allow| allow != "any");
        let odd_name = function == "command" && !args[0]["name"].is_string();
        let same = match (&want, &got) {
            (Some(want), Ok(got)) if odd_list => got["allowed"] == false || js::stringify(got) == js::stringify(want),
            (_, Err(_)) if odd_name => true,
            (Some(want), Ok(got)) if function == "decide" && ran_out_of_time(want) => {
                slow += 1;
                got["allowed"] == false || text(&want["reason"]).starts_with("blocked")
            }
            (Some(want), Ok(got)) => {
                allowed += usize::from(want["allowed"] == true);
                js::stringify(&answers::in_node_words(got.clone())) == js::stringify(want)
            }
            // Where Node throws, a call is refused here, and a text is given for the notes and the warnings.
            (None, Ok(got)) => {
                threw += 1;
                match function {
                    "decide" => got["allowed"] == false,
                    "agentSection" | "ruleWarnings" | "checkExtra" | "sessionFiles" => true,
                    _ => false,
                }
            }
            (None, Err(message)) => case["threw"] == json!(message),
            (Some(_), Err(_)) => false,
        };
        if !same {
            wrong.push(format!("{}\n  Rust: {got:?}", js::stringify(&case)));
        }
    }
    println!("{allowed} allowed, {threw} where Node throws, {slow} too slow for Node");
    none_differ(count, &wrong);
    assert!(count > 1000 && allowed > 200, "too few: {count}, {allowed} allowed");
}
