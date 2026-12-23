//! A stop while calls are in flight: each call that it cuts is shown and counted before the session closes.

#[path = "support/fake.rs"]
mod fake;
#[path = "support/session.rs"]
mod session;
mod support;

use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ksp_base::paths;
use ksp_start::io::Stream;
use ksp_start::start::StartOptions;
use serde_json::{Value, json};
use session::{Running, World, run};

fn all() -> StartOptions {
    StartOptions {
        all: true,
        ..StartOptions::default()
    }
}

fn asks(world: &World, kind: &'static str, name: &'static str, input: Value) -> tokio::task::JoinHandle<()> {
    let socket = paths::call_socket_path(&world.env).expect("a socket");
    tokio::spawn(async move {
        let request = json!({ "kind": kind, "name": name, "input": input, "timeoutSeconds": 60 });
        ksp_wire::broker::ask_call(&socket, &request, Duration::from_secs(90), Default::default()).await;
    })
}

fn logged(world: &World, event: &str) -> Vec<Value> {
    world
        .log()
        .into_iter()
        .filter(|entry| entry["event"] == event)
        .collect()
}

async fn until(what: &str, done: impl Fn() -> bool) {
    let started = Instant::now();
    while !done() {
        assert!(started.elapsed() < Duration::from_secs(60), "waited for {what}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

// Ctrl-C, and what CLOSED says must count every call of the log.
async fn stopped_with(running: Running, world: &World, calls: usize) -> String {
    let (code, _, err) = running.stop().await;
    assert_eq!(code, Ok(0), "{err}");
    let ended = logged(world, "call");
    assert_eq!(ended.len(), calls, "{ended:?}");
    let counted = format!("{calls} calls: 0 ok, 0 failed, {calls} denied");
    assert!(err.contains(&counted), "{err}");
    assert_eq!(logged(world, "session_end")[0]["denied"], calls as u64);
    err
}

// A command target whose program is `program`, which gets the words of the call.
fn command(program: &str, more: Value) -> World {
    let mut target = json!({ "name": "tool", "program": program, "allow": ["30"] });
    if let (Some(target), Some(more)) = (target.as_object_mut(), more.as_object()) {
        target.extend(more.clone());
    }
    World::new(&json!({ "targets": { "command": [target] } }))
}

#[tokio::test(flavor = "multi_thread")]
async fn three_commands_that_a_stop_cuts_are_shown_and_counted() {
    let world = command("/bin/sleep", json!({}));
    let running = run(&world.env, all(), |_| {});
    running.ready().await;
    let calls: Vec<_> = (0..3).map(|_| asks(&world, "command", "tool", "30".into())).collect();
    until("the calls run", || logged(&world, "call_start").len() == 3).await;
    stopped_with(running, &world, 3).await;
    for call in calls {
        call.await.expect("answered");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_program_that_does_not_heed_the_stop_is_counted_too() {
    // The program is in a folder of its own, which lives as long as the test.
    let folder = fake::Folder::new();
    let deaf = folder.script("deaf", "#!/bin/sh\ntrap '' TERM\nexec sleep \"$1\"\n");
    let world = command(&deaf, json!({}));
    let running = run(&world.env, all(), |_| {});
    running.ready().await;
    let call = asks(&world, "command", "tool", "30".into());
    until("the call runs", || logged(&world, "call_start").len() == 1).await;
    stopped_with(running, &world, 1).await;
    call.await.expect("answered");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_slow_request_that_a_stop_cuts_is_counted() {
    // A service that takes the request and never answers.
    let silent = TcpListener::bind(("127.0.0.1", 0)).expect("a port");
    let url = format!("http://127.0.0.1:{}", silent.local_addr().expect("a port").port());
    let world = World::new(&json!({ "targets": { "http": [
        { "name": "api", "baseUrl": url, "allow": ["GET /slow"] }
    ] } }));
    let running = run(&world.env, all(), |_| {});
    running.ready().await;
    let call = asks(&world, "http", "api", json!({ "method": "GET", "path": "/slow" }));
    until("the call runs", || logged(&world, "call_start").len() == 1).await;
    stopped_with(running, &world, 1).await;
    call.await.expect("answered");
}

// The stopped review is a call that the owner sees: DIFFERENCES.md, Node does not count it.
#[tokio::test(flavor = "multi_thread")]
async fn a_call_that_waits_for_its_review_is_counted_as_denied() {
    let silent = TcpListener::bind(("127.0.0.1", 0)).expect("a port");
    let url = format!("http://127.0.0.1:{}/v1", silent.local_addr().expect("a port").port());
    let world = World::new(&json!({
        "reviewers": { "r1": { "baseUrl": url, "model": "made-up", "timeoutSeconds": 30 } },
        "targets": { "command": [{ "name": "tool", "program": "/bin/echo", "allow": ["hello"],
            "review": { "reviewer": "r1", "policy": "read only" } }] },
    }));
    let running = run(&world.env, all(), |_| {});
    running.ready().await;
    let call = asks(&world, "command", "tool", "goodbye".into());
    let asked = tokio::task::spawn_blocking(move || silent.accept().map(|got| (got, silent)));
    let _held = asked.await.expect("a task").expect("the request of the review");
    let err = stopped_with(running, &world, 1).await;
    assert!(err.contains("CLOSING"), "{err}");
    call.await.expect("answered");
}

/// A terminal of the width of 120.
#[derive(Default)]
struct Tty(Mutex<String>);

impl Stream for Tty {
    fn write(&self, text: &str) -> std::io::Result<()> {
        self.0.lock().expect("a lock").push_str(text);
        Ok(())
    }
    fn is_tty(&self) -> bool {
        true
    }
    fn columns(&self) -> Option<u64> {
        Some(120)
    }
    fn rows(&self) -> Option<u64> {
        Some(40)
    }
    fn device(&self) -> Option<u64> {
        None
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_started_row_of_a_call_that_a_stop_cuts_gets_its_result() {
    let world = command("/bin/sleep", json!({}));
    let out = Arc::new(Tty::default());
    let stream = out.clone();
    let running = run(&world.env, all(), |host| host.io.stdout = stream);
    let text = || out.0.lock().expect("a lock").clone();
    until("the session", || text().contains("Ctrl-C closes")).await;
    let call = asks(&world, "command", "tool", "30".into());
    until("the STARTED row", || text().contains("STARTED")).await;
    let before = text().len();
    stopped_with(running, &world, 1).await;
    let after = text()[before..].to_owned();
    assert!(after.contains("DENIED"), "{after:?}");
    call.await.expect("answered");
}
