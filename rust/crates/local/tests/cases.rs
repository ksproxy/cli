//! The cases of the JavaScript tests of the kind local, one test or more for each; CASES.md says which covers which.

use ksp_base::traits::Kind;
use ksp_base::{Env, Object};
use ksp_local::LocalKind;
use serde_json::{Value, json};

mod common;
use common::{Scratch, decision};

fn object(value: Value) -> Object {
    value.as_object().cloned().expect("an object")
}

fn state_env(scratch: &Scratch) -> Env {
    let mut env = Env::new();
    env.insert("KSPROXY_STATE_DIR".into(), scratch.at("st"));
    env.insert("KSPROXY_CONFIG_DIR".into(), scratch.at("cfg"));
    env
}

fn decide(target: &Value, command: impl Into<Value>, env: &Env) -> Value {
    decision(LocalKind.decide(&object(target.clone()), &command.into(), env))
}

// Found by the random calls: an edited session.
#[test]
fn a_target_without_a_folder_allows_nothing() {
    let scratch = Scratch::new("no-folder");
    let env = state_env(&scratch);
    for cwd in [json!(null), json!(""), json!(5), json!(["/srv"]), json!({"a": 1})] {
        let target = json!({"name": "infra", "cwd": cwd, "allow": ["uptime"], "protected": []});
        let got = decide(&target, "uptime", &env);
        assert_eq!(got["allowed"], false, "{cwd}");
        assert_eq!(got["short"], "folder not allowed", "{cwd}");
    }
    let got = decide(&json!({"name": "infra", "allow": ["uptime"]}), "uptime", &env);
    assert_eq!(got["short"], "folder not allowed");
}
