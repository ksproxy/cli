//! A kind that fills its target when it opens (kafka: the client file from a source is written to a private file): the
//! call gets that target, and what the file holds is hidden.

#[path = "support/fake.rs"]
mod fake;
#[path = "support/session.rs"]
mod session;
mod support;

use std::time::Duration;

use ksp_base::paths;
use ksp_start::start::StartOptions;
use serde_json::json;
use session::{World, run};

// It says how many lines the client file that it got has, and prints it.
const TOPICS: &str = "#!/bin/sh\nwhile [ $# -gt 0 ]; do\n  if [ \"$1\" = --command-config ]; then echo \"lines $(grep -c . \"$2\")\"; cat \"$2\"; fi\n  shift\ndone\necho topic-a\n";

#[tokio::test(flavor = "multi_thread")]
async fn a_client_file_from_a_source_is_given_to_the_client_and_its_passwords_are_hidden() {
    let clients = fake::Folder::new();
    clients.script("kafka-topics", TOPICS);
    let mut world = World::new(&json!({ "targets": { "kafka": [{
        "name": "logs", "bootstrap": "a.example.com:9092", "binDir": clients.path(), "allow": ["topics --list"],
        "credentials": { "clientConfig": { "from": "env", "key": "CLIENT_FILE" } },
    }] } }));
    world.env.insert(
        "CLIENT_FILE".into(),
        "security.protocol=SSL\nssl.keystore.password=zzmarker-pass\n".into(),
    );
    let running = run(
        &world.env,
        StartOptions {
            all: true,
            ..StartOptions::default()
        },
        |_| {},
    );
    running.ready().await;
    let socket = paths::call_socket_path(&world.env).expect("a socket");
    let request = json!({ "kind": "kafka", "name": "logs", "input": "topics --list", "timeoutSeconds": 30 });
    let answer = ksp_wire::broker::ask_call(&socket, &request, Duration::from_secs(60), Default::default())
        .await
        .answer;
    let (code, out, err) = running.stop().await;
    assert_eq!(code, Ok(0), "{err}");
    let text = &answer.text;
    assert!(!answer.is_error && text.contains("topic-a"), "{text}");
    // The client got the file that was written for it, not the reference of the inventory.
    assert!(text.contains("lines 2"), "{text}");
    let log = std::fs::read_to_string(world.state("logs/audit.log")).expect("the log");
    for shown in [text, &out, &err, &log] {
        assert!(!shown.contains("zzmarker-pass"), "{shown}");
        assert!(!shown.contains("logs.clientConfig"), "{shown}");
    }
}
