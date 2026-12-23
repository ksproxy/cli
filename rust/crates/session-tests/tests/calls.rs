//! One log entry for each call, and one entry at its start where it runs, in every way a call can end: the whole way of
//! a brokered call, from `call_tool` of `ksproxy mcp` over the socket of the part wire to `answer_call` inside the
//! session.

#[allow(dead_code)]
#[path = "../../agent/tests/common/diff_kinds.rs"]
mod diff_kinds;

use ksp_agent::tools::{BrokerContext, CallContext, OpenState, OpenTarget, Review, Running, answer_call, call_tool};
use ksp_base::broker::Answer;
use ksp_base::traits::{Boxed, CallOptions, Kinds, Opened, Reviewed, Stop};
use ksp_base::{Env, js, paths, session};
use ksp_wire::broker::{
    ACK_LINE, CallServer, CallServerOptions, GO_LINE, GO_MARGIN, Handle, Link, MAX_CONNECTIONS, REQUEST_TIMEOUT,
    ask_call, start_call_server,
};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;
use tokio::sync::watch;

const NO_KEY: fn(&ksp_base::Env) -> Option<String> = |_| None;

// A session folder with one brokered target, and the server of its call socket.
struct Session {
    root: String,
    env: Env,
    kinds: Arc<Kinds>,
    target: Value,
    open: Arc<Mutex<Option<OpenState>>>,
    running: Running,
    cut: watch::Sender<bool>,
    // What the reviewer answers, once it does: None while it thinks.
    review: watch::Sender<Option<bool>>,
    asked: watch::Sender<usize>,
    server: Option<CallServer>,
}

impl Drop for Session {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.root).ok();
    }
}

