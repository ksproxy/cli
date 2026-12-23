//! A panic in a task that a kind starts by itself ends nothing else (CASES.md lists the tasks). Each test lets one of
//! the functions that a task calls panic, and then asks for what has to go on. tokio catches the panic: the program
//! lives, and the standard hook writes the panic to stderr.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use ksp_base::Env;
use ksp_base::password_login::{Found, NotFound};
use ksp_base::traits::{AskLogin, Askpass, Boxed, SecretFiles};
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
#[ignore = "open: a fault of the part ssh, reported: close() never ends after this panic"]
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
#[ignore = "open: a fault of the part ssh, reported: no open is tried again after this panic"]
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
#[ignore = "open: a fault of the part ssh, reported: the question stays open, and an open waits while one is"]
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
