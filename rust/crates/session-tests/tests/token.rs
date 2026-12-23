//! Layer 3 of the plan: `token.json` that one version wrote is taken by the other.

mod common;

use common::{Node, World};
use ksp_base::js;
use ksp_wire::token::{
    Revoke, State, Verdict, check_token, new_token, note_use, revoke_token, token_lines, token_state,
};
use serde_json::{Value, json};

fn now_ms() -> i64 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    i64::try_from(since.expect("after 1970").as_millis()).expect("in range")
}

fn node(world: &World, args: &[&str]) -> Value {
    let (said, code) = Node::start(world, "token.mjs", args).end();
    assert_eq!(code, Some(0), "{said}");
    js::parse(js::trim(&said)).expect("an answer of Node")
}

// What `ksproxy token` of Node prints.
fn node_token(world: &World, args: &[&str]) -> Vec<String> {
    let mut words = vec!["token"];
    words.extend(args);
    let (said, code) = Node::start(world, "cli.mjs", &words).end();
    assert_eq!(code, Some(0), "{said}");
    said.lines().map(str::to_owned).collect()
}

fn rust_lines(world: &World) -> Vec<String> {
    match token_state(&world.env, now_ms()) {
        State::Ok(record) | State::Revoked(record) => token_lines(&record, now_ms()),
        other => panic!("{}", other.word()),
    }
}

#[test]
#[ignore = "needs Node: KSPROXY_NODE"]
fn a_token_that_node_made_is_taken_by_rust() {
    let world = World::new();
    std::fs::create_dir_all(format!("{}/st", world.root)).expect("the folder");
    let token = node(&world, &["new"]);
    let token = token.as_str().expect("a token");
    let now = now_ms();
    assert!(matches!(check_token(&world.env, Some(token), now), Verdict::Ok));
    assert!(matches!(
        check_token(&world.env, Some("ksp_wrong"), now),
        Verdict::Wrong
    ));
    // Rust notes the use, and Node shows it as Rust does.
    assert!(note_use(&world.env, Some("192.0.2.7"), now));
    let lines = node_token(&world, &[]);
    assert!(lines.iter().any(|line| line.contains("192.0.2.7")), "{lines:?}");
    assert_eq!(lines, rust_lines(&world));
    // A revoke of Node counts in Rust.
    node_token(&world, &["revoke"]);
    assert!(matches!(check_token(&world.env, Some(token), now), Verdict::Revoked));
    assert_eq!(node_token(&world, &[]), rust_lines(&world));
}

#[test]
#[ignore = "needs Node: KSPROXY_NODE"]
fn a_token_that_rust_made_is_taken_by_node() {
    let world = World::new();
    std::fs::create_dir_all(format!("{}/st", world.root)).expect("the folder");
    let token = new_token(&world.env, now_ms()).expect("a token");
    assert_eq!(node(&world, &["check", token.as_str()]), "ok");
    assert_eq!(node(&world, &["check", "ksp_wrong"]), "wrong");
    assert_eq!(node(&world, &["use", "192.0.2.8"]), json!(true));
    let lines = rust_lines(&world);
    assert!(lines.iter().any(|line| line.contains("192.0.2.8")), "{lines:?}");
    assert_eq!(node_token(&world, &[]), lines);
    assert!(matches!(revoke_token(&world.env, now_ms()), Ok(Revoke::Revoked)));
    assert_eq!(node(&world, &["check", token.as_str()]), "revoked");
    assert_eq!(node_token(&world, &[]), rust_lines(&world));
}
