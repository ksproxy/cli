//! The cases of test/kinds-contract.test.js that go over the list: the block list of every kind, the lookups, the
//! files with credentials, the session files and the programs.

mod common;
use common::full;

use std::collections::BTreeMap;
use std::collections::BTreeSet;

use ksp_base::checks::check_common;
use ksp_base::traits::{CommandCtx, Decided, Kind, ValidateCtx};
use ksp_base::{Env, Object, allowlist};
use serde_json::{Value, json};

fn object(value: Value) -> Object {
    value.as_object().expect("an object").clone()
}

/// The entry through `check_common` and `validate`; an error is its text.
fn validate(kind: &dyn Kind, entry: &Value) -> Result<Object, String> {
    let (reviewers, mut ports, mut seen) = (Object::new(), BTreeSet::new(), BTreeMap::new());
    let place = check_common(kind.names().key, entry, 0, &mut seen).map_err(|e| e.0)?;
    let mut ctx = ValidateCtx {
        reviewers: &reviewers,
        seen_ports: &mut ports,
    };
    kind.validate(&object(entry.clone()), &place, &mut ctx).map_err(|e| e.0)
}

/// One call of each kind, for the block list of its sample target.
fn call_of(key: &str) -> Value {
    match key {
        "ssh" => json!("rm -rf x"),
        "kubernetes" => json!(["delete", "pod", "web1"]),
        "local" => json!("rm x"),
        "http" => json!({ "method": "DELETE", "path": "/api/x" }),
        "command" => json!("usage x"),
        "elasticsearch" => json!({ "method": "DELETE", "path": "/logs-old" }),
        "rabbitmq" => json!({ "method": "DELETE", "path": "/api/queues/%2F/orders" }),
        "redis" => json!("DEL k"),
        "postgres" | "mysql" | "sqlite" | "oracle" | "mssql" => json!("delete from orders"),
        "cassandra" => json!("delete from orders where id = 1"),
        "mongodb" => json!({ "command": { "delete": "orders", "deletes": [{ "q": {}, "limit": 0 }] } }),
        "kafka" => json!("topics --delete --topic logs-old"),
        "mcp" => json!({ "tool": "delete_issue", "arguments": {} }),
        _ => panic!("no call for {key}: write the one of test/kinds-contract.test.js"),
    }
}

#[test]
fn every_kind_takes_block_refuses_any_there_and_refuses_a_blocked_call() {
    for kind in ksp_kinds::all().iter() {
        let key = kind.names().key;
        let entry = kind.sample().first().cloned().map_or_else(
            || json!({ "name": "shop", "file": "/srv/shop/shop.db", "description": "shop data" }),
            Value::Object,
        );
        let with = |block: Value| {
            let mut entry = entry.clone();
            entry["block"] = block;
            validate(kind, &entry)
        };
        let said = with(json!("any")).expect_err(key);
        assert!(said.contains(": block: must be "), "{key}: {said}");
        // A rule of mcp names a tool.
        let rule = if key == "mcp" { "delete_issue" } else { "regex(.*)" };
        let target = with(json!([rule])).expect(key);
        let decision = kind.decide(&target, &call_of(key), &Env::default()).to_json();
        let expected = json!({
            "allowed": false, "blocked": true,
            "reason": format!("blocked for this target by the rule block[0]: {rule}"), "short": "blocked",
        });
        assert_eq!(decision, expected, "{key}");
        // Without the list the same call is not blocked.
        let target = with(json!([])).expect(key);
        let decision = kind.decide(&target, &call_of(key), &Env::default()).to_json();
        assert_eq!(decision.get("blocked"), None, "{key}: {decision}");
    }
}

// the lookups return the kind for each of its names and undefined for an unknown name
#[test]
fn the_lookups_find_a_kind_by_each_of_its_names() {
    let list = full();
    for kind in list.iter() {
        let names = kind.names();
        assert_eq!(list.by_key(names.key).map(|k| k.names().key), Some(names.key));
        if let Some(flag) = names.flag {
            assert_eq!(list.by_flag(flag).map(|k| k.names().key), Some(names.key));
        }
        assert_eq!(list.by_tool(kind.tool().name).map(|k| k.names().key), Some(names.key));
    }
    assert!(list.by_key("nope").is_none() && list.by_flag("nope").is_none() && list.by_tool("nope").is_none());
    let flagged: Vec<&str> = list.flagged().map(|k| k.names().key).collect();
    assert!(!flagged.contains(&"sqlite") && !flagged.contains(&"mcp"));
}

// secretFilesOf collects the credential files of every kind that names them, in list order
#[test]
fn the_credential_files_of_every_kind_in_the_order_of_the_list() {
    let inventory = object(json!({
        "ssh": [{ "name": "web1" }],
        "kubernetes": [{ "name": "lab", "kubeconfig": "/k/lab.yaml" }, { "name": "prod", "kubeconfig": "/k/prod.yaml" }],
        "local": [{ "name": "infra" }],
        "postgres": [{ "name": "shop", "caFile": "/k/db-ca.pem" }, { "name": "local-db", "caFile": null }],
        "mysql": [],
        "kafka": [{ "name": "k", "clientConfig": null }],
    }));
    let files = ksp_kinds::all().secret_files_of(&inventory);
    assert_eq!(files, ["/k/lab.yaml", "/k/prod.yaml", "/k/db-ca.pem"]);
    assert!(ksp_kinds::all().secret_files_of(&Object::new()).is_empty());
}

// the kinds that write session files name ssh_config and kubeconfig, also with nothing open
#[test]
fn the_session_files_with_nothing_open() {
    let files: Vec<String> = ksp_kinds::all()
        .iter()
        .flat_map(|kind| kind.session_files(&[], &Env::default()))
        .map(|file| file.name)
        .collect();
    assert_eq!(files, ["ssh_config", "kubeconfig"]);
}

// command gives a program, its arguments and the run options
#[test]
fn command_gives_a_program_and_its_arguments() {
    let session = object(json!({ "targets": [{ "kind": "local", "name": "infra", "cwd": "/tmp/infra" }] }));
    let env: Env = Env::default();
    let targets = [
        (
            "ssh",
            json!({ "kind": "ssh", "name": "web1", "host": "web1.example.com" }),
            "df -h",
        ),
        (
            "kubernetes",
            json!({ "kind": "kubernetes", "name": "lab", "proxyPort": 8001 }),
            "get pods",
        ),
        (
            "local",
            json!({ "kind": "local", "name": "infra", "cwd": "/tmp/infra", "path": "/usr/bin" }),
            "ls -l",
        ),
    ];
    let real = ksp_kinds::all();
    let unbrokered: Vec<&str> = real.iter().filter(|k| !k.brokered()).map(|k| k.names().key).collect();
    assert_eq!(unbrokered, targets.iter().map(|t| t.0).collect::<Vec<_>>());
    for (key, target, command) in targets {
        let kind = real.by_key(key).expect(key);
        let mut ruled: Decided = allowlist::Decision::Allowed {
            rule: command.into(),
            trace: None,
        }
        .into();
        ruled.command = Some(command.into());
        ruled.argv = Some(command.split(' ').map(str::to_owned).collect());
        let ctx = CommandCtx {
            dir: "/tmp/session",
            env: &env,
            session: &session,
            input: &Value::Null,
        };
        let spawn = kind.command(&object(target), &ruled, &ctx).expect(key);
        assert!(!spawn.program.is_empty(), "{key}");
    }
}
