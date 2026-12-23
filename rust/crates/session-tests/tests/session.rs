//! Layer 3 of the plan: a session folder that one version wrote is read by the other. `list_targets` and calls of a
//! kind that needs no server, with what each version logs for them.

mod common;

use common::{Node, World, wait_for};
use ksp_agent::mcp::{How, OneProject, handle_message};
use ksp_base::broker::CallAnswer;
use ksp_base::stand_ins::EchoKind;
use ksp_base::traits::{Boxed, CallOptions, Kind, Kinds, Opened, RecordCtx, Reviewed, SessionLink, Stop};
use ksp_base::{js, session};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;

const NO_KEY: fn(&ksp_base::Env) -> Option<String> = |_| None;

// The echo kind runs its program in `ksproxy mcp`, so no call reaches for the way to the session.
struct NoLink;

impl SessionLink for NoLink {
    fn call<'a>(&'a self, _: &'a str, _: &'a Value, _: Duration, _: CallOptions<'a>) -> Boxed<'a, CallAnswer> {
        panic!("the echo kind asks the session nothing")
    }

    fn review<'a>(&'a self, _: &'a str, _: &'a Value, _: Duration, _: Option<Stop>) -> Boxed<'a, Reviewed> {
        panic!("no target is reviewed")
    }
}

fn calls() -> Vec<Value> {
    let call = |id: u32, name: &str, args: Value| json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": name, "arguments": args}});
    vec![
        call(1, "list_targets", json!({})),
        call(2, "echo_exec", json!({"target": "say", "command": "say hello  there"})),
        call(3, "echo_exec", json!({"target": "say", "command": "rm -rf x"})),
        call(4, "echo_exec", json!({"target": "say", "command": "say a; b"})),
        call(5, "echo_exec", json!({"target": "none", "command": "say x"})),
        call(6, "echo_exec", json!({"target": "say"})),
    ]
}

// What `ksproxy mcp` of Node answers to each call.
fn node_mcp(world: &World, calls: &[Value]) -> Vec<String> {
    let mut mcp = Node::start(world, "cli.mjs", &["mcp"]);
    let answers = calls
        .iter()
        .map(|call| {
            mcp.send(call);
            mcp.line()
        })
        .collect();
    assert_eq!(mcp.end().1, Some(0));
    answers
}

// What the Rust part `agent` answers to the same messages on the same folder.
fn rust_mcp(world: &World, calls: &[Value]) -> Vec<String> {
    let kinds = Kinds(vec![Arc::new(EchoKind)]);
    let link = NoLink;
    let load = |_: &str| panic!("no inventory is needed for a call");
    let stderr = |_: &str| {};
    let backend = OneProject {
        kinds: &kinds,
        link: &link,
        env: &world.env,
        load_inventory: &load,
        stderr: &stderr,
        key_file: &NO_KEY,
        only: None,
    };
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    calls
        .iter()
        .map(|call| {
            let how = How {
                origin: None,
                signal: None,
                stdio: true,
            };
            let answer = runtime.block_on(handle_message(call, &backend, how, false));
            js::stringify(&answer.expect("an answer"))
        })
        .collect()
}

// Both versions answer the same, and each call leaves the same lines in the log whichever version took it.
fn both_answer_the_same(world: &World) -> Vec<String> {
    let calls = calls();
    let before = world.log().len();
    let node = node_mcp(world, &calls);
    let between = world.log().len();
    let rust = rust_mcp(world, &calls);
    for (node, rust) in node.iter().zip(&rust) {
        assert_eq!(node, rust);
    }
    let log = world.log();
    let (by_node, by_rust) = (&log[before..between], &log[between..]);
    assert_eq!(by_node, by_rust);
    assert!(!by_node.is_empty());
    rust
}

fn text_of(answer: &str) -> String {
    let answer = js::parse(answer).expect("JSON");
    answer["result"]["content"][0]["text"]
        .as_str()
        .expect("a text")
        .to_owned()
}

#[test]
#[ignore = "needs Node: KSPROXY_NODE"]
fn a_session_of_start_of_node_is_read_by_rust() {
    let world = World::new();
    world.inventory(&json!({"echo": [{"name": "say", "description": "d", "allow": ["say ..."]}]}));
    let start = Node::start(&world, "cli.mjs", &["start", "--echo", "say"]);
    wait_for("session", || {
        let targets = world.session()?["targets"].as_array()?.len();
        (targets == 1).then_some(())
    });
    let answers = both_answer_the_same(&world);
    assert!(text_of(&answers[0]).contains("\"say\""), "{}", answers[0]);
    assert_eq!(text_of(&answers[1]), "exit code: 0\n--- stdout ---\nsay hello there");
    assert!(text_of(&answers[2]).starts_with("REFUSED"), "{}", answers[2]);

    start.interrupt();
    let (said, code) = start.end();
    assert_eq!(code, Some(0), "{said}");
    assert_eq!(world.session(), None);
    // The session is gone: both say so, with the command that starts one.
    let calls = calls();
    assert_eq!(node_mcp(&world, &calls[..2]), rust_mcp(&world, &calls[..2]));
}

#[test]
#[ignore = "needs Node: KSPROXY_NODE"]
fn a_session_that_rust_wrote_is_read_by_node() {
    let world = World::new();
    let target = json!({"name": "say", "description": "d", "allow": ["say ..."]});
    let opened = Opened {
        target: target.as_object().expect("an object").clone(),
        ..Opened::default()
    };
    let ctx = RecordCtx {
        env: &world.env,
        selected: &[],
        secret_files: &[],
        reviewed: false,
    };
    let record = EchoKind.record(&opened, &ctx);
    // The session object of start, with this test as its process.
    let written = json!({
        "version": 1,
        "pid": std::process::id(),
        "startedAt": "2026-12-22T10:00:00.000Z",
        "callGo": true,
        "targets": [record],
        "selected": [{"kind": "echo", "name": "say"}],
    });
    std::fs::create_dir_all(world.session_dir()).expect("the folder");
    // `start` makes the folder of the log, before any call.
    std::fs::create_dir_all(format!("{}/st/logs", world.root)).expect("the folder");
    session::write_session(&world.session_dir(), &written).expect("the session");
    let answers = both_answer_the_same(&world);
    assert_eq!(text_of(&answers[1]), "exit code: 0\n--- stdout ---\nsay hello there");
    assert!(text_of(&answers[2]).starts_with("REFUSED"), "{}", answers[2]);
}
