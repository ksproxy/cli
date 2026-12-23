//! Layer 3 of the plan: a secret store that one version made opens in the other, with the numbers that a new store has.
//! `crates/secrets/tests/both.rs` has many calls of both on one store, with small numbers.

mod common;

use common::{Node, World};
use ksp_base::js;
use ksp_base::stand_ins::StandInTerminal;
use ksp_base::traits::{StoreRead, Typed};
use ksp_secrets::vault_access::VaultAccess;
use serde_json::{Value, json};
use std::sync::Arc;

const VALUE: &str = "made-up value \u{e9} \u{1f600}\n";

fn node(world: &World, args: &[&str]) -> Value {
    let (said, code) = Node::start(world, "store.mjs", args).end();
    assert_eq!(code, Some(0), "{said}");
    js::parse(said.trim_ascii_end()).expect("an answer of Node")
}

fn rust(world: &World) -> VaultAccess {
    // The passphrase of store.mjs, as often as a new store asks for it.
    let answers = (0..2).map(|_| Typed::Text("pass phrase \u{e9}".to_owned()));
    let terminal = Arc::new(StandInTerminal::new(answers));
    VaultAccess::new(world.env.clone(), terminal).expect("a store")
}

fn read(world: &World) -> Value {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    match runtime.block_on(rust(world).read("secret", "DB_PASSWORD")) {
        StoreRead::Value { value, .. } => value,
        other => panic!("{other:?}"),
    }
}

#[test]
#[ignore = "needs Node: KSPROXY_NODE"]
fn a_store_that_node_made_opens_in_rust() {
    let world = World::new();
    assert_eq!(node(&world, &["write", "DB_PASSWORD", VALUE]), json!({"ok": true}));
    assert_eq!(read(&world), VALUE);
}

#[test]
#[ignore = "needs Node: KSPROXY_NODE"]
fn a_store_that_rust_made_opens_in_node() {
    let world = World::new();
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let written = runtime.block_on(rust(&world).write("secret", "DB_PASSWORD", &VALUE.into()));
    assert_eq!(written, Ok(()));
    assert_eq!(node(&world, &["read", "DB_PASSWORD"])["value"], VALUE);
    assert_eq!(read(&world), VALUE);
}
