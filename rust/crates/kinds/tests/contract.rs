//! test/kind-contract.js over every kind of the list (CASES.md says what the types of the trait check by themselves).

mod common;
mod contract_check;

use common::{OPEN, full};
use contract_check::{Facts, check, facts};

use std::collections::BTreeSet;
use std::sync::Arc;

use ksp_base::Env;
use ksp_base::stand_ins::EchoKind;
use ksp_base::traits::{Detail, Opened, RecordCtx, TunnelWay};
use serde_json::json;

/// The entries of a kind whose sample is empty, as test/kinds-contract.test.js gives them.
fn entries_of(key: &str) -> Vec<serde_json::Value> {
    match key {
        "sqlite" => vec![json!({ "name": "shop", "file": "/srv/shop/shop.db", "description": "shop data" })],
        _ => Vec::new(),
    }
}

#[test]
fn every_kind_meets_the_contract() {
    let list = full();
    let all: Vec<Facts> = list.iter().map(facts).collect();
    for kind in ksp_kinds::all().iter() {
        let key = kind.names().key;
        assert_eq!(check(&facts(kind), &all), Ok(()));
        let mut entries: Vec<serde_json::Value> = kind.sample().into_iter().map(Into::into).collect();
        if entries.is_empty() {
            entries = entries_of(key);
        }
        contract_check::check_validate(kind, &entries);
    }
}

// test/kinds-echo.test.js: the test-only kind, after the three built-in ones
#[test]
fn echo_meets_the_contract_of_a_kind() {
    let mut list = full();
    list.0.push(Arc::new(EchoKind));
    let all: Vec<Facts> = list.iter().map(facts).collect();
    assert_eq!(check(&facts(&EchoKind), &all), Ok(()));
}

/// The kinds that have no sample need entries of their own, and only they.
#[test]
fn only_sqlite_has_no_sample() {
    let empty: Vec<&str> = ksp_kinds::all()
        .iter()
        .filter(|kind| kind.sample().is_empty())
        .map(|kind| kind.names().key)
        .collect();
    assert_eq!(empty, ["sqlite"]);
    assert!(!OPEN.contains(&"sqlite"));
}

// the contract check refuses each kind of mistake
#[test]
fn the_check_refuses_each_kind_of_mistake() {
    let list = full();
    let all: Vec<Facts> = list.iter().map(facts).collect();
    let of = |key: &str| all.iter().find(|f| f.key == key).expect("a kind").clone();
    // `change` on the facts of one kind, checked against the list with the changed kind in its place.
    let bad = |key: &str, change: &dyn Fn(&mut Facts), expected: &str| {
        let mut changed = of(key);
        change(&mut changed);
        let with: Vec<Facts> = all
            .iter()
            .map(|f| if f.key == key { changed.clone() } else { f.clone() })
            .collect();
        let said = check(&changed, &with).expect_err(expected);
        assert!(said.contains(expected), "{key}: {said} is not about {expected}");
    };
    bad("ssh", &|f| f.key = "Ssh", "key");
    bad("ssh", &|f| f.key = "1ssh", "key");
    bad("ssh", &|f| f.flag = Some("a b"), "flag");
    bad("ssh", &|f| f.label = "ssh!", "label");
    bad("ssh", &|f| f.label = "sshss", "at most 4 characters");
    for flag in ["all", "verbose", "help", "version"] {
        bad("ssh", &|f| f.flag = Some(flag), "flag is an option of its own");
    }
    bad("ssh", &|f| f.word = "", "word");
    bad(
        "ssh",
        &|f| f.key = "kube",
        "also a key, a label or a tool name of kubernetes",
    );
    bad("ssh", &|f| f.label = "kube", "label must be unique");
    bad(
        "ssh",
        &|f| f.tool_name = "kubectl",
        "also a key, a label or a tool name of kubernetes",
    );
    bad("ssh", &|f| f.flag = Some("kube"), "flag must be unique");
    bad("ssh", &|f| f.back_message = "", "backMessage");
    bad("ssh", &|f| f.tool_bullet = "nothing", "names the tool");
    bad("ssh", &|f| f.cut_hint = Some(""), "cutHint is one line of text");
    bad(
        "ssh",
        &|f| f.cut_hint = Some("two\nlines"),
        "cutHint is one line of text",
    );
    bad("ssh", &|f| f.close = Some(("", 1)), "closeLimit");
    bad("ssh", &|f| f.close = Some(("x", 0)), "closeMs");
    bad("ssh", &|f| f.close = None, "close and closeLimit");
    bad("ssh", &|f| f.definition = json!({ "name": "x" }), "definition name");
    bad(
        "ssh",
        &|f| f.definition = json!({ "name": "ssh_exec", "inputSchema": { "properties": {} } }),
        "the name argument",
    );
    bad(
        "ssh",
        &|f| f.detail = Detail::Object,
        "detailKey of an object call is not an argument",
    );
    bad("ssh", &|f| f.audits = true, "only for an object call");
    bad("ssh", &|f| f.tells = true, "only for an object call");
    bad("http", &|f| f.audits = false, "auditedDetail and detailText");
    bad("http", &|f| f.tells = false, "auditedDetail and detailText");
    bad("ssh", &|f| _ = f.hooks.remove("command"), "command");
    bad(
        "ssh",
        &|f| _ = f.hooks.insert("perform"),
        "perform is only for a brokered kind",
    );
    bad(
        "ssh",
        &|f| _ = f.hooks.insert("probe"),
        "probe is only for a brokered kind",
    );
    for name in [
        "tunnelTo",
        "tunnelProblem",
        "tunnelChecksCertificate",
        "hiddenNow",
        "refusedReason",
    ] {
        bad("ssh", &|f| _ = f.hooks.insert(name), "is only for a brokered kind");
    }
    bad(
        "ssh",
        &|f| f.tunnel = TunnelWay::Listener,
        "is only for a brokered kind",
    );
    bad("redis", &|f| _ = f.hooks.remove("perform"), "perform");
    bad(
        "redis",
        &|f| _ = f.hooks.insert("command"),
        "a brokered kind has no command",
    );
    bad(
        "redis",
        &|f| _ = f.hooks.insert("state"),
        "a brokered kind has no state",
    );
    bad(
        "redis",
        &|f| f.tunnel = TunnelWay::None,
        "only for a kind with tunnelTo",
    );
    bad("redis", &|f| f.tunnel = TunnelWay::Runs, "exclude each other");
    bad("redis", &|f| f.sample_has_tunnel = true, "a sample has no tunnel");
}

