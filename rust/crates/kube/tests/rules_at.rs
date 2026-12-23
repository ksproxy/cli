//! test/rules-at-kinds.test.js: the `ruleAt` of a call entry from the marked decision of the kind, as the core makes
//! it. allow[N] and block[N] are places in the target's own lists, and marking changes no decision.

use ksp_base::traits::Kind;
use ksp_base::{Env, allowlist, js, rules_id};
use ksp_kube::KubeKind;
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
fn a_line_is_read_by_the_reader_and_words_match_a_rule() {
    let target = json!({ "kind": "kubernetes", "name": "c", "allow": ["get ..."] });
    let at = |input: Value| rule_at(&KubeKind, &target, &input, &Env::new());
    assert_eq!(at(json!("get pods")), "reader");
    assert_eq!(at(json!(["get", "pods"])), "allow[0]");
}
