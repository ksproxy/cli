//! Calls that Node refuses since 1fa4d19 and f84fb88 of main, on a target with the widest rule. Those of postgres and
//! mysql wait for the part sql.

use std::collections::{BTreeMap, BTreeSet};

use ksp_base::traits::ValidateCtx;
use ksp_base::{Env, Object};
use serde_json::{Value, json};

/// Whether the first sample of the kind, with the widest rule, lets the call through.
fn allowed(key: &str, call: Value) -> bool {
    let kinds = ksp_kinds::all();
    let kind = kinds.by_key(key).expect("a kind");
    let mut entry = kind.sample().remove(0);
    entry.insert("allow".into(), json!(["..."]));
    let (reviewers, mut ports) = (Object::new(), BTreeSet::new());
    let mut ctx = ValidateCtx {
        reviewers: &reviewers,
        seen_ports: &mut ports,
    };
    let target = kind
        .validate(&entry, key, &mut ctx)
        .unwrap_or_else(|e| panic!("{}", e.0));
    let env: Env = BTreeMap::new().into();
    kind.decide(&target, &call, &env).is_allowed()
}

#[test]
fn a_mongodb_value_in_extended_json_that_is_no_number_is_refused() {
    assert!(allowed("mongodb", json!({ "command": { "find": "orders" } })));
    assert!(!allowed("mongodb", json!({ "command": { "find": { "$oid": "a" } } })));
}

#[test]
#[ignore = "open: waits for the part sql"]
fn the_client_commands_of_mariadb_are_refused() {
    assert!(allowed("mysql", json!("select 1")));
    for statement in ["costs", "sandbox"] {
        assert!(!allowed("mysql", json!(statement)), "{statement}");
    }
}

#[test]
#[ignore = "open: waits for the part sql"]
fn a_later_line_that_starts_with_delimiter_is_refused() {
    assert!(allowed("mysql", json!("select 1\nfrom t")));
    for statement in ["select 1\ndelimiter x", "select 1 from t where a='\ndelimiter'"] {
        assert!(!allowed("mysql", json!(statement)), "{statement}");
    }
}

#[test]
#[ignore = "open: waits for the part sql"]
fn a_listed_function_after_a_dot_is_refused() {
    assert!(allowed("postgres", json!("select x.id from t")));
    for statement in ["select x.pg_sleep", "select t.pg_read_file from t"] {
        assert!(!allowed("postgres", json!(statement)), "{statement}");
    }
}
