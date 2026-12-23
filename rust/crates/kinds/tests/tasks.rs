//! A panic in a task that a kind starts by itself ends nothing else (CASES.md lists the tasks). Each test lets one of
//! the functions that a task calls panic, and then asks for what has to go on. tokio catches the panic: the program
//! lives, and the standard hook writes the panic to stderr.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use ksp_base::Env;
use ksp_base::password_login::{Found, NotFound};
use ksp_base::traits::StreamEnd;
use ksp_base::traits::{AskLogin, Askpass, Boxed, SecretFiles};
use ksp_kube::pod_stream::PodStream;
use ksp_mcpkind::activity::OnActivity;
use ksp_mcpkind::client::{CallOptions, ReportKind, StdioOptions, connect_stdio};
use ksp_ssh::askpass::{Answered, AskpassServer, Question, Questions, ServerOptions};
use ksp_ssh::listener::Listener;
use ksp_ssh::shared::{Access, Passwords, SharedMasters, TunnelRoute};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpStream, UnixStream};

/// Far more than any of these takes when it ends at all.
const LIMIT: Duration = Duration::from_secs(10);

async fn in_time<T>(what: &str, work: impl Future<Output = T>) -> T {
    tokio::time::timeout(LIMIT, work)
        .await
        .unwrap_or_else(|_| panic!("no end: {what}"))
}

/// A folder for the sockets, short enough for their paths.
struct Folder(std::path::PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let dir = std::path::PathBuf::from(format!("/tmp/ksp-t{}{name}", std::process::id()));
        std::fs::create_dir_all(dir.join("s")).expect("a folder");
        Folder(dir)
    }

    fn env(&self) -> Env {
        let path = self.0.to_str().expect("UTF-8").to_owned();
        [
            ("KSPROXY_STATE_DIR".to_owned(), path),
            ("PATH".to_owned(), "/usr/bin:/bin".to_owned()),
        ]
        .into_iter()
        .collect()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

// ssh/src/listener.rs, the task that accepts: it asks for a stream of each connection.
#[tokio::test]
async fn a_listener_whose_stream_panics_still_closes() {
    let listener = Listener::open(Arc::new(|| panic!("a panic of the test: no stream")))
        .await
        .expect("a port");
    let hold = listener.hold();
    let mut socket = TcpStream::connect(("127.0.0.1", listener.port()))
        .await
        .expect("the port");
    // The connection ends, with the listener or alone.
    let mut read = Vec::new();
    let _ = in_time("the connection", socket.read_to_end(&mut read)).await;
    drop(hold);
    in_time("close", listener.close()).await;
}

#[derive(Default)]
struct NoSecrets {
    asked: std::sync::atomic::AtomicUsize,
}

impl Access for NoSecrets {
    fn lookup<'a>(&'a self, _: &'a str, _: &'a str) -> Boxed<'a, Result<Found, NotFound>> {
        panic!("a panic of the test: no lookup")
    }
    fn say(&self, _: &str, _: &str) {}
}

impl Passwords for NoSecrets {
    fn askpass(&self) -> Option<Arc<dyn Askpass>> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        panic!("a panic of the test: no helper")
    }
    fn remember<'a>(&'a self, _: &'a [String]) -> Boxed<'a, ()> {
        Box::pin(async {})
    }
    fn stopped(&self) -> bool {
        false
    }
    fn private_files(&self) -> Option<Arc<dyn SecretFiles>> {
        None
    }
}

// ssh/src/shared.rs, the task of one open: it waits for it, whoever asked for it.
#[tokio::test]
async fn an_open_that_panics_leaves_the_connections_usable() {
    let folder = Folder::new("s");
    let passwords = Arc::new(NoSecrets::default());
    let masters = SharedMasters::new(folder.env(), Some(passwords.clone()));
    let route = TunnelRoute {
        host: "bastion1".into(),
        password_env: Some("BASTION_PASSWORD".into()),
        ..TunnelRoute::default()
    };
    let first = in_time("the first open", masters.open(&route, None)).await;
    assert!(!first.is_ok());
    let again = in_time("a reconnect", masters.open_again(&route, None, None)).await;
    assert!(!again.is_ok());
    assert_eq!(
        passwords.asked.load(Ordering::SeqCst),
        2,
        "a reconnect does not try again"
    );
    in_time("close_all", masters.close_all()).await;
}

struct Panics;

impl Questions for Panics {
    fn ask<'a>(&'a self, _: Question<'a>) -> Boxed<'a, Answered> {
        panic!("a panic of the test: no question")
    }
}