/// Each kind writes the functions that the kind of Node has: a hook that is left out would get the default body
/// without a word from the compiler.
#[test]
fn every_kind_writes_the_hooks_that_the_kind_of_node_has() {
    let node = ksp_base::js::parse(include_str!("data/list.json")).expect("JSON");
    let real = ksp_kinds::all();
    let mut differences = Vec::new();
    for kind in node.as_array().expect("a list") {
        let key = kind["names"]["key"].as_str().expect("a key");
        let Some(rust) = contract_check::hooks(key) else {
            assert!(OPEN.contains(&key), "{key}: no source to read");
            continue;
        };
        let found = real.by_key(key).expect("a kind with a source is in the list");
        assert_eq!(
            found.has_word_places(),
            rust.contains("wordPlaces"),
            "{key}: has_word_places"
        );
        let node: BTreeSet<&str> = kind["hooks"]
            .as_array()
            .expect("hooks")
            .iter()
            .map(|hook| hook.as_str().expect("a name"))
            .collect();
        differences.extend(node.difference(&rust).map(|hook| format!("{key}: Node only: {hook}")));
        differences.extend(rust.difference(&node).map(|hook| format!("{key}: Rust only: {hook}")));
    }
    // elasticsearch and rabbitmq: open, a fault of the part http. Node has no wordPlaces for them, so its rule tester
    // answers "kind" for them. postgres and mysql share one `impl`, which asks each of the two; postgres has no
    // tunnelProblem of its own and answers as a kind without the hook does.
    assert_eq!(
        differences,
        [
            "elasticsearch: Rust only: wordPlaces",
            "rabbitmq: Rust only: wordPlaces",
            "postgres: Rust only: tunnelProblem",
        ]
    );
    let postgres = real.by_key("postgres").expect("postgres");
    for entry in postgres.sample() {
        assert_eq!(postgres.tunnel_problem(&entry), None);
    }
}

/// What `record` gives is the target of the session file: its `kind` is the key of the kind, also where two kinds
/// share one `impl`.
#[test]
fn every_kind_records_its_own_key() {
    let env = Env::default();
    for kind in ksp_kinds::all().iter() {
        let key = kind.names().key;
        let mut entries: Vec<serde_json::Value> = kind.sample().into_iter().map(Into::into).collect();
        if entries.is_empty() {
            entries = entries_of(key);
        }
        for target in contract_check::check_validate(kind, &entries) {
            let opened = Opened {
                target,
                ..Opened::default()
            };
            let ctx = RecordCtx {
                env: &env,
                selected: &[],
                secret_files: &[],
                reviewed: false,
            };
            let record = kind.record(&opened, &ctx);
            assert_eq!(record.get("kind"), Some(&json!(key)), "{key}");
        }
    }
}
