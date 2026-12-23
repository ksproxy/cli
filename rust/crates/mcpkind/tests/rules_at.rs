//! test/rules-at-kinds.test.js: the `ruleAt` of a call entry from the marked decision of the kind, as the core makes
//! it. allow[N] and block[N] are places in the target's own lists, and marking changes no decision.

use ksp_base::traits::Kind;
use ksp_base::{Env, allowlist, js, rules_id};
use ksp_mcpkind::kind::McpKind;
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
fn reader_block_check_none_and_allow() {
    let target = json!({
        "kind": "mcp",
        "name": "jm",
        "allow": ["get_issue", { "tool": "add_comment", "arguments": { "issue_key": "regex(SHOP-[0-9]+)" } }],
        "block": [{ "tool": "add_comment", "arguments": { "issue_key": "SHOP-9" } }],
        "arguments": { "project": "SHOP" },
    });
    let kind = McpKind::default();
    let at = |target: &Value, call: Value| rule_at(&kind, target, &call, &Env::new());
    let comment = |key: &str| json!({ "tool": "add_comment", "arguments": { "issue_key": key } });
    assert_eq!(at(&target, comment("SHOP-1")), "allow[1]");
    assert_eq!(at(&target, comment("SHOP-9")), "block[0]");
    assert_eq!(
        at(
            &target,
            json!({ "tool": "get_issue", "arguments": { "project": "OTHER" } })
        ),
        "check"
    );
    assert_eq!(at(&target, json!({ "tool": "delete_issue" })), "none");
    let mut empty = target.clone();
    empty["allow"] = json!([]);
    assert_eq!(at(&empty, json!({ "tool": "get_issue" })), "none");
    assert_eq!(at(&target, json!("not an object")), "reader");
}
