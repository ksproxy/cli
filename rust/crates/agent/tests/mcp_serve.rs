//! `serve`: what stops it, and what the comparison of request lines does not reach. From test/mcp-stop, mcp-extra,
//! mcp and mcp-direct.

use ksp_agent::mcp::{
    Backend, How, LIST_POLL, Line, ListSource, ListWatch, OneList, OneProject, SERVER_VERSION, handle_message,
    read_line, serve,
};
use ksp_agent::session_tools::SessionStamp;
use ksp_agent::stdio::{Signals, stop_signals};
use ksp_base::broker::{Answer, CallAnswer};
use ksp_base::checks::InventoryError;
use ksp_base::traits::{Boxed, CallOptions, Kinds, Reviewed, SessionLink, Stop};
use ksp_base::{Object, js};
use serde_json::{Value, json};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, DuplexStream, ReadBuf};
use tokio::sync::mpsc;

mod common;
use common::{Late, Link, World, diff_kinds};

const NO_KEY: fn(&ksp_base::Env) -> Option<String> = |_| None;

fn load(_file: &str) -> Result<(Kinds, Object), InventoryError> {
    Err(InventoryError("not read".to_owned()))
}

fn call_line(id: u64, tool: &str, args: Value) -> String {
    let request =
        json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": tool, "arguments": args}});
    format!("{}\n", js::stringify(&request))
}

fn ping(id: u64) -> String {
    format!("{{\"jsonrpc\":\"2.0\",\"id\":{id},\"method\":\"ping\"}}\n")
}

/// A world with a target of the fake kind whose program waits for ever, until the pipe in place of its output is
/// written.
fn stalling(name: &str) -> World {
    let world = World::new(name);
    world.session(json!([{"kind": "fake", "name": "one", "description": "", "allow": "any", "state": "up"}]));
    let pipe = world.dir.at("st/session/out");
    ksp_base::exec::run_sync("mkfifo", &[&pipe], &world.env, Duration::from_secs(10)).expect("mkfifo");
    world.dir.write("st/session/err", "");
    world
}

async fn started(world: &World) {
    for _ in 0..500 {
        if !world.audit().is_empty() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the call did not start");
}

/// Serves `world` until it ends; gives the exit code.
async fn run<R, W>(world: &World, link: &Link, kinds: &Kinds, input: R, output: W, signals: &mut Signals) -> i32
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let say = |line: &str| world.say(line);
    let backend = OneProject {
        kinds,
        link,
        env: &world.env,
        load_inventory: &load,
        stderr: &say,
        key_file: &NO_KEY,
        only: None,
    };
    let watch = ListWatch::new(OneList {
        kinds,
        env: &world.env,
        load_inventory: &load,
        session: SessionStamp::default(),
    });
    tokio::time::timeout(
        Duration::from_secs(20),
        serve(input, output, &backend, watch, LIST_POLL, signals),
    )
    .await
    .expect("serve ends")
}

async fn all(mut from: DuplexStream) -> String {
    let mut text = String::new();
    from.read_to_string(&mut text).await.expect("text");
    text
}

