//! Layer 3 of the plan: inventory files that Node wrote and reads give the same in Rust. `ksproxy init` writes them,
//! for the default and for a project; the section of the port forwards, which `ksproxy portforward` reads, is added as
//! an owner writes it.

mod common;

use common::{Node, World};
use ksp_base::stand_ins::{EchoKind, kinds};
use ksp_base::traits::Kinds;
use ksp_base::{Object, js, paths};
use ksp_inventory::inventory::{Inventory, load_inventory};
use ksp_inventory::projects::{every_secret_file, other_inventories, used_ports};
use serde_json::{Value, json};
use std::sync::Arc;

// The kinds of Node with the echo kind. All but that one are stand-ins here: the rules that a kind has for its own
// entry are the part of that kind.
fn all_kinds() -> Kinds {
    let mut all = kinds();
    all.0.push(Arc::new(EchoKind));
    all
}

fn node(world: &World, project: &str) -> Value {
    let (said, code) = Node::start(world, "inventory.mjs", &[project]).end();
    assert_eq!(code, Some(0), "{said}");
    js::parse(js::trim(&said)).expect("an answer of Node")
}

fn run(world: &World, args: &[&str]) {
    let (said, code) = Node::start(world, "plain.mjs", args).end();
    assert_eq!(code, Some(0), "{said}");
}

fn load(world: &World, project: &str) -> (ksp_base::Env, Inventory) {
    let env = paths::with_project(&world.env, Some(project));
    let file = paths::inventory_path(&env).expect("the file");
    let inventory = load_inventory(&file, "ksproxy init", &all_kinds()).unwrap_or_else(|e| panic!("{}", e.0));
    (env, inventory)
}

fn names(inventory: &Inventory) -> Value {
    let mut names = Object::new();
    for kind in all_kinds().iter() {
        let key = kind.names().key;
        let targets = inventory.targets().get(key).and_then(Value::as_array);
        let found: Vec<Value> = targets.into_iter().flatten().map(|t| t["name"].clone()).collect();
        if !found.is_empty() {
            names.insert(key.to_owned(), found.into());
        }
    }
    names.into()
}

// What inventory.mjs prints, made by the Rust part.
fn rust(world: &World, project: &str) -> Value {
    let (env, inventory) = load(world, project);
    let others = other_inventories(&env).expect("the other files");
    let kinds = all_kinds();
    let secret = every_secret_file(&inventory, &others, &kinds).expect("the files");
    let used = used_ports(&env, &others, &kinds).expect("the ports");
    let forwards: Vec<Value> = inventory.forwards().iter().map(|f| f.to_object().into()).collect();
    json!({
        "names": names(&inventory),
        "forwards": forwards,
        "warnings": inventory.forward_warnings(),
        "routeKeyFiles": inventory.route_key_files(),
        "credentialFiles": inventory.credential_files(),
        "used": used.used,
        "secretFiles": secret.files,
        "problem": secret.problem,
    })
}

#[test]
#[ignore = "needs Node: KSPROXY_NODE"]
fn the_sample_that_init_of_node_writes_is_read_the_same() {
    let world = World::new();
    run(&world, &["init"]);
    run(&world, &["init", "--project", "shop"]);
    for project in ["default", "shop"] {
        let theirs = node(&world, project);
        let ours = names(&load(&world, project).1);
        assert_eq!(js::stringify(&ours), js::stringify(&theirs["names"]), "{project}");
        assert!(ours.as_object().is_some_and(|names| names.len() > 10), "{ours:?}");
    }
}

#[test]
#[ignore = "needs Node: KSPROXY_NODE"]
fn port_forwards_and_projects_are_read_the_same() {
    let world = World::new();
    let key = format!("{}/home/made-up.yaml", world.root);
    let default = json!({
        "targets": {"echo": [{"name": "say", "description": "d", "allow": ["say *"]}]},
        "portforwards": {"ssh": [
            {"name": "cache", "host": "bastion1.example.com", "to": "192.0.2.30:6379", "localPort": 16379},
            {"name": "idle", "host": "web1.example.com", "to": "192.0.2.31:6379"},
        ]},
    });
    let shop = json!({
        "targets": {"echo": [{"name": "say", "allow": ["say ..."]}]},
        "portforwards": {"kubernetes": [{
            "name": "billing",
            "credentials": {"kubeconfig": {"from": "file", "key": key}},
            "to": "db.shop.svc:5432",
            "localPort": 15432,
        }]},
    });
    std::fs::create_dir_all(format!("{}/cfg/projects", world.root)).expect("the folder");
    for (file, text) in [("inventory.json", &default), ("projects/shop.json", &shop)] {
        std::fs::write(format!("{}/cfg/{file}", world.root), js::stringify(text)).expect("the file");
    }
    for project in ["default", "shop"] {
        assert_eq!(rust(&world, project), node(&world, project), "{project}");
    }
    // Both sides saw the file of the other project, and the entry that does nothing.
    let seen = rust(&world, "default");
    assert_eq!(seen["used"][0][0], 15432);
    assert!(
        seen["secretFiles"].as_array().is_some_and(|files| !files.is_empty()),
        "{seen:?}"
    );
    assert_eq!(seen["warnings"].as_array().map(Vec::len), Some(1));
}
