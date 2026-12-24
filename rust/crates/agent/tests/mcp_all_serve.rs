//! `serve_all`: the order of calls, cancel and stop. From test/mcp-all.test.js.

use ksp_agent::all_projects::AllProjects;
use ksp_agent::mcp::LIST_POLL;
use ksp_agent::mcp_all::serve_all;
use ksp_base::broker::CallAnswer;
use ksp_base::checks::InventoryError;
use ksp_base::traits::{Boxed, CallOptions, Kinds, Reviewed, SessionLink, Stop};
use ksp_base::{Object, js};
use serde_json::{Value, json};
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::{Context, Poll};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWrite, AsyncWriteExt, DuplexStream};
use tokio::sync::mpsc;

mod common;
use common::{Late, Link, World, diff_kinds};

const NO_KEY: fn(&ksp_base::Env) -> Option<String> = |_| None;

fn load(_: &str) -> Result<(Kinds, Object), InventoryError> {
    Err(InventoryError("not read".to_owned()))
}

// A project whose one target runs a program that waits until something is written to the pipe.
fn project(world: &World, project: &str) {
    let target = json!({"kind": "fake", "name": "one", "description": "", "allow": "any", "state": "up"});
    world.dir.write(
        &format!("st/p/{project}/session/session.json"),
        js::stringify(&World::session_value(json!([target]))),
    );
    world.dir.write(&format!("st/p/{project}/session/err"), "");
    std::fs::create_dir_all(world.dir.at(&format!("st/p/{project}/logs"))).expect("the folder");
    world.dir.write(&format!("cfg/projects/{project}.json"), "{}");
    let pipe = world.dir.at(&format!("st/p/{project}/session/out"));
    ksp_base::exec::run_sync("mkfifo", &[&pipe], &world.env, Duration::from_secs(10)).expect("mkfifo");
}

// Lets the program that waits in a project go on.
async fn release(world: &World, project: &str) {
    let pipe = world.dir.at(&format!("st/p/{project}/session/out"));
    tokio::task::spawn_blocking(move || std::fs::write(pipe, "done\n").expect("written"))
        .await
        .expect("written");
}

fn log(world: &World, project: &str) -> Vec<Value> {
    let text = std::fs::read_to_string(world.dir.at(&format!("st/p/{project}/logs/audit.log"))).unwrap_or_default();
    text.lines().map(|l| js::parse(l).expect("JSON")).collect()
}

