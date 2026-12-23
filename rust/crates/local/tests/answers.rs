//! The recorded answers of the Node version for src/kinds/local/index.js and scope.js.

use ksp_base::answers::{self, Thrown};
use ksp_base::{Env, allowlist};
use ksp_local::scope;
use serde_json::{Value, json};

mod common;
use common::{call, data_volume_misses_tmp, decide_on, node_ran_out_of_time, object, text, texts};

/// Recorded on Linux, where `/tmp` is a folder: a folder spelled `/System/Volumes/Data/tmp/...` allows the words in
/// it. Where the spelling misses the link that `/tmp` is, Node refuses them as outside the folder, and so must this
/// (cases/data-volume.mjs prints what Node answers on a machine).
fn without_the_link_of_tmp(target: &Value, command: &Value, got: Value) -> Value {
    let words = ["a.txt", "./missing.txt", "sub/b.txt"];
    let word = text(command).strip_prefix("cat ").filter(|word| words.contains(word));
    let spelled = text(&target["cwd"]).starts_with("/System/Volumes/Data/tmp/");
    let Some(word) = word.filter(|_| spelled && data_volume_misses_tmp()) else {
        return got;
    };
    let outside = json!({
        "allowed": false,
        "reason": format!("the argument {word} points outside this target's folder"),
        "short": "outside the folder",
    });
    assert_eq!(got, outside);
    json!({ "allowed": true, "rule": "cat *", "argv": ["cat", word] })
}

#[test]
fn decide_answers_as_node() {
    answers::check_marked("kinds.local.index", "default.decide", |a, marking| {
        // A target that is no object cannot reach `decide`: its type rules it out.
        if a[0].is_null() {
            return Err("Cannot read properties of null (reading 'allow')".into());
        }
        // Node takes the environment of the process when none is given.
        let env = a.get(2).map_or_else(Env::from_process, common::env);
        let run = || decide_on(&a[0], &a[1], &env, a.get(3).unwrap_or(&Value::Null));
        let got = if marking { allowlist::marked(run) } else { run() };
        Ok(without_the_link_of_tmp(
            &a[0],
            &a[1],
            node_ran_out_of_time(&a[0], &a[1], got),
        ))
    });
}

fn check(function: &str, arguments: impl Fn(&[Value]) -> Vec<Value>) {
    let port = |a: &mut [Value]| call(function, &arguments(a)).map_err(Thrown::from);
    answers::check_in_real_tmp("kinds.local.index", &format!("default.{function}"), port);
}

#[test]
fn the_other_functions_of_the_kind_answer_as_node() {
    for function in [
        "validate",
        "agentSection",
        "openingMessage",
        "ruleWarnings",
        "reviewServerCheck",
        "scrubDirs",
        "command",
        "forCheck",
        "wordPlaces",
    ] {
        check(function, <[Value]>::to_vec);
    }
    // These get the opened target, of which the call takes the target.
    check("count", |a| vec![a[0].clone()]);
    check("downMessage", |a| a[..2].to_vec());
    check("record", |a| vec![a[0]["target"].clone(), a[1].clone()]);
    check("doctor", |a| vec![a[0]["target"].clone(), a[1].clone()]);
}

#[test]
fn scope_answers_as_node() {
    answers::check("kinds.local.scope", "programNames", |a| {
        Ok(json!(scope::program_names(text(&a[0]))))
    });
    answers::check("kinds.local.scope", "actingPrograms", |a| {
        Ok(json!(scope::acting_programs(&texts(&a[0]))))
    });
    answers::check("kinds.local.scope", "argumentValues", |a| {
        Ok(json!(scope::argument_values(text(&a[0]))))
    });
    answers::check("kinds.local.scope", "programsOf", |a| {
        let paths = a[1].as_array().map(|_| texts(&a[1]));
        Ok(json!(scope::programs_of(&object(&a[0]), paths.as_deref())))
    });
    answers::check("kinds.local.scope", "sedScripts", |a| {
        let args = texts(&a[0]);
        Ok(match scope::sed_scripts(&args) {
            None => Value::Null,
            Some(scripts) => scripts
                .into_iter()
                .map(|s| s.map_or_else(answers::undefined, Value::from))
                .collect(),
        })
    });
    answers::check("kinds.local.scope", "sedScriptRefused", |a| {
        Ok(scope::sed_script_refused(a[0].as_str()).into())
    });
}