fn ids(text: &str) -> Vec<Value> {
    text.lines()
        .map(|l| js::parse(l).expect("JSON")["id"].clone())
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_signal_during_a_call_ends_the_program_logs_the_end_and_gives_its_code() {
    for (number, code) in [(libc::SIGTERM, 143), (libc::SIGINT, 130), (libc::SIGHUP, 129)] {
        let world = stalling(&format!("signal-{number}"));
        let (kinds, link) = (diff_kinds(), Link::default());
        let (mut client, input) = tokio::io::duplex(4096);
        let (output, taken) = tokio::io::duplex(4096);
        let (send, mut signals) = mpsc::unbounded_channel();
        let line = call_line(1, "fake_exec", json!({"target": "one", "command": "ls"}));
        client.write_all(format!("{line}{}", ping(2)).as_bytes()).await.unwrap();
        let stop = async {
            started(&world).await;
            send.send(number).unwrap();
        };
        let (got, ()) = tokio::join!(run(&world, &link, &kinds, input, output, &mut signals), stop);
        assert_eq!(got, code);
        assert_eq!(all(taken).await, "", "nothing is written after a stop");
        let log = world.audit();
        assert_eq!(
            (log.len(), &log[1]["exitCode"], &log[1]["decision"]),
            (2, &Value::Null, &json!("allowed"))
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_signal_while_no_call_runs_ends_the_server_with_the_input_open() {
    let world = World::new("signal-idle");
    let (kinds, link) = (diff_kinds(), Link::default());
    let (_client, input) = tokio::io::duplex(64);
    let (send, mut signals) = mpsc::unbounded_channel();
    send.send(libc::SIGINT).unwrap();
    assert_eq!(run(&world, &link, &kinds, input, Vec::new(), &mut signals).await, 130);
}

/// A backend whose call never ends.
struct Stuck;

impl Backend for Stuck {
    fn instructions(&self) -> Result<String, String> {
        Err("no start command".to_owned())
    }
    fn tools(&self) -> Result<Vec<Value>, String> {
        Err("no list".to_owned())
    }
    fn call<'a>(&'a self, _name: &'a str, _args: &'a Value, _how: How) -> Boxed<'a, Answer> {
        Box::pin(std::future::pending())
    }
}

struct Never;

impl ListSource for Never {
    fn watches(&mut self) -> bool {
        false
    }
    fn stamp(&mut self) -> Result<String, String> {
        Err("never".to_owned())
    }
    fn tools(&mut self) -> Result<Vec<Value>, String> {
        Err("never".to_owned())
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_signal_does_not_wait_for_the_call_and_the_code_is_that_of_the_first() {
    let line = call_line(1, "x", json!({}));
    let (send, mut signals) = mpsc::unbounded_channel();
    send.send(libc::SIGTERM).unwrap();
    send.send(libc::SIGINT).unwrap();
    let (mut client, input) = tokio::io::duplex(4096);
    client.write_all(line.as_bytes()).await.unwrap();
    let watch = ListWatch::new(Never);
    // The line is read before the first signal is looked at.
    let serving = serve(input, Vec::new(), &Stuck, watch, LIST_POLL, &mut signals);
    let code = tokio::time::timeout(Duration::from_secs(20), serving)
        .await
        .expect("serve ends");
    assert_eq!(code, 143);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_error_while_a_message_is_handled_is_an_internal_error() {
    for (method, problem) in [("initialize", "no start command"), ("tools/list", "no list")] {
        let message = json!({"jsonrpc": "2.0", "id": 5, "method": method});
        let got = handle_message(&message, &Stuck, How::default(), false).await.unwrap();
        let error = json!({"code": -32603, "message": format!("Internal error: {problem}")});
        assert_eq!(got, json!({"jsonrpc": "2.0", "id": 5, "error": error}));
    }
    let package: Value = ksp_base::js::parse(include_str!("../../../../package.json")).expect("package.json");
    assert_eq!(Some(SERVER_VERSION), package["version"].as_str());
}

/// An output that fails.
struct Broken;

impl AsyncWrite for Broken {
    fn poll_write(self: Pin<&mut Self>, _: &mut Context<'_>, _: &[u8]) -> Poll<std::io::Result<usize>> {
        Poll::Ready(Err(std::io::ErrorKind::BrokenPipe.into()))
    }
    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Poll::Ready(Ok(()))
    }
    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_client_that_is_gone_at_an_answer_starts_no_further_call() {
    let world = stalling("gone-at-answer");
    let (kinds, link) = (diff_kinds(), Link::default());
    let lines = format!(
        "{}{}",
        ping(1),
        call_line(2, "fake_exec", json!({"target": "one", "command": "ls"}))
    );
    let (_send, mut signals) = mpsc::unbounded_channel();
    assert_eq!(
        run(&world, &link, &kinds, lines.as_bytes(), Broken, &mut signals).await,
        0
    );
    assert!(world.audit().is_empty());
}

/// An input that fails once the given bytes are read and the trigger came.
struct Failing {
    bytes: Vec<u8>,
    fail: Pin<Box<dyn Future<Output = ()> + Send>>,
}

impl AsyncRead for Failing {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        if !self.bytes.is_empty() {
            let bytes = std::mem::take(&mut self.bytes);
            buf.put_slice(&bytes);
            return Poll::Ready(Ok(()));
        }
        self.fail
            .as_mut()
            .poll(cx)
            .map(|()| Err(std::io::ErrorKind::ConnectionReset.into()))
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_client_whose_input_fails_ends_the_program_of_the_running_call() {
    let world = stalling("input-fails");
    let (kinds, link) = (diff_kinds(), Link::default());
    let bytes = call_line(1, "fake_exec", json!({"target": "one", "command": "ls"})).into_bytes();
    let fail = Box::pin(tokio::time::sleep(Duration::from_millis(400)));
    let (output, taken) = tokio::io::duplex(4096);
    let (_send, mut signals) = mpsc::unbounded_channel();
    assert_eq!(
        run(&world, &link, &kinds, Failing { bytes, fail }, output, &mut signals).await,
        0
    );
    assert_eq!(all(taken).await, "");
    assert_eq!(world.audit().len(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn at_the_end_of_the_input_every_call_is_answered_once_the_client_takes_it() {
    let world = World::new("input-ends");
    let (kinds, link) = (diff_kinds(), Link::default());
    let lines: String = (1..=50).map(ping).collect();
    // The client reads late and in small pieces, so that the output stands still while the input is read.
    let (output, taken) = tokio::io::duplex(16);
    let (_send, mut signals) = mpsc::unbounded_channel();
    let slow = async {
        tokio::time::sleep(Duration::from_millis(500)).await;
        all(taken).await
    };
    let (code, text) = tokio::join!(run(&world, &link, &kinds, lines.as_bytes(), output, &mut signals), slow);
    assert_eq!(code, 0);
    assert_eq!(ids(&text), (1..=50).map(Value::from).collect::<Vec<_>>());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_signal_ends_the_wait_for_a_client_that_takes_nothing() {
    let world = World::new("client-stands");
    let (kinds, link) = (diff_kinds(), Link::default());
    let lines: String = (1..=5).map(ping).collect();
    let (output, _taken) = tokio::io::duplex(16);
    let (send, mut signals) = mpsc::unbounded_channel();
    let stop = async {
        tokio::time::sleep(Duration::from_millis(800)).await;
        send.send(libc::SIGTERM).unwrap();
    };
    let (code, ()) = tokio::join!(run(&world, &link, &kinds, lines.as_bytes(), output, &mut signals), stop);
    assert_eq!(code, 143);
}

/// A list that changes when the test says so.
#[derive(Clone)]
struct Changing(Arc<Mutex<(u32, u32)>>);

impl ListSource for Changing {
    fn watches(&mut self) -> bool {
        true
    }
    fn stamp(&mut self) -> Result<String, String> {
        Ok(self.0.lock().unwrap().0.to_string())
    }
    fn tools(&mut self) -> Result<Vec<Value>, String> {
        Ok(vec![json!(self.0.lock().unwrap().1)])
    }
}

#[test]
fn a_notification_only_when_the_list_really_changed_and_only_once_a_list_was_given() {
    let state = Arc::new(Mutex::new((0, 0)));
    let mut watch = ListWatch::new(Changing(state.clone()));
    let set = |stamp, list| *state.lock().unwrap() = (stamp, list);
    assert!(watch.declare() && !watch.started());
    watch.start();
    assert!(watch.started());
    set(1, 1);
    assert_eq!(watch.tick(), None, "nothing was given yet");
    watch.gave(&json!([1]));
    set(2, 1);
    assert_eq!(watch.tick(), None, "the list given is the list now");
    set(2, 2);
    assert_eq!(watch.tick(), None, "the stamp did not change");
    set(3, 2);
    let changed = "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/tools/list_changed\"}\n";
    assert_eq!(watch.tick(), Some(changed));
    set(4, 2);
    assert_eq!(watch.tick(), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_server_announces_a_changed_list_also_while_a_call_runs() {
    let state = Arc::new(Mutex::new((0, 0)));
    let watch = ListWatch::new(Changing(state.clone()));
    let (mut client, input) = tokio::io::duplex(4096);
    let (output, mut taken) = tokio::io::duplex(4096);
    let (send, mut signals) = mpsc::unbounded_channel();
    let lines = [
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize"}"#,
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
    ];
    let talk = async {
        client
            .write_all(format!("{}\n", lines.join("\n")).as_bytes())
            .await
            .unwrap();
        let mut text = String::new();
        let mut piece = [0u8; 4096];
        let mut read_until = async |wanted: &str, text: &mut String| {
            while !text.contains(wanted) {
                let n = taken.read(&mut piece).await.unwrap();
                text.push_str(std::str::from_utf8(&piece[..n]).unwrap());
            }
        };
        read_until("\"id\":2", &mut text).await;
        *state.lock().unwrap() = (1, 1);
        read_until("list_changed", &mut text).await;
        client.write_all(call_line(3, "x", json!({})).as_bytes()).await.unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
        *state.lock().unwrap() = (2, 2);
        text.clear();
        read_until("list_changed", &mut text).await;
        send.send(libc::SIGTERM).unwrap();
        send.send(libc::SIGTERM).unwrap();
    };
    /// As Stuck, with the two answers that the start of a client needs.
    struct Listed;
    impl Backend for Listed {
        fn instructions(&self) -> Result<String, String> {
            Ok(String::new())
        }
        fn tools(&self) -> Result<Vec<Value>, String> {
            Ok(vec![json!(0)])
        }
        fn call<'a>(&'a self, _: &'a str, _: &'a Value, _: How) -> Boxed<'a, Answer> {
            Box::pin(std::future::pending())
        }
    }
    let serving = serve(input, output, &Listed, watch, Duration::from_millis(10), &mut signals);
    let (code, ()) = tokio::time::timeout(Duration::from_secs(20), async { tokio::join!(serving, talk) })
        .await
        .expect("serve ends");
    assert_eq!(code, 143);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_signal_of_the_process_stops_the_server() {
    let world = World::new("own-signal");
    let (kinds, link) = (diff_kinds(), Link::default());
    let (_client, input) = tokio::io::duplex(64);
    let mut signals = stop_signals().expect("the signals");
    let stop = async {
        tokio::time::sleep(Duration::from_millis(100)).await;
        let own = i32::try_from(std::process::id()).unwrap();
        ksp_base::session::signal(own, libc::SIGHUP).unwrap();
    };
    let (code, ()) = tokio::join!(run(&world, &link, &kinds, input, Vec::new(), &mut signals), stop);
    assert_eq!(code, 129);
}

// What Rust does not read as Node does: nothing is carried out (DIFFERENCES.md).
#[test]
fn a_line_that_only_node_reads_is_a_parse_error() {
    let answered = |line: &str| match read_line(line) {
        Line::Answer(response) => response.map(|r| js::stringify(&r)),
        Line::Message(_) => Some("a message".to_owned()),
    };
    let error = |id: &str| {
        Some(format!(
            "{{\"jsonrpc\":\"2.0\",\"id\":{id},\"error\":{{\"code\":-32700,\"message\":\"Parse error\"}}}}"
        ))
    };
    let half =
        r#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"x","arguments":{"command":"\ud800"}}}"#;
    assert_eq!(answered(half), error("7"));
    assert_eq!(answered(r#"{"jsonrpc":"2.0","method":"ping","x":"\udc00"}"#), None);
    assert_eq!(answered(r#"{"jsonrpc":"2.0","id":1,"result":"\udc00"}"#), None);
    let invalid = r#"{"jsonrpc":"1.0","id":"a","method":"ping","x":"\udc00"}"#;
    assert!(answered(invalid).unwrap().contains("-32600"));
    let deep = format!(
        r#"{{"jsonrpc":"2.0","id":1,"method":"ping","params":{}{}}}"#,
        "[".repeat(200),
        "]".repeat(200)
    );
    assert_eq!(answered(&deep), error("null"));
    assert_eq!(
        answered(r#"{"jsonrpc":"2.0","id":1e400,"method":"ping"}"#),
        error("null")
    );
}

/// A reviewer that never answers; it ends only when the caller leaves.
struct Silent;

impl SessionLink for Silent {
    fn call<'a>(&'a self, _: &'a str, _: &'a Value, _: Duration, _: CallOptions<'a>) -> Boxed<'a, CallAnswer> {
        Box::pin(std::future::pending())
    }
    fn review<'a>(&'a self, _: &'a str, _: &'a Value, _: Duration, leave: Option<Stop>) -> Boxed<'a, Reviewed> {
        Box::pin(async {
            ksp_base::traits::stopped(leave.expect("a server on stdin and stdout leaves")).await;
            Reviewed::Not {
                short: "review not available".to_owned(),
            }
        })
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_signal_ends_the_wait_for_the_reviewer() {
    let world = World::new("leave-review");
    world.session(
        json!([{"kind": "fake", "name": "one", "description": "", "allow": [], "review": true, "state": "up"}]),
    );
    let kinds = diff_kinds();
    let backend = OneProject {
        kinds: &kinds,
        link: &Silent,
        env: &world.env,
        load_inventory: &load,
        stderr: &|_| {},
        key_file: &NO_KEY,
        only: None,
    };
    let (mut client, input) = tokio::io::duplex(4096);
    let line = call_line(1, "fake_exec", json!({"target": "one", "command": "ls"}));
    client.write_all(line.as_bytes()).await.unwrap();
    let (send, mut signals) = mpsc::unbounded_channel();
    let stop = async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        send.send(libc::SIGINT).unwrap();
    };
    let watch = ListWatch::new(Never);
    let serving = serve(input, Vec::new(), &backend, watch, LIST_POLL, &mut signals);
    let (code, ()) = tokio::time::timeout(Duration::from_secs(20), async { tokio::join!(serving, stop) })
        .await
        .expect("serve ends");
    assert_eq!(code, 130);
    assert_eq!(world.audit()[0]["decision"], "refused");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_input_that_fails_while_nothing_runs_ends_with_0() {
    let world = World::new("input-fails-idle");
    let (kinds, link) = (diff_kinds(), Link::default());
    let input = Failing {
        bytes: Vec::new(),
        fail: Box::pin(std::future::ready(())),
    };
    let (_send, mut signals) = mpsc::unbounded_channel();
    assert_eq!(run(&world, &link, &kinds, input, Vec::new(), &mut signals).await, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_client_that_goes_while_answers_wait_for_it_ends_the_server() {
    let world = World::new("client-goes");
    let (kinds, link) = (diff_kinds(), Link::default());
    let lines: String = (1..=5).map(ping).collect();
    let (output, taken) = tokio::io::duplex(16);
    let (_send, mut signals) = mpsc::unbounded_channel();
    let go = async {
        tokio::time::sleep(Duration::from_millis(900)).await;
        drop(taken);
    };
    let (code, ()) = tokio::join!(run(&world, &link, &kinds, lines.as_bytes(), output, &mut signals), go);
    assert_eq!(code, 0);
}

/// An output that takes nothing and says so without an error.
struct Full;

impl AsyncWrite for Full {
    fn poll_write(self: Pin<&mut Self>, _: &mut Context<'_>, _: &[u8]) -> Poll<std::io::Result<usize>> {
        Poll::Ready(Ok(0))
    }
    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Poll::Ready(Ok(()))
    }
    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_output_that_takes_no_byte_is_a_client_that_is_gone() {
    let world = World::new("full");
    let (kinds, link) = (diff_kinds(), Link::default());
    let (_send, mut signals) = mpsc::unbounded_channel();
    assert_eq!(
        run(&world, &link, &kinds, ping(1).as_bytes(), Full, &mut signals).await,
        0
    );
}

// The poll of one project: a notification when the session gets a tool and when it goes (test/mcp-direct.test.js).
#[test]
fn the_list_of_one_project_is_watched_through_its_session() {
    let world = World::new("watch-project");
    let kinds = diff_kinds();
    world.dir.write("cfg/inventory.json", "{}");
    let load = |_: &str| -> Result<(Kinds, Object), InventoryError> {
        let inventory = js::parse(r#"{"mcp":[{}]}"#).unwrap();
        Ok((diff_kinds(), inventory.as_object().cloned().unwrap()))
    };
    let mut watch = ListWatch::new(OneList {
        kinds: &kinds,
        env: &world.env,
        load_inventory: &load,
        session: SessionStamp::default(),
    });
    assert!(watch.declare());
    let backend = OneProject {
        kinds: &kinds,
        link: &Link::default(),
        env: &world.env,
        load_inventory: &load,
        stderr: &|_| {},
        key_file: &NO_KEY,
        only: None,
    };
    watch.gave(&Value::Array(backend.tools().unwrap()));
    assert_eq!(watch.tick(), None);
    world.session(json!([]));
    assert_eq!(watch.tick(), None, "a session without tools");
    let definition = json!({"name": "jira__get", "description": "d", "inputSchema": {"type": "object"}});
    let file = json!({"version": 1, "pid": std::process::id(), "processStartedAt": null,
        "tools": [{"target": "jira", "tool": "get", "timeoutSeconds": 7, "definition": definition}]});
    world.dir.write("st/session/mcp-tools.json", js::stringify(&file));
    assert!(watch.tick().is_some(), "one tool more");
    std::fs::remove_file(world.dir.at("st/session/session.json")).unwrap();
    assert!(watch.tick().is_some(), "the session ended");
}

/// An output whose reader takes nothing, then is gone: each write after that fails at once. It counts them, so that a
/// server that tries again and again fails the test.
struct Gone {
    at: std::time::Instant,
    failed: u32,
}

impl AsyncWrite for Gone {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, _: &[u8]) -> Poll<std::io::Result<usize>> {
        if self.at.elapsed() < Duration::from_millis(400) {
            let waker = cx.waker().clone();
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(50)).await;
                waker.wake();
            });
            return Poll::Pending;
        }
        self.failed += 1;
        assert!(self.failed < 100, "the server writes on to a client that is gone");
        Poll::Ready(Err(std::io::ErrorKind::BrokenPipe.into()))
    }
    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Poll::Pending
    }
    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_client_that_goes_during_a_call_with_an_answer_unread_ends_the_server_and_the_call() {
    let world = stalling("gone-during-call");
    let (kinds, link) = (diff_kinds(), Link::default());
    let lines = format!(
        "{}{}",
        ping(1),
        call_line(2, "fake_exec", json!({"target": "one", "command": "ls"}))
    );
    let (_send, mut signals) = mpsc::unbounded_channel();
    let output = Gone {
        at: std::time::Instant::now(),
        failed: 0,
    };
    assert_eq!(
        run(&world, &link, &kinds, lines.as_bytes(), output, &mut signals).await,
        0
    );
    assert_eq!(world.audit().len(), 2, "the end of the call is in the log");
}

// As Node: a character that the end of the input cut is dropped, judged by its first byte alone; any other wrong byte is
// U+FFFD. The answers are those of readline of Node 24.
#[tokio::test]
async fn a_character_cut_at_the_end_of_the_input_is_dropped() {
    let cases: &[(&[u8], &[&str])] = &[
        (b"a\xc3", &["a"]),
        (b"a\xe2\x82", &["a"]),
        (b"a\xf0\x9f\x98", &["a"]),
        (b"a\xf0", &["a"]),
        (b"\xc3", &[]),
        (b"a\xed\xa0", &["a"]),
        (b"a\xe0\x80", &["a"]),
        (b"a\xf4\x90", &["a"]),
        (b"a\xff", &["a\u{fffd}"]),
        (b"a\x80", &["a\u{fffd}"]),
        (b"a\xc0", &["a"]),
        (b"a\xc3\n", &["a\u{fffd}"]),
        (b"a\xe2\x80", &["a"]),
        (b"a\n\xe2\x82", &["a"]),
        ("é€😀".as_bytes(), &["é€😀"]),
    ];
    for (bytes, want) in cases {
        let mut lines = ksp_agent::stdio::Lines::new(*bytes);
        let mut got = Vec::new();
        while let Some(line) = lines.next().await.unwrap() {
            got.push(line);
        }
        assert_eq!(got, *want, "{bytes:x?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_program_of_ksproxy_mcp_ends_with_its_session() {
    let world = stalling("serve-session-ends");
    let (kinds, link) = (diff_kinds(), Link::default());
    let line = call_line(1, "fake_exec", json!({"target": "one", "command": "ls"}));
    let (output, taken) = tokio::io::duplex(4096);
    let (_send, mut signals) = mpsc::unbounded_channel();
    let end = async {
        started(&world).await;
        std::fs::remove_file(world.dir.at("st/session/session.json")).unwrap();
    };
    let serving = run(&world, &link, &kinds, line.as_bytes(), output, &mut signals);
    let (code, (), text) = tokio::join!(serving, end, all(taken));
    assert_eq!(code, 0);
    assert!(
        text.contains("REFUSED (fake one): the session stopped during the call"),
        "{text}"
    );
}

// Lines that were read while a call ran are not carried out once the answer of that call cannot be written.
#[tokio::test(flavor = "multi_thread")]
async fn a_write_that_fails_with_lines_waiting_starts_none_of_them() {
    let world = stalling("gone-with-lines");
    let (kinds, link) = (diff_kinds(), Link::default());
    let call = |id| call_line(id, "fake_exec", json!({"target": "one", "command": "ls"}));
    let lines = format!("{}{}", call(1), call(2));
    let (_send, mut signals) = mpsc::unbounded_channel();
    let release = async {
        started(&world).await;
        tokio::time::sleep(Duration::from_millis(200)).await;
        let pipe = world.dir.at("st/session/out");
        tokio::task::spawn_blocking(move || std::fs::write(pipe, "done\n").unwrap())
            .await
            .unwrap();
    };
    let serving = run(&world, &link, &kinds, lines.as_bytes(), Broken, &mut signals);
    let (code, ()) = tokio::join!(serving, release);
    assert_eq!(code, 0);
    assert_eq!(world.audit().len(), 2, "only the first call ran");
}

// A client that reads late holds up no call: only an answer that goes to an output with nothing in it is waited for.
#[tokio::test(flavor = "multi_thread")]
async fn a_client_that_reads_late_holds_up_no_call() {
    let world = World::new("reads-late");
    world.session(json!([]));
    let (kinds, link) = (diff_kinds(), Link::default());
    let lines: String = (1..=60)
        .map(|id| call_line(id, "fake_exec", json!({"target": "no", "command": "ls"})))
        .collect();
    let (output, taken) = tokio::io::duplex(16);
    let (_send, mut signals) = mpsc::unbounded_channel();
    let slow = async {
        let started = std::time::Instant::now();
        while world.audit().len() < 60 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let time = started.elapsed();
        (time, all(taken).await)
    };
    let (code, (time, text)) = tokio::join!(run(&world, &link, &kinds, lines.as_bytes(), output, &mut signals), slow);
    assert_eq!((code, text.lines().count()), (0, 60));
    assert!(time < Duration::from_secs(2), "{time:?}");
}

/// A list that changes without a change of its stamp, as an inventory does for one project.
#[derive(Clone)]
struct Inventory(Arc<Mutex<u32>>);

impl ListSource for Inventory {
    fn watches(&mut self) -> bool {
        true
    }
    fn stamp(&mut self) -> Result<String, String> {
        Ok("the same".to_owned())
    }
    fn tools(&mut self) -> Result<Vec<Value>, String> {
        Ok(vec![json!(*self.0.lock().unwrap())])
    }
}

// The first look comes one poll after the start, as the timer of Node: a change before it is announced.
#[tokio::test(flavor = "multi_thread")]
async fn a_change_before_the_first_look_is_announced() {
    struct Listed(Inventory);
    impl Backend for Listed {
        fn instructions(&self) -> Result<String, String> {
            Ok(String::new())
        }
        fn tools(&self) -> Result<Vec<Value>, String> {
            self.0.clone().tools()
        }
        fn call<'a>(&'a self, _: &'a str, _: &'a Value, _: How) -> Boxed<'a, Answer> {
            Box::pin(std::future::pending())
        }
    }
    let inventory = Inventory(Arc::new(Mutex::new(0)));
    let (backend, watch) = (Listed(inventory.clone()), ListWatch::new(inventory.clone()));
    let (mut client, input) = tokio::io::duplex(4096);
    let (output, mut taken) = tokio::io::duplex(4096);
    let (send, mut signals) = mpsc::unbounded_channel();
    let lines = [
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize"}"#,
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
    ];
    let talk = async {
        client
            .write_all(format!("{}\n", lines.join("\n")).as_bytes())
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
        *inventory.0.lock().unwrap() = 1;
        let mut text = String::new();
        let mut piece = [0u8; 4096];
        let wait = async {
            while !text.contains("list_changed") {
                let n = taken.read(&mut piece).await.unwrap();
                text.push_str(std::str::from_utf8(&piece[..n]).unwrap());
            }
        };
        let announced = tokio::time::timeout(Duration::from_secs(5), wait).await.is_ok();
        send.send(libc::SIGTERM).unwrap();
        announced
    };
    let serving = serve(input, output, &backend, watch, Duration::from_millis(600), &mut signals);
    let (code, announced) = tokio::time::timeout(Duration::from_secs(20), async { tokio::join!(serving, talk) })
        .await
        .expect("serve ends");
    assert_eq!((code, announced), (143, true));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_client_that_is_gone_shows_late_and_still_starts_no_call() {
    let world = stalling("late-gone");
    let (kinds, link) = (diff_kinds(), Link::default());
    let lines = format!(
        "{}{}",
        ping(1),
        call_line(2, "fake_exec", json!({"target": "one", "command": "ls"}))
    );
    let (_send, mut signals) = mpsc::unbounded_channel();
    let (mut mine, input) = tokio::io::duplex(1 << 16);
    // Sent after the server has been up for longer than the wait: the time counts from the answer, not from the start.
    let talking = async {
        tokio::time::sleep(Duration::from_millis(200)).await;
        mine.write_all(lines.as_bytes()).await.unwrap();
        mine
    };
    let serving = run(&world, &link, &kinds, input, Late::default(), &mut signals);
    let (code, _) = tokio::join!(serving, talking);
    assert_eq!(code, 0);
    assert!(world.audit().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn messages_do_not_put_off_the_look_at_the_list() {
    let state = Arc::new(Mutex::new((0, 0)));
    let watch = ListWatch::new(Changing(state.clone()));
    let backend = Plain;
    let (mut client, input) = tokio::io::duplex(1 << 16);
    let (output, mut taken) = tokio::io::duplex(1 << 16);
    let (send, mut signals) = mpsc::unbounded_channel();
    let talk = async {
        let lines = [
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize"}"#,
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        ];
        client
            .write_all(format!("{}\n", lines.join("\n")).as_bytes())
            .await
            .unwrap();
        // A list is given, and then changes.
        watch_given(&mut client, &mut taken).await;
        *state.lock().unwrap() = (1, 1);
        let mut text = String::new();
        let mut piece = [0u8; 4096];
        let announced = tokio::time::timeout(Duration::from_secs(3), async {
            while !text.contains("list_changed") {
                tokio::select! {
                    n = taken.read(&mut piece) => text.push_str(std::str::from_utf8(&piece[..n.unwrap()]).unwrap()),
                    () = tokio::time::sleep(Duration::from_millis(50)) => {
                        client.write_all(ping(9).as_bytes()).await.unwrap();
                    }
                }
            }
        })
        .await
        .is_ok();
        send.send(libc::SIGTERM).unwrap();
        announced
    };
    let serving = serve(input, output, &backend, watch, Duration::from_millis(300), &mut signals);
    let (_, announced) = tokio::time::timeout(Duration::from_secs(20), async { tokio::join!(serving, talk) })
        .await
        .expect("serve ends");
    assert!(announced);
}

/// A backend that lists one tool and whose calls never end.
struct Plain;

impl Backend for Plain {
    fn instructions(&self) -> Result<String, String> {
        Ok(String::new())
    }
    fn tools(&self) -> Result<Vec<Value>, String> {
        Ok(vec![json!(0)])
    }
    fn call<'a>(&'a self, _: &'a str, _: &'a Value, _: How) -> Boxed<'a, Answer> {
        Box::pin(std::future::pending())
    }
}

// Asks for the tool list and waits for the answer.
async fn watch_given(client: &mut DuplexStream, taken: &mut DuplexStream) {
    let list = "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/list\"}\n";
    client.write_all(list.as_bytes()).await.unwrap();
    let mut text = String::new();
    let mut piece = [0u8; 4096];
    while !text.contains("\"id\":2") {
        let n = taken.read(&mut piece).await.unwrap();
        text.push_str(std::str::from_utf8(&piece[..n]).unwrap());
    }
}