/// One login of the helper that asks `prompt`; gives what ssh reads, and the login.
async fn ask(server: &AskpassServer, other: Option<Arc<dyn Questions>>, prompt: &str) -> (String, Box<dyn AskLogin>) {
    let login = server.login("web1", "WEB1_PASSWORD", "x", other).expect("a login");
    login.started(10);
    let token = login.env().get("KSPROXY_ASK_TOKEN").expect("a token").clone();
    let line = format!("{{\"token\":\"{token}\",\"pid\":10,\"prompt\":\"{prompt}\"}}\n");
    let mut stream = UnixStream::connect(login.env().get("KSPROXY_ASK_SOCKET").expect("a socket"))
        .await
        .expect("the socket");
    stream.write_all(line.as_bytes()).await.expect("the line");
    let mut answer = String::new();
    let _ = stream.read_to_string(&mut answer).await;
    (answer, login)
}

// ssh/src/askpass.rs, the task of one connection of the helper, and the task that accepts them.
#[tokio::test]
async fn a_question_that_panics_ends_its_connection_only() {
    let folder = Folder::new("a");
    let env = folder.env();
    let session = folder.0.to_str().expect("UTF-8").to_owned();
    let server = AskpassServer::open(ServerOptions::new(&env, &session)).expect("the helper");
    let (answer, login) = in_time("the question", ask(&server, Some(Arc::new(Panics)), "Continue? ")).await;
    assert_eq!(answer, "");
    drop(login);
    // The server takes the next login and answers it.
    let (answer, _) = in_time("the next login", ask(&server, None, "alice@web1's password: ")).await;
    assert_eq!(answer, "{\"answer\":\"x\"}\n");
    in_time("close", server.close()).await;
}

// The same task: what it counted for its own login.
#[tokio::test]
async fn a_question_that_panics_is_not_left_open() {
    let folder = Folder::new("q");
    let env = folder.env();
    let session = folder.0.to_str().expect("UTF-8").to_owned();
    let server = AskpassServer::open(ServerOptions::new(&env, &session)).expect("the helper");
    let (answer, login) = in_time("the question", ask(&server, Some(Arc::new(Panics)), "Continue? ")).await;
    assert_eq!(answer, "");
    assert!(!login.question_open(), "the question stays open");
    in_time("close", server.close()).await;
}

// kube/src/pod_stream.rs, the task that connects and copies. A stream that failed must not look like one that ended.
#[tokio::test]
#[ignore = "open: a fault of the part kube, reported: the stream ends as one that went well"]
async fn a_pod_stream_that_panics_says_that_it_failed() {
    let stream = PodStream::over(LIMIT, async { panic!("a panic of the test: no connection") });
    let why = in_time("the stream", stream.handle().exited()).await;
    assert!(why.is_some(), "the end of the stream gives no reason");
}

/// A server of the older era in sh: it answers the handshake and every call.
const SERVER: &str = r#"
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
    [ -n "$id" ] || continue
    case "$line" in
        *'"method":"initialize"'*) out='"result":{"protocolVersion":"2025-11-25","capabilities":{},"serverInfo":{"name":"s","version":"1"}}' ;;
        *'"method":"tools/call"'*) out='"result":{"content":[]}' ;;
        *) out='"error":{"code":-32601,"message":"no"}' ;;
    esac
    printf '{"jsonrpc":"2.0","id":%s,%s}\n' "$id" "$out"
done
"#;

// mcpkind/src/client/stdio.rs, the task that reads the lines of a local server: it reports each answer.
#[tokio::test]
#[ignore = "open: a fault of the part mcpkind, reported: no later line of the server is read, and the next call ends the connection"]
async fn a_server_whose_report_panics_is_still_heard() {
    let folder = Folder::new("m");
    let cwd = folder.0.to_str().expect("UTF-8");
    let argv = ["/bin/sh", "-c", SERVER].map(str::to_owned).to_vec();
    let report: OnActivity = Arc::new(|report| {
        if report.step == "tools/call" && report.outcome == ReportKind::Answered {
            panic!("a panic of the test: no report");
        }
    });
    let options = StdioOptions {
        on_activity: Some(report),
        ..StdioOptions::new(argv, folder.env(), cwd.to_owned())
    };
    let client = in_time("the handshake", connect_stdio(options))
        .await
        .expect("a client");
    let arguments = serde_json::Map::new();
    let call = || {
        let options = CallOptions {
            timeout: Some(Duration::from_secs(3)),
            ..CallOptions::default()
        };
        client.call_tool("x", &arguments, options)
    };
    let first = in_time("the first call", call()).await;
    let second = in_time("the second call", call()).await;
    assert_eq!(format!("{second:?}"), format!("{first:?}"));
    in_time("close", client.close()).await;
}
