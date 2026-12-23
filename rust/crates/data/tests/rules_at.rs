//! test/rules-at-kinds.test.js: the `ruleAt` of a call entry from the marked decision of the kind, as the core makes
//! it. allow[N] and block[N] are places in the target's own lists, and marking changes no decision.

use ksp_base::traits::Kind;
use ksp_base::{Env, allowlist, js, rules_id};
use ksp_data::kafka::KafkaKind;
use ksp_data::mongodb::MongodbKind;
use ksp_data::redis::RedisKind;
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
fn the_readers_of_kafka_mongodb_and_redis_and_the_check_of_a_redis_rule() {
    let at = |kind: &dyn Kind, key: &str, rule: &str, line: &str| {
        let target = json!({ "kind": key, "name": "t", "allow": [rule] });
        rule_at(kind, &target, &json!(line), &Env::new())
    };
    let kafka = KafkaKind::default();
    assert_eq!(at(&kafka, "kafka", "topics --list", "topics\u{1}"), "reader");
    assert_eq!(at(&MongodbKind, "mongodb", "find orders", "not a command"), "reader");
    assert_eq!(at(&RedisKind, "redis", "GET *", "GET x\u{1}"), "reader");
    // A character that the reader takes and the check of the rule refuses.
    assert_eq!(at(&RedisKind, "redis", "GET *", "GET \"x"), "check allow[0]");
}
