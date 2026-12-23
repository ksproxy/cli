//! Whole sessions against Node: the same made-up inventory and the same calls give the same entries in the audit log, in
//! the same order, and the same lines on the screen, apart from times and ids. It needs Node 24 and runs only when asked:
//! `KSPROXY_NODE=/path/of/node cargo test -p ksp-start --test node -- --ignored`.

#[path = "support/compare.rs"]
mod compare;
#[path = "support/fake.rs"]
mod fake;
#[path = "support/session.rs"]
mod session;
mod support;

use compare::{Call, Script, compare};
use ksp_base::js;
use ksp_start::signals::Signal;
use serde_json::{Value, json};
use session::World;

fn inventory(folder: &str) -> Value {
    json!({ "targets": {
        "ssh": [
            { "name": "web1", "host": "web1.example.com", "allow": ["uptime"], "description": "the front" },
            { "name": "web2", "host": "web2.example.com", "allow": [] }
        ],
        "command": [{ "name": "report", "program": format!("{folder}/report"), "allow": ["summary", "usage *"] }]
    } })
}

// The world of one side, with the program of the command target in its folder.
fn world(settings: &[(&str, &str)]) -> World {
    let mut world = World::new(&json!({}));
    world.folder.script(
        "report",
        "#!/bin/sh\necho \"report of $*\"\n[ \"$1\" != usage ] || exit 3\n",
    );
    let file = world.folder.at("c/inventory.json");
    std::fs::write(file, js::stringify(&inventory(world.folder.path()))).expect("written");
    for (name, value) in settings {
        world.env.insert((*name).to_owned(), (*value).to_owned());
    }
    world
}

fn script(format: Option<&'static str>) -> Script {
    let call = |input: &str| Call {
        kind: "command",
        name: "report".to_owned(),
        input: input.into(),
    };
    Script {
        format,
        calls: vec![call("summary"), call("usage disk"), call("drop table")],
        reconnects: ["web1", "report", "web9"].map(str::to_owned).into(),
        stop: Signal::Interrupt,
    }
}

async fn both(settings: &[(&str, &str)], format: Option<&'static str>) {
    compare(&world(settings), &world(settings), &script(format)).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs Node: KSPROXY_NODE"]
async fn a_session_with_calls() {
    both(&[], None).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs Node: KSPROXY_NODE"]
async fn a_session_with_a_target_that_is_skipped() {
    both(&[("KSPROXY_FAKE_FAIL", "web2.example.com")], None).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs Node: KSPROXY_NODE"]
async fn a_session_with_a_format_of_the_owner() {
    both(&[], Some("{kind} {target} {status} {command}")).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs Node: KSPROXY_NODE"]
async fn a_session_in_json() {
    both(&[], Some("json")).await;
}
