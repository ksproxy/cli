//! test/rules-at-kinds.test.js: the `ruleAt` of a call entry from the marked decision of the kind, as the core makes
//! it. allow[N] and block[N] are places in the target's own lists, and marking changes no decision.

use ksp_base::traits::Kind;
use ksp_base::{Env, allowlist, js, rules_id};
use ksp_http::elasticsearch::ELASTICSEARCH;
use ksp_http::http::Http;
use ksp_http::rabbitmq::RABBITMQ;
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
fn a_path_that_is_none_is_refused_by_the_reader() {
    let kinds: [&dyn Kind; 3] = [&Http, &ELASTICSEARCH, &RABBITMQ];
    for kind in kinds {
        let key = kind.names().key;
        let target = json!({ "kind": key, "name": "h", "allow": ["GET /x"] });
        let input = json!({ "method": "GET", "path": "no-slash" });
        assert_eq!(rule_at(kind, &target, &input, &Env::new()), "reader", "{key}");
    }
}
