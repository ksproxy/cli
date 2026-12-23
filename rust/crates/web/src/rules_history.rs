//! src/rules-history.js: logs/rules.jsonl of a project. Only `start` writes it; it is only shown, nothing decides by it.

use std::sync::Arc;

use ksp_base::Env;
use ksp_base::traits::Kinds;
use ksp_inventory::inventory::Inventory;
use ksp_wire::log_format::RuleFinder;
use serde_json::Value;

/// The rules of one version id, and the first start that wrote them.
pub struct RuleSet {
    pub allow: Value,
    pub block: Value,
    pub ts: String,
    pub version: String,
}

/// `recordRules`: once at a start; the number of records written. An error is the one WARN of start.
pub fn record_rules(kinds: &Kinds, env: &Env, inventory: &Inventory, version: &str) -> Result<usize, String> {
    todo!()
}

/// `rulesAt`.
pub fn rules_at(kinds: &Kinds, env: &Env, kind: &str, name: &str, v: &str) -> Option<RuleSet> {
    todo!()
}

/// `ruleTextAt`.
pub fn rule_text_at(kinds: &Kinds, env: &Env, kind: &str, name: &str, v: &str, rule_at: &str) -> Option<String> {
    todo!()
}

/// `ruleLookup(env)`: what the log readers take as `ruleText`.
pub fn rule_lookup(kinds: Arc<Kinds>, env: &Env) -> RuleFinder {
    todo!()
}