async fn until(what: &str, done: impl Fn() -> bool) {
    for _ in 0..1000 {
        if done() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("waited for {what}");
}

fn call(id: u64, project: &str) -> String {
    let params = json!({"name": "fake_exec", "arguments": {"target": format!("{project}/one"), "command": "ls"}});
    format!(
        "{}\n",
        js::stringify(&json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": params}))
    )
}

fn ping(id: u64) -> String {
    format!("{{\"jsonrpc\":\"2.0\",\"id\":{id},\"method\":\"ping\"}}\n")
}

fn cancel(id: u64) -> String {
    format!("{{\"jsonrpc\":\"2.0\",\"method\":\"notifications/cancelled\",\"params\":{{\"requestId\":{id}}}}}\n")
}

struct Client {
    input: DuplexStream,
    output: DuplexStream,
    text: String,
}

impl Client {
    async fn send(&mut self, lines: &str) {
        self.input.write_all(lines.as_bytes()).await.expect("sent");
    }

    fn ids(&self) -> Vec<u64> {
        let whole = self.text.split_inclusive('\n').filter(|l| l.ends_with('\n'));
        whole
            .map(|l| js::parse(l).expect("JSON")["id"].as_u64().expect("an id"))
            .collect()
    }

    async fn answered(&mut self, count: usize) -> Vec<u64> {
        while self.ids().len() < count {
            let mut piece = [0u8; 4096];
            let n = self.output.read(&mut piece).await.expect("read");
            assert!(n > 0, "the server ended");
            self.text.push_str(std::str::from_utf8(&piece[..n]).expect("text"));
        }
        self.ids()
    }
}

/// Serves three projects while `talk` talks; gives the exit code and what was written.
async fn session<F>(
    name: &str,
    talk: impl FnOnce(std::sync::Arc<World>, Client, mpsc::UnboundedSender<i32>) -> F,
) -> (i32, Client, std::sync::Arc<World>)
where
    F: Future<Output = Client>,
{
    let world = std::sync::Arc::new(World::new(name));
    for name in ["shop", "ops"] {
        project(&world, name);
    }
    let (kinds, link): (Kinds, Link) = (diff_kinds(), Link::default());
    let (mine, input) = tokio::io::duplex(1 << 16);
    let (output, theirs) = tokio::io::duplex(1 << 16);
    let client = Client {
        input: mine,
        output: theirs,
        text: String::new(),
    };
    let (send, mut signals) = mpsc::unbounded_channel();
    let all = AllProjects::new(&kinds, &link, &world.env, &load, &|_| {}, &NO_KEY);
    let serving = serve_all(input, output, &all, &world.env, LIST_POLL, &mut signals);
    let talking = talk(world.clone(), client, send);
    let (code, client) = tokio::time::timeout(Duration::from_secs(30), async { tokio::join!(serving, talking) })
        .await
        .expect("serve ends");
    (code, client, world.clone())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_delays_no_other_project_and_the_calls_of_one_run_one_after_the_other() {
    let (code, client, world) = session("all-order", |world, mut client, _send| async move {
        client
            .send(&format!(
                "{}{}{}{}",
                call(1, "shop"),
                call(2, "shop"),
                call(3, "ops"),
                ping(4)
            ))
            .await;
        assert_eq!(client.answered(1).await, [4], "ping waits for no call");
        until("both programs", || {
            log(&world, "shop").len() == 1 && log(&world, "ops").len() == 1
        })
        .await;
        release(&world, "ops").await;
        assert_eq!(client.answered(2).await, [4, 3]);
        assert_eq!(log(&world, "shop").len(), 1, "the second call of the project waits");
        release(&world, "shop").await;
        assert_eq!(client.answered(3).await, [4, 3, 1]);
        until("the second program", || log(&world, "shop").len() == 3).await;
        // The end of the input: the running call is answered, then it ends.
        client.input.shutdown().await.unwrap();
        release(&world, "shop").await;
        client.answered(4).await;
        client
    })
    .await;
    assert_eq!((code, client.ids()), (0, vec![4, 3, 1, 2]));
    assert_eq!(log(&world, "shop").len(), 4);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cancel_drops_a_call_that_waits_and_changes_nothing_for_one_that_runs() {
    let (code, client, world) = session("all-cancel", |world, mut client, _send| async move {
        client
            .send(&format!(
                "{}{}{}{}",
                call(1, "shop"),
                call(2, "shop"),
                cancel(2),
                cancel(1)
            ))
            .await;
        // A cancel reaches only the calls that came before it.
        client.send(&format!("{}{}", cancel(3), call(3, "shop"))).await;
        until("the program", || log(&world, "shop").len() == 1).await;
        release(&world, "shop").await;
        client.answered(1).await;
        until("the program of the third", || log(&world, "shop").len() == 3).await;
        release(&world, "shop").await;
        client.answered(2).await;
        client.input.shutdown().await.unwrap();
        client
    })
    .await;
    assert_eq!((code, client.ids()), (0, vec![1, 3]));
    assert_eq!(log(&world, "shop").len(), 4, "the cancelled call never started");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_signal_ends_the_programs_of_both_projects_and_drops_what_waits() {
    let (code, client, world) = session("all-signal", |world, mut client, send| async move {
        client
            .send(&format!("{}{}{}", call(1, "shop"), call(2, "shop"), call(3, "ops")))
            .await;
        until("both programs", || {
            log(&world, "shop").len() == 1 && log(&world, "ops").len() == 1
        })
        .await;
        send.send(libc::SIGTERM).unwrap();
        client
    })
    .await;
    assert_eq!((code, client.ids()), (143, vec![]));
    assert_eq!(
        (log(&world, "shop").len(), log(&world, "ops").len()),
        (2, 2),
        "both ends are in the logs"
    );
}

/// An output that fails from its second write on.
struct OneAnswer(usize);

impl AsyncWrite for OneAnswer {
    fn poll_write(mut self: Pin<&mut Self>, _: &mut Context<'_>, buf: &[u8]) -> Poll<std::io::Result<usize>> {
        self.0 += 1;
        Poll::Ready(match self.0 {
            1 => Ok(buf.len()),
            _ => Err(std::io::ErrorKind::BrokenPipe.into()),
        })
    }
    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Poll::Ready(Ok(()))
    }
    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_answer_that_cannot_be_written_stops_the_calls_of_every_project() {
    let world = World::new("all-gone");
    for name in ["shop", "ops"] {
        project(&world, name);
    }
    let (kinds, link) = (diff_kinds(), Link::default());
    let (mut mine, input) = tokio::io::duplex(1 << 16);
    let (_send, mut signals) = mpsc::unbounded_channel();
    let all = AllProjects::new(&kinds, &link, &world.env, &load, &|_| {}, &NO_KEY);
    let serving = serve_all(input, OneAnswer(0), &all, &world.env, LIST_POLL, &mut signals);
    let talking = async {
        let lines = format!("{}{}{}{}", ping(9), call(1, "shop"), call(2, "shop"), call(3, "ops"));
        mine.write_all(lines.as_bytes()).await.unwrap();
        until("both programs", || {
            log(&world, "shop").len() == 1 && log(&world, "ops").len() == 1
        })
        .await;
        // The answer of the call that ends now is the write that fails.
        release(&world, "ops").await;
        mine
    };
    let (code, _mine) = tokio::time::timeout(Duration::from_secs(30), async { tokio::join!(serving, talking) })
        .await
        .expect("serve ends");
    assert_eq!(code, 0);
    assert_eq!(log(&world, "shop").len(), 2, "the waiting call never started");
}

/// An input that fails at once.
struct Failing;

impl tokio::io::AsyncRead for Failing {
    fn poll_read(
        self: Pin<&mut Self>,
        _: &mut Context<'_>,
        _: &mut tokio::io::ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        Poll::Ready(Err(std::io::ErrorKind::ConnectionReset.into()))
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_input_that_fails_is_a_client_that_is_gone() {
    let world = World::new("all-input");
    let (kinds, link) = (diff_kinds(), Link::default());
    let (_send, mut signals) = mpsc::unbounded_channel();
    let all = AllProjects::new(&kinds, &link, &world.env, &load, &|_| {}, &NO_KEY);
    let serving = serve_all(Failing, Vec::new(), &all, &world.env, LIST_POLL, &mut signals);
    let code = tokio::time::timeout(Duration::from_secs(10), serving)
        .await
        .expect("serve ends");
    assert_eq!(code, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_client_is_told_when_a_project_starts() {
    let (code, client, _world) = session("all-watch", |world, mut client, send| async move {
        let lines = [
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize"}"#,
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
        ];
        client.send(&format!("{}\n", lines.join("\n"))).await;
        client.answered(2).await;
        // A project with an MCP server appears.
        let definition = json!({"name": "jira__get", "description": "d", "inputSchema": {"type": "object"}});
        let file = json!({"version": 1, "pid": std::process::id(), "processStartedAt": null,
            "tools": [{"target": "jira", "tool": "get", "timeoutSeconds": 7, "definition": definition}]});
        world
            .dir
            .write("st/p/shop/session/mcp-tools.json", js::stringify(&file));
        while !client.text.contains("list_changed") {
            let mut piece = [0u8; 4096];
            let n = client.output.read(&mut piece).await.expect("read");
            client.text.push_str(std::str::from_utf8(&piece[..n]).expect("text"));
        }
        client.text.clear();
        send.send(libc::SIGINT).unwrap();
        client
    })
    .await;
    assert_eq!(code, 130);
    drop(client);
}

fn call_of(id: u64, project: &str, target: &str) -> String {
    let params = json!({"name": "fake_exec", "arguments": {"target": format!("{project}/{target}"), "command": "ls"}});
    format!(
        "{}\n",
        js::stringify(&json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": params}))
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn a_client_that_reads_late_holds_up_no_call() {
    let (code, client, _world) = session("all-reads-late", |world, mut client, _send| async move {
        // The output of this session holds 64 KiB; these answers are much more.
        let lines: String = (1..=600).map(|id| call_of(id, "shop", "no")).collect();
        let started = std::time::Instant::now();
        // Every call is in the log before the client reads one byte. A server that waited for the client would never
        // come there, and one that waited 100 ms after each call that finds the pipe full would take over 15 s: the
        // limit stands between that and a slow machine, which takes under 4 s.
        let calls = async {
            client.send(&lines).await;
            while log(&world, "shop").len() < 600 {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        let done = tokio::time::timeout(Duration::from_secs(10), calls).await;
        assert!(
            done.is_ok(),
            "{} calls after {:?}",
            log(&world, "shop").len(),
            started.elapsed()
        );
        client.answered(600).await;
        client.input.shutdown().await.unwrap();
        client
    })
    .await;
    assert_eq!((code, client.ids().len()), (0, 600));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_change_before_the_first_look_is_announced() {
    let (code, _client, _world) = session("all-first-look", |world, mut client, send| async move {
        let lines = [
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize"}"#,
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
        ];
        client.send(&format!("{}\n", lines.join("\n"))).await;
        client.answered(2).await;
        world.dir.write("cfg/projects/new.json", "{}");
        let started = std::time::Instant::now();
        while !client.text.contains("list_changed") && started.elapsed() < Duration::from_secs(5) {
            let mut piece = [0u8; 4096];
            let read = tokio::time::timeout(Duration::from_millis(100), client.output.read(&mut piece)).await;
            if let Ok(Ok(n)) = read {
                client.text.push_str(std::str::from_utf8(&piece[..n]).expect("text"));
            }
        }
        // The first look comes one poll after the start, not at once.
        assert!(started.elapsed() > Duration::from_secs(1), "{:?}", started.elapsed());
        send.send(libc::SIGTERM).unwrap();
        client
    })
    .await;
    assert_eq!(code, 143);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_panic_in_the_call_of_one_project_ends_no_server() {
    let (code, client, _world) = session("all-panic", |world, mut client, _send| async move {
        let target = json!({"kind": "fake", "name": "bad", "allow": "any", "state": "up", "panics_decide": true});
        world.dir.write(
            "st/p/ops/session/session.json",
            js::stringify(&World::session_value(json!([target]))),
        );
        client.send(&format!("{}{}", call_of(1, "ops", "bad"), ping(2))).await;
        client.answered(2).await;
        client.send(&ping(3)).await;
        client.answered(3).await;
        assert!(client.text.contains("internal error: the call could not be decided"));
        client.input.shutdown().await.unwrap();
        client
    })
    .await;
    assert_eq!((code, client.ids().len()), (0, 3));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_program_of_a_project_ends_with_its_session() {
    let (code, client, world) = session("all-session-ends", |world, mut client, _send| async move {
        client.send(&call(1, "shop")).await;
        until("the program", || log(&world, "shop").len() == 1).await;
        std::fs::remove_file(world.dir.at("st/p/shop/session/session.json")).unwrap();
        client.answered(1).await;
        client.input.shutdown().await.unwrap();
        client
    })
    .await;
    assert_eq!(code, 0);
    assert!(
        client.text.contains("the session stopped during the call"),
        "{}",
        client.text
    );
    assert_eq!(log(&world, "shop").len(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_that_waits_behind_an_answer_that_cannot_be_written_never_starts() {
    let world = World::new("all-behind");
    project(&world, "shop");
    let (kinds, link) = (diff_kinds(), Link::default());
    let (mut mine, input) = tokio::io::duplex(1 << 16);
    let (_send, mut signals) = mpsc::unbounded_channel();
    let all = AllProjects::new(&kinds, &link, &world.env, &load, &|_| {}, &NO_KEY);
    let serving = serve_all(input, OneAnswer(1), &all, &world.env, LIST_POLL, &mut signals);
    let talking = async {
        mine.write_all(format!("{}{}", call(1, "shop"), call(2, "shop")).as_bytes())
            .await
            .unwrap();
        until("the program", || log(&world, "shop").len() == 1).await;
        release(&world, "shop").await;
        mine
    };
    let (code, _mine) = tokio::time::timeout(Duration::from_secs(20), async { tokio::join!(serving, talking) })
        .await
        .expect("serve ends");
    assert_eq!(code, 0);
    assert_eq!(log(&world, "shop").len(), 2, "the waiting call never started");
}

/// A session that never answers a review, and ends its wait only when the caller leaves; a call never comes back.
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

// Serves a project with a reviewed target and a brokered one, and sends these signals once the call waits.
async fn silent(name: &str, line: String, numbers: &[i32]) -> i32 {
    let world = World::new(name);
    let reviewed = json!({"kind": "fake", "name": "one", "allow": [], "review": true, "state": "up"});
    let brokered = json!({"kind": "fakeb", "name": "db", "allow": "any", "state": "up"});
    let session = World::session_value(json!([reviewed, brokered]));
    world
        .dir
        .write("st/p/shop/session/session.json", js::stringify(&session));
    std::fs::create_dir_all(world.dir.at("st/p/shop/logs")).expect("the folder");
    let kinds = diff_kinds();
    let (mut mine, input) = tokio::io::duplex(1 << 16);
    let (send, mut signals) = mpsc::unbounded_channel();
    let all = AllProjects::new(&kinds, &Silent, &world.env, &load, &|_| {}, &NO_KEY);
    let serving = serve_all(input, Vec::new(), &all, &world.env, LIST_POLL, &mut signals);
    let talking = async {
        mine.write_all(line.as_bytes()).await.unwrap();
        tokio::time::sleep(Duration::from_millis(300)).await;
        for number in numbers {
            send.send(*number).unwrap();
        }
        mine
    };
    let (code, _mine) = tokio::time::timeout(Duration::from_secs(20), async { tokio::join!(serving, talking) })
        .await
        .expect("serve ends");
    code
}

#[tokio::test(flavor = "multi_thread")]
async fn a_signal_ends_the_wait_for_the_reviewer_of_a_project() {
    assert_eq!(silent("all-leave", call(1, "shop"), &[libc::SIGINT]).await, 130);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_signal_does_not_wait_for_a_call_that_does_not_end() {
    let params = json!({"name": "fakeb_exec", "arguments": {"target": "shop/db", "command": "x"}});
    let line = js::stringify(&json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": params}));
    assert_eq!(
        silent("all-second", format!("{line}\n"), &[libc::SIGTERM, libc::SIGINT]).await,
        143
    );
}

// An answer pushed a moment before is still on its way: the next answer waits for what is left of its time, so that a
// client that is gone starts no further call.
#[tokio::test(flavor = "multi_thread")]
async fn a_client_that_is_gone_shows_late_and_still_starts_no_further_call() {
    let world = World::new("all-late-gone");
    project(&world, "shop");
    let (kinds, link) = (diff_kinds(), Link::default());
    let (mut mine, input) = tokio::io::duplex(1 << 16);
    let (_send, mut signals) = mpsc::unbounded_channel();
    let all = AllProjects::new(&kinds, &link, &world.env, &load, &|_| {}, &NO_KEY);
    let lines = format!("{}{}{}", ping(1), call_of(2, "shop", "no"), call(3, "shop"));
    // Sent after the server has been up for longer than the wait: the time counts from the answer, not from the start.
    let talking = async {
        tokio::time::sleep(Duration::from_millis(200)).await;
        mine.write_all(lines.as_bytes()).await.unwrap();
        mine
    };
    let serving = serve_all(input, Late::default(), &all, &world.env, LIST_POLL, &mut signals);
    let (code, _) = tokio::time::timeout(Duration::from_secs(20), async { tokio::join!(serving, talking) })
        .await
        .expect("serve ends");
    assert_eq!(code, 0);
    assert_eq!(log(&world, "shop").len(), 1, "the refused call alone");
}

// The first look at the list is one poll after the start: what changed until then without a change of a stamp is seen.
#[tokio::test(flavor = "multi_thread")]
async fn the_first_look_of_every_project_comes_one_poll_after_the_start() {
    let world = World::new("all-look-later");
    project(&world, "shop");
    let (kinds, link) = (diff_kinds(), Link::default());
    let changed = Arc::new(AtomicBool::new(false));
    let seen = changed.clone();
    let load = move |_: &str| -> Result<(Kinds, Object), InventoryError> {
        let text = if seen.load(Ordering::SeqCst) {
            r#"{"fakeb":[{}]}"#
        } else {
            "{}"
        };
        Ok((diff_kinds(), js::parse(text).unwrap().as_object().cloned().unwrap()))
    };
    let all = AllProjects::new(&kinds, &link, &world.env, &load, &|_| {}, &NO_KEY);
    let (mut mine, input) = tokio::io::duplex(1 << 16);
    let (output, mut theirs) = tokio::io::duplex(1 << 16);
    let (send, mut signals) = mpsc::unbounded_channel();
    let serving = serve_all(
        input,
        output,
        &all,
        &world.env,
        Duration::from_millis(600),
        &mut signals,
    );
    let talking = async {
        let lines = [INIT, INITIALIZED, LIST];
        mine.write_all(format!("{}\n", lines.join("\n")).as_bytes())
            .await
            .unwrap();
        // The change comes once the list is answered: the first look is one poll after that.
        let (mut text, mut piece) = (Vec::new(), [0u8; 4096]);
        while !(text.ends_with(b"\n") && String::from_utf8_lossy(&text).contains("\"id\":2")) {
            let read = theirs.read(&mut piece).await.expect("read");
            assert!(read > 0, "the server went");
            text.extend_from_slice(&piece[..read]);
        }
        changed.store(true, Ordering::SeqCst);
        let announced = announced(theirs, Duration::from_secs(10)).await;
        send.send(libc::SIGTERM).unwrap();
        (announced, mine)
    };
    let (_, (announced, _mine)) =
        tokio::time::timeout(Duration::from_secs(20), async { tokio::join!(serving, talking) })
            .await
            .expect("serve ends");
    assert!(announced);
}

// A client that sends more often than the poll still gets its notification.
#[tokio::test(flavor = "multi_thread")]
async fn messages_do_not_put_off_the_look_at_the_list() {
    let world = World::new("all-busy");
    project(&world, "shop");
    let (kinds, link) = (diff_kinds(), Link::default());
    let all = AllProjects::new(&kinds, &link, &world.env, &load, &|_| {}, &NO_KEY);
    let (mut mine, input) = tokio::io::duplex(1 << 16);
    let (output, theirs) = tokio::io::duplex(1 << 16);
    let (send, mut signals) = mpsc::unbounded_channel();
    let serving = serve_all(
        input,
        output,
        &all,
        &world.env,
        Duration::from_millis(300),
        &mut signals,
    );
    let talking = async {
        let lines = [INIT, INITIALIZED, LIST];
        mine.write_all(format!("{}\n", lines.join("\n")).as_bytes())
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
        let definition = json!({"name": "jira__get", "description": "d", "inputSchema": {"type": "object"}});
        let file = json!({"version": 1, "pid": std::process::id(), "processStartedAt": null,
            "tools": [{"target": "jira", "tool": "get", "timeoutSeconds": 7, "definition": definition}]});
        world
            .dir
            .write("st/p/shop/session/mcp-tools.json", js::stringify(&file));
        let busy = async {
            for id in 10.. {
                mine.write_all(ping(id).as_bytes()).await.unwrap();
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        };
        let announced = tokio::select! {
            () = busy => unreachable!(),
            announced = announced(theirs, Duration::from_secs(3)) => announced,
        };
        send.send(libc::SIGTERM).unwrap();
        announced
    };
    let (_, announced) = tokio::time::timeout(Duration::from_secs(20), async { tokio::join!(serving, talking) })
        .await
        .expect("serve ends");
    assert!(announced);
}

const INIT: &str = r#"{"jsonrpc":"2.0","id":1,"method":"initialize"}"#;
const INITIALIZED: &str = r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#;
const LIST: &str = r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#;

// Whether the notification of a changed list comes within the time.
async fn announced(mut output: DuplexStream, within: Duration) -> bool {
    let mut text = String::new();
    let mut piece = [0u8; 4096];
    let wait = async {
        while !text.contains("list_changed") {
            let n = output.read(&mut piece).await.expect("read");
            text.push_str(std::str::from_utf8(&piece[..n]).expect("text"));
        }
    };
    tokio::time::timeout(within, wait).await.is_ok()
}
