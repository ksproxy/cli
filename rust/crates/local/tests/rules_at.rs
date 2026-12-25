//! test/rules-at-kinds.test.js: the `ruleAt` of a call entry from the marked decision of the kind, as the core makes
//! it. allow[N] and block[N] are places in the target's own lists, and marking changes no decision.

mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

use ksp_base::traits::Kind;
use ksp_base::{Env, allowlist, js, rules_id};
use ksp_local::LocalKind;
use serde_json::{Value, json};

fn rule_at(kind: &dyn Kind, target: &Value, input: &Value, env: &Env) -> String {
    let entry = target.as_object().expect("a target");
    let mut marked = allowlist::marked(|| kind.decide(entry, input, env).to_json());
    let at = rules_id::rule_at_of(&marked, &target["allow"]);
    marked.as_object_mut().expect("a decision").shift_remove("trace");
    let plain = kind.decide(entry, input, env).to_json();
    assert_eq!(
        js::stringify(&marked),
        js::stringify(&plain),
        "marking changes no decision"
    );
    at.expect("a place")
}

#[test]
fn the_place_is_in_allow_not_in_the_usable_rules_and_programs_and_reader() {
    let base = std::env::temp_dir().join(format!("ksp-rules-at-{}", tmp_names::tag()));
    for folder in ["work", "st", "cfg", "home"] {
        std::fs::create_dir_all(base.join(folder)).expect("a folder");
    }
    let base = std::fs::canonicalize(&base).expect("its real path");
    let at = |folder: &str| format!("{}/{folder}", base.display());
    let env = Env::from([
        ("KSPROXY_STATE_DIR".to_owned(), at("st")),
        ("KSPROXY_CONFIG_DIR".to_owned(), at("cfg")),
        ("HOME".to_owned(), at("home")),
    ]);
    let target = json!({
        "kind": "local", "name": "infra", "cwd": at("work"), "allow": ["* --version", "make plan", "git status"],
        "protected": [], "paths": ["."], "listedPrograms": ["cat"],
    });
    let place = |line: &str| rule_at(&LocalKind, &target, &json!(line), &env);
    assert_eq!(place("git status"), "allow[2]");
    assert_eq!(place("cat x"), "programs");
    assert_eq!(place("make plan\u{1}"), "reader");
    assert_eq!(place("make apply"), "none");
    std::fs::remove_dir_all(&base).expect("removed");
}