impl Session {
    // `extras` steer the test kind: what `perform` gives, how long it waits, where it panics.
    async fn new(target: Value, extras: Value) -> Session {
        let random = paths::random_hex(5).expect("random bytes");
        let root = format!("/tmp/ksn-{random}");
        std::fs::create_dir_all(format!("{root}/st/session")).expect("the folder");
        std::fs::create_dir_all(format!("{root}/st/logs")).expect("the folder");
        let env: Env = [("KSPROXY_STATE_DIR", format!("{root}/st")), ("HOME", root.clone())]
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value))
            .collect();
        let written = json!({"version": 1, "pid": std::process::id(), "startedAt": "2026-12-22T10:00:00.000Z",
            "callGo": true, "targets": [target.clone()]});
        session::write_session(&paths::session_dir(&env).expect("the folder"), &written).expect("the session");
        let mut session = Session {
            root,
            env,
            kinds: Arc::new(diff_kinds::diff_kinds()),
            target,
            open: Arc::default(),
            running: Running::default(),
            cut: watch::Sender::new(false),
            review: watch::Sender::new(None),
            asked: watch::Sender::new(0),
            server: None,
        };
        session.open_with(extras);
        // `start` makes the folder of the sockets before it listens.
        std::fs::create_dir_all(paths::socket_dir(&session.env).expect("the folder")).expect("the folder");
        session.serve().await;
        session
    }

    fn open_with(&mut self, extras: Value) {
        let target = self.target.as_object().expect("a target").clone();
        let open = OpenTarget {
            target: target.clone(),
            secrets: Env::default(),
            opened: Arc::new(Opened {
                target,
                extras: extras.as_object().expect("extras").clone(),
                held: Some(Arc::new(diff_kinds::Learned::default())),
                ..Opened::default()
            }),
            running: Some(self.running.clone()),
            cut: Some(self.cut.subscribe()),
        };
        *self.open.lock().expect("the lock") = Some(OpenState::Open(Arc::new(open)));
    }

    // The handler of the call socket, as `start` makes it.
    fn handle(&self) -> Handle {
        let (kinds, env, open) = (self.kinds.clone(), self.env.clone(), self.open.clone());
        let (review, asked) = (self.review.clone(), self.asked.clone());
        let record = json!({"version": 1, "targets": [self.target.clone()]});
        let reviewer: Arc<Review> = Arc::new(move |_: Value| -> Boxed<'static, Reviewed> {
            let mut answer = review.subscribe();
            asked.send_modify(|n| *n += 1);
            Box::pin(async move {
                let yes = *answer.wait_for(Option::is_some).await.expect("the sender");
                if yes == Some(true) {
                    Reviewed::Approved {
                        certainty: ksp_base::traits::Certainty::Sure,
                        reason: "it only reads".to_owned(),
                    }
                } else {
                    Reviewed::Not { short: "no".to_owned() }
                }
            })
        });
        Arc::new(move |request: Value, stop: Stop| -> Boxed<'static, Answer> {
            let (kinds, env, open) = (kinds.clone(), env.clone(), open.clone());
            let (reviewer, record) = (reviewer.clone(), record.clone());
            Box::pin(async move {
                let stderr = |_: &str| {};
                let ctx = BrokerContext {
                    kinds: &kinds,
                    session: &record,
                    env: &env,
                    signal: stop,
                    review: &*reviewer,
                    stderr: &stderr,
                    platform: paths::PLATFORM,
                    key_file: &NO_KEY,
                };
                let list = |_: &str| {
                    // As a handler of `start` that fails while it looks the target up.
                    let state = open.lock().expect("the lock").clone();
                    assert!(state.is_some(), "made up: the list of open targets fails");
                    state
                };
                answer_call(&request, list, &ctx).await
            })
        })
    }

    async fn serve(&mut self) {
        let socket = self.socket();
        let server = start_call_server(CallServerOptions {
            socket: &socket,
            handle: self.handle(),
            request_timeout: REQUEST_TIMEOUT,
            go_margin: GO_MARGIN,
        });
        self.server = Some(server.expect("the server"));
    }

    async fn stop(&self) {
        self.server.as_ref().expect("a server").close().await;
    }

    fn socket(&self) -> String {
        paths::call_socket_path(&self.env).expect("the socket")
    }

    // A call of `ksproxy mcp`; `leave` turns true when that process is about to end.
    async fn call(&self, args: Value, leave: Option<Stop>) -> Answer {
        let stderr = |_: &str| {};
        let mut ctx = CallContext::new(&self.kinds, &Link, &self.env, &stderr, &NO_KEY);
        ctx.leave = leave;
        ctx.watch_session = true;
        call_tool("fakeb_exec", &args, &ctx).await
    }

    async fn ls(&self) -> Answer {
        self.call(json!({"target": "db1", "command": "ls"}), None).await
    }

    // Each entry of the log: its event, its decision, the short reason and whether the time ran out.
    fn log(&self) -> Vec<String> {
        let file = paths::audit_log_path(&self.env).expect("the log");
        let text = std::fs::read_to_string(file).unwrap_or_default();
        text.lines()
            .map(|line| {
                let entry = js::parse(line).expect("a line");
                let word = |key: &str| entry[key].as_str().unwrap_or("-").to_owned();
                let mut said = format!("{} {}", word("event"), word("decision"));
                if let Some(short) = entry["short"].as_str() {
                    said = format!("{said}: {short}");
                }
                if entry["timedOut"] == true {
                    said.push_str(", timed out");
                }
                said
            })
            .collect()
    }

    // The log once it has `count` entries and no call is in flight, and a little later, so that one too many is seen.
    async fn log_of(&self, count: usize) -> Vec<String> {
        for _ in 0..500 {
            if self.log().len() >= count && self.running.count() == 0 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
        self.log()
    }

    async fn until_it_runs(&self) {
        for _ in 0..500 {
            if self.log().iter().any(|line| line.starts_with("call_start")) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the call did not start: {:?}", self.log());
    }

    async fn until_the_reviewer_is_asked(&self) {
        let mut asked = self.asked.subscribe();
        asked.wait_for(|n| *n > 0).await.expect("the sender");
    }
}

fn target() -> Value {
    json!({"kind": "fakeb", "name": "db1", "description": "", "allow": "any", "state": "up"})
}

fn reviewed_target() -> Value {
    json!({"kind": "fakeb", "name": "db1", "description": "", "allow": [], "review": true, "state": "up"})
}

fn gives(stdout: &str) -> Value {
    json!({"result": {"exitCode": 0, "stdout": stdout, "stderr": ""}})
}

// A `perform` that waits this long, and ends at its stop.
fn waits(seconds: u64) -> Value {
    json!({"wait": seconds, "result": {"exitCode": 0, "stdout": "late\n", "stderr": ""}})
}

const RAN: [&str; 2] = ["call_start allowed", "call allowed"];

fn refused(short: &str) -> Vec<String> {
    vec![format!("call refused: {short}")]
}

fn refused_after_start(short: &str) -> Vec<String> {
    vec!["call_start allowed".to_owned(), format!("call refused: {short}")]
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_that_is_allowed_refused_or_fails() {
    let session = Session::new(target(), gives("ok\n")).await;
    assert!(!session.ls().await.is_error);
    assert_eq!(session.log_of(2).await, RAN);

    let session = Session::new(reviewed_target(), gives("ok\n")).await;
    session.review.send_replace(Some(false));
    assert!(session.ls().await.is_error);
    assert_eq!(session.log_of(1).await, refused("no"));

    let session = Session::new(reviewed_target(), gives("ok\n")).await;
    session.review.send_replace(Some(true));
    assert!(!session.ls().await.is_error);
    assert_eq!(session.log_of(2).await, RAN);

    // An argument that is wrong is refused by `ksproxy mcp` alone.
    let session = Session::new(target(), gives("ok\n")).await;
    assert!(
        session
            .call(json!({"target": "db1", "command": 1}), None)
            .await
            .is_error
    );
    assert!(
        session
            .call(json!({"target": "db2", "command": "ls"}), None)
            .await
            .is_error
    );
    assert_eq!(
        session.log_of(2).await,
        [refused("invalid arguments"), refused("unknown target")].concat()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_that_ends_in_an_error_or_a_panic_of_its_kind() {
    for fails in ["no connection", "panic", "panic later"] {
        let session = Session::new(target(), json!({"fails": fails})).await;
        assert!(session.ls().await.is_error);
        assert_eq!(session.log_of(2).await, refused_after_start("call failed"), "{fails}");
    }
    // A panic before the call runs.
    let decides = json!({"kind": "fakeb", "name": "db1", "allow": "any", "state": "up", "panics_decide": 1});
    for (target, extras) in [(decides, gives("x")), (target(), json!({"panics": "hidden"}))] {
        let session = Session::new(target, extras).await;
        assert!(session.ls().await.is_error);
        assert_eq!(session.log_of(1).await, refused("call failed"));
    }
    // A panic in what the handler gives to `answer_call`.
    let session = Session::new(target(), gives("x")).await;
    *session.open.lock().expect("the lock") = None;
    assert!(session.ls().await.is_error);
    assert_eq!(session.log_of(1).await, refused("call failed"));
    // A panic after the call ran: its end is in the log already, and no output is shown.
    let extras =
        json!({"panics": "later", "learns": "made-up-token", "result": {"exitCode": 0, "stdout": "made-up-token"}});
    let session = Session::new(target(), extras).await;
    let answer = session.ls().await;
    assert!(!answer.text.contains("made-up-token"), "{}", answer.text);
    assert_eq!(session.log_of(2).await, RAN);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_that_passes_its_time_limit() {
    let extras = json!({"wait": 30, "stubborn": 1, "result": {"exitCode": 0}});
    let session = Session::new(target(), extras).await;
    let args = json!({"target": "db1", "command": "ls", "timeout_seconds": 1});
    assert!(session.call(args, None).await.is_error);
    // The `perform` runs on, so no wait for it.
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(session.log(), ["call_start allowed", "call allowed, timed out"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_client_that_leaves() {
    // Before the call was sent: the session never has it.
    let session = Session::new(target(), gives("ok\n")).await;
    let (_send, leave) = watch::channel(true);
    let answer = session
        .call(json!({"target": "db1", "command": "ls"}), Some(leave))
        .await;
    assert!(answer.is_error);
    assert_eq!(session.log_of(1).await, refused("session did not answer"));

    // While the call runs, and while the reviewer is asked: the session has it, and `ksproxy mcp` writes nothing.
    for (target, run_log) in [
        (target(), RAN.map(str::to_owned).to_vec()),
        (reviewed_target(), refused("no")),
    ] {
        let reviewed = target["review"] == true;
        let session = Session::new(target, waits(1)).await;
        let (send, leave) = watch::channel(false);
        let leaves = async {
            if reviewed {
                session.until_the_reviewer_is_asked().await;
            } else {
                session.until_it_runs().await;
            }
            send.send_replace(true);
        };
        let (answer, ()) = tokio::join!(
            session.call(json!({"target": "db1", "command": "ls"}), Some(leave)),
            leaves
        );
        assert!(answer.is_error);
        // It waited neither for the call that the session carries out nor for its reviewer.
        assert_eq!(session.log().len(), usize::from(!reviewed));
        session.review.send_replace(Some(false));
        assert_eq!(session.log_of(run_log.len()).await, run_log);
    }
}

// A `ksproxy mcp` that is killed: its connection closes, and it writes nothing.
#[tokio::test(flavor = "multi_thread")]
async fn a_client_that_is_gone() {
    let request = json!({"kind": "fakeb", "name": "db1", "input": "ls", "timeoutSeconds": 60, "ackWaitMs": 60000});
    let session = Session::new(target(), waits(1)).await;
    for go in [false, true] {
        let mut stream = UnixStream::connect(session.socket()).await.expect("the socket");
        let line = js::stringify(&request) + "\n";
        stream.write_all(line.as_bytes()).await.expect("sent");
        let mut ack = vec![0; ACK_LINE.len()];
        stream.read_exact(&mut ack).await.expect("the acknowledgement");
        if go {
            stream.write_all(GO_LINE.as_bytes()).await.expect("sent");
        }
        drop(stream);
    }
    // Without GO nothing runs and nothing is written; with it the call runs to its end.
    assert_eq!(session.log_of(2).await, RAN);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_that_stops() {
    // While the call runs.
    let session = Session::new(target(), waits(30)).await;
    let stops = async {
        session.until_it_runs().await;
        session.stop().await;
    };
    let (answer, ()) = tokio::join!(session.ls(), stops);
    assert!(answer.is_error);
    assert_eq!(session.log_of(2).await, refused_after_start("session stopped"));

    // While the reviewer is asked, who approves after the stop.
    let session = Session::new(reviewed_target(), gives("ok\n")).await;
    let stops = async {
        session.until_the_reviewer_is_asked().await;
        session.stop().await;
        session.review.send_replace(Some(true));
    };
    let (answer, ()) = tokio::join!(session.ls(), stops);
    assert!(answer.is_error);
    assert_eq!(session.log_of(1).await, refused("session stopped"));

    // Before the call: the socket is gone, and `ksproxy mcp` writes the entry.
    let session = Session::new(target(), gives("ok\n")).await;
    session.stop().await;
    assert!(session.ls().await.is_error);
    assert_eq!(session.log_of(1).await, refused("session did not answer"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reconnect_in_between() {
    // While the call runs.
    let session = Session::new(target(), waits(30)).await;
    let cuts = async {
        session.until_it_runs().await;
        session.cut.send_replace(true);
        session.running.idle().await;
    };
    let (answer, ()) = tokio::join!(session.ls(), cuts);
    assert!(answer.is_error);
    assert_eq!(session.log_of(2).await, refused_after_start("target reconnected"));

    // While the reviewer is asked.
    let session = Session::new(reviewed_target(), gives("ok\n")).await;
    let cuts = async {
        session.until_the_reviewer_is_asked().await;
        session.cut.send_replace(true);
        session.review.send_replace(Some(true));
    };
    let (answer, ()) = tokio::join!(session.ls(), cuts);
    assert!(answer.is_error);
    assert_eq!(session.log_of(1).await, refused("target reconnecting"));

    // While the target is being connected again.
    let session = Session::new(target(), gives("ok\n")).await;
    *session.open.lock().expect("the lock") = Some(OpenState::Connecting);
    assert!(session.ls().await.is_error);
    assert_eq!(session.log_of(1).await, refused("target reconnecting"));
}

// Calls that the session never reads: `ksproxy mcp` writes their entry.
#[tokio::test(flavor = "multi_thread")]
async fn a_call_that_the_session_does_not_read() {
    // Too long to be sent.
    let session = Session::new(target(), gives("ok\n")).await;
    let long = "x".repeat(300 * 1024);
    assert!(
        session
            .call(json!({"target": "db1", "command": long}), None)
            .await
            .is_error
    );
    assert_eq!(session.log_of(1).await, refused("call not sent"));

    // Every place of the socket is taken.
    let session = Session::new(target(), gives("ok\n")).await;
    let mut held = Vec::new();
    for _ in 0..MAX_CONNECTIONS {
        held.push(UnixStream::connect(session.socket()).await.expect("the socket"));
    }
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(session.ls().await.is_error);
    assert_eq!(session.log_of(1).await, refused("session did not answer"));
}

// test/broker-mcp-audit.test.js, "a caller that leaves before start has read its call, or while the reviewer is asked,
// is audited by mcp": sockets that read and never answer.
#[tokio::test(flavor = "multi_thread")]
async fn a_client_that_leaves_a_session_that_does_not_answer() {
    let reviewed =
        json!({"kind": "fake", "name": "db1", "description": "", "allow": [], "review": true, "state": "up"});
    for (target, socket, short) in [
        (target(), "call", "session did not answer"),
        (reviewed, "review", "review not available"),
    ] {
        let brokered = socket == "call";
        let session = Session::new(target, gives("ok\n")).await;
        session.stop().await;
        let path = if brokered {
            session.socket()
        } else {
            paths::review_socket_path(&session.env).expect("the socket")
        };
        let silent = tokio::net::UnixListener::bind(path).expect("the socket");
        let (send, leave) = watch::channel(false);
        let reads = async {
            let (mut stream, _) = silent.accept().await.expect("the caller");
            stream.read_u8().await.expect("its request");
            send.send_replace(true);
            stream
        };
        let stderr = |_: &str| {};
        let mut ctx = CallContext::new(&session.kinds, &Link, &session.env, &stderr, &NO_KEY);
        ctx.leave = Some(leave);
        let tool = if brokered { "fakeb_exec" } else { "fake_exec" };
        let args = json!({"target": "db1", "command": "ls"});
        let (answer, _held) = tokio::join!(call_tool(tool, &args, &ctx), reads);
        assert!(answer.is_error);
        assert_eq!(session.log_of(1).await, refused(short));
    }
}

// `start` counts the calls of the log right after the close of the socket, so the end of each call that ran is there.
#[tokio::test(flavor = "multi_thread")]
async fn the_end_of_each_call_is_in_the_log_once_close_returns() {
    for (calls, round) in [1, 5]
        .iter()
        .flat_map(|calls| (0..10).map(move |round| (*calls, round)))
    {
        let session = Session::new(target(), waits(30)).await;
        let request = json!({"kind": "fakeb", "name": "db1", "input": "ls", "timeoutSeconds": 60});
        let mut callers = tokio::task::JoinSet::new();
        for _ in 0..calls {
            let (socket, request) = (session.socket(), request.clone());
            callers.spawn(async move {
                let options = CallOptions {
                    word: Some("fakeb"),
                    acks: true,
                    leave: None,
                };
                ask_call(&socket, &request, Duration::from_secs(20), options).await
            });
        }
        let starts = |log: &[String]| log.iter().filter(|line| line.starts_with("call_start")).count();
        while starts(&session.log()) < calls {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        session.stop().await;
        let log = session.log();
        let ends = log
            .iter()
            .filter(|line| *line == "call refused: session stopped")
            .count();
        assert_eq!(ends, calls, "round {round}: {log:?}");
        callers.join_all().await;
    }
}
