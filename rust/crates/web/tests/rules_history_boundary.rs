// test/rules-history-boundary.test.js. The rules history is only shown, never used to decide. In Rust a crate can use
// only the crates that its Cargo.toml names, so no crate that decides may reach ksp-web through its dependencies.

use std::collections::BTreeSet;

// What decides a call: the rules (base), every kind, and the tools of the agent.
const DECIDING: [&str; 9] = [
    "base", "ssh", "kube", "http", "sql", "data", "mcpkind", "local", "agent",
];

// The crates of the workspace that a crate names in [dependencies], by the folder they are in.
fn named(crate_: &str) -> Vec<String> {
    let file = format!("{}/../{crate_}/Cargo.toml", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(file).unwrap();
    let mut wanted = false;
    let mut names = Vec::new();
    for line in text.lines() {
        if line.starts_with('[') {
            // Every table of dependencies, of one platform too, but those of the tests.
            wanted = line.ends_with("dependencies]") && !line.contains("dev-dependencies");
        } else if wanted && let Some(name) = line.strip_prefix("ksp-") {
            let name: String = name.chars().take_while(|c| c.is_ascii_lowercase()).collect();
            names.push(name);
        }
    }
    names
}

// Every crate that a crate reaches through its dependencies, itself included.
fn reach(root: &str) -> BTreeSet<String> {
    let mut seen = BTreeSet::new();
    let mut queue = vec![root.to_owned()];
    while let Some(crate_) = queue.pop() {
        if seen.insert(crate_.clone()) {
            queue.extend(named(&crate_));
        }
    }
    seen
}

#[test]
fn no_crate_that_decides_reaches_the_rules_history() {
    for root in DECIDING {
        assert!(!reach(root).contains("web"), "{root} reaches the history");
    }
}

#[test]
fn the_walk_finds_the_history_where_it_is_used() {
    assert!(reach("start").contains("web"));
    assert!(reach("commands").contains("web"));
    assert!(reach("agent").contains("base"));
}
