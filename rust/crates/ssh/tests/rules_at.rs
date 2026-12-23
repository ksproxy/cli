//! test/rules-at-kinds.test.js: the `ruleAt` of a call entry from the marked decision of the kind, as the core makes
//! it. allow[N] and block[N] are places in the target's own lists, and marking changes no decision.

use ksp_base::traits::Kind;
use ksp_base::{Env, allowlist, js, rules_id};
use ksp_ssh::SshKind;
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
fn allow_block_none_check_reader_and_any() {
    let target = json!({ "kind": "ssh", "name": "web1", "allow": ["uptime", "ls *"], "block": ["ls /root"] });
    let at = |target: &Value, line: &str| rule_at(&SshKind, target, &json!(line), &Env::new());
    assert_eq!(at(&target, "ls x"), "allow[1]");
    // A wildcard never takes a flag: no rule matches.
    assert_eq!(at(&target, "ls -la"), "none");
    assert_eq!(at(&target, "ls /root"), "block[0]");
    assert_eq!(at(&target, "df -h"), "none");
    assert_eq!(at(&target, "ls a$b"), "check allow[1]");
    assert_eq!(at(&target, "uptime\u{1}"), "reader");
    let mut any = target.clone();
    any["allow"] = "any".into();
    assert_eq!(at(&any, "whoami"), "any");
    // A target that is not usable as it is: refused before the rules, with no trace.
    any["jumps"] = json!([{ "host": "b" }]);
    assert_eq!(at(&any, "whoami"), "check");
}
