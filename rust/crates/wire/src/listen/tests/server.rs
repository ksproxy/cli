//! The listener as a client meets it.

use super::*;
use crate::testing::wait_for;
use crate::token::{Token, new_token, revoke_token, token_path};
use ksp_base::traits::stopped;
use std::io::{Read as _, Write as _};
use std::net::TcpStream;
use std::os::fd::AsRawFd;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::time::Instant;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::Semaphore;

#[path = "../../../../start/tests/support/ports.rs"]
mod ports;

const PING: &str = r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#;
const PONG: &str = r#"{"jsonrpc":"2.0","id":1,"result":{}}"#;
const CALL: &str = r#"{"jsonrpc":"2.0","id":7,"method":"tools/call"}"#;
const CONTINUE: &str = "HTTP/1.1 100 Continue\r\n\r\n";
const EXPECT: &str = "Expect: 100-continue\r\n";
const LONG: Duration = Duration::from_secs(60);

// A call waits here until the test lets it end; what came is kept.
struct Calls {
    seen: Mutex<Vec<(Value, Object, Stop)>>,
    ends: Semaphore,
    ended: AtomicUsize,
}

impl Calls {
    fn seen(&self) -> usize {
        self.seen.lock().unwrap().len()
    }
}

pub(in crate::listen) struct World {
    dir: Dir,
    env: Env,
    file: String,
    events: Arc<Mutex<Vec<Event>>>,
    clock: Arc<AtomicI64>,
    calls: Arc<Calls>,
    only: Option<Only>,
    counts: Option<Value>,
    key_file: Option<String>,
}

pub(in crate::listen) fn world() -> World {
    let dir = Dir::new("listen");
    World {
        env: dir.env(),
        file: dir.path("st/listen/listen.json"),
        dir,
        events: Arc::default(),
        clock: Arc::default(),
        only: None,
        counts: None,
        key_file: None,
        calls: Arc::new(Calls {
            seen: Mutex::default(),
            ends: Semaphore::new(0),
            ended: AtomicUsize::new(0),
        }),
    }
}

// The answers of the part agent to what these tests send; a `tools/call` waits.
fn handle(calls: Arc<Calls>) -> Handle {
    Arc::new(move |handed| {
        let calls = calls.clone();
        Box::pin(async move {
            let (message, id) = (&handed.message, handed.message.get("id"));
            let ok = |result: Value| Some(json!({"jsonrpc": "2.0", "id": id, "result": result}));
            match message.get("method").and_then(Value::as_str) {
                _ if message["jsonrpc"] != "2.0" => {
                    Some(json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32600, "message": "Invalid Request"}}))
                }
                _ if id.is_none() => None,
                Some("tools/call") => {
                    calls
                        .seen
                        .lock()
                        .unwrap()
                        .push((handed.message.clone(), handed.origin, handed.stop));
                    calls.ends.acquire().await.unwrap().forget();
                    calls.ended.fetch_add(1, Ordering::SeqCst);
                    ok("done".into())
                }
                Some("panic") => panic!("a handler that fails"),
                // A call as `ksproxy mcp` runs it: its wait ends at the stop, and it answers then.
                Some("waits") => {
                    calls
                        .seen
                        .lock()
                        .unwrap()
                        .push((message.clone(), handed.origin.clone(), handed.stop.clone()));
                    stopped(handed.stop.clone()).await;
                    // Long, so that it takes many writes.
                    ok(format!("{}the session did not answer", "x".repeat(4 << 20)).into())
                }
                Some("only") => ok(handed
                    .only
                    .map_or(json!("all"), |only| json!([only("echo", "say"), only("echo", "other")]))),
                Some("project") => ok(handed.env.get("KSPROXY_PROJECT").map_or("none", |v| v).into()),
                _ => ok(json!({})),
            }
        })
    })
}

impl World {
    fn options(&self, limits: Limits) -> ListenOptions {
        let (events, clock) = (self.events.clone(), self.clock.clone());
        ListenOptions {
            addresses: vec![address("127.0.0.1", 0)],
            tls: None,
            projects: HashMap::from([(
                None,
                Served {
                    env: Arc::new(self.env.clone()),
                    only: self.only.clone(),
                },
            )]),
            counts: self.counts.clone(),
            key_file: self.key_file.clone(),
            env: self.env.clone(),
            handle: handle(self.calls.clone()),
            on_event: Arc::new(move |event| {
                events.lock().unwrap().push(event);
                Ok(())
            }),
            now: Arc::new(move || match clock.load(Ordering::SeqCst) {
                0 => time::now_ms(),
                fixed => fixed,
            }),
            limits,
        }
    }

    pub(in crate::listen) async fn start(&self, limits: Limits) -> Listener {
        Listener::start(self.options(limits)).await.unwrap()
    }

    // For a test that asks after the end whether the port refuses: no other test gets this one.
    async fn start_claimed(&self, limits: Limits) -> Listener {
        let mut options = self.options(limits);
        options.addresses = vec![address("127.0.0.1", ports::free_port())];
        Listener::start(options).await.unwrap()
    }

    fn token(&self) -> Token {
        new_token(&self.env, time::now_ms()).unwrap()
    }

    fn events(&self) -> Vec<Event> {
        self.events.lock().unwrap().clone()
    }

    // The listener runs on other threads: a client of the tests may block.
    async fn call_runs(&self, calls: usize) {
        until("the calls to run", || self.calls.seen() == calls).await;
    }
}

async fn until(what: &str, done: impl FnMut() -> bool) {
    tokio::task::block_in_place(|| wait_for(what, done));
}

// Nothing listens on the port any more. It is one of `claimed`, so that no other test gets it.
async fn refuses(port: u16) {
    until("the port to be closed", || {
        TcpStream::connect(("127.0.0.1", port)).is_err()
    })
    .await;
}

fn port_of(listener: &Listener) -> u16 {
    listener.bound()[0].rsplit_once(':').unwrap().1.parse().unwrap()
}

// The head of a request to /mcp and any other header lines.
fn head(port: u16, token: Option<&str>, length: usize, extra: &str) -> String {
    let token = token.map_or(String::new(), |token| format!("Authorization: Bearer {token}\r\n"));
    format!(
        "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{token}Content-Type: application/json\r\nContent-Length: {length}\r\n{extra}\r\n"
    )
}

fn message(port: u16, token: &str, body: &str) -> String {
    head(port, Some(token), body.len(), "") + body
}

// A connection that keeps what it receives.
struct Client(tokio::net::TcpStream, String);

impl Client {
    async fn new(port: u16, text: &str) -> Client {
        let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        // One that is closed at once.
        stream.write_all(text.as_bytes()).await.ok();
        Client(stream, String::new())
    }

    async fn write(&mut self, text: &str) {
        self.0.write_all(text.as_bytes()).await.unwrap();
    }

    async fn piece(&mut self) -> bool {
        let mut buffer = [0; 4096];
        let read = timeout(LONG, self.0.read(&mut buffer)).await.unwrap().unwrap_or(0);
        self.1 += &String::from_utf8_lossy(&buffer[..read]);
        read > 0
    }

    async fn until(&mut self, text: &str) -> &str {
        while !self.1.contains(text) {
            assert!(self.piece().await, "closed before {text:?}: {}", self.1);
        }
        &self.1
    }

    // All that comes until the server closes.
    async fn all(mut self) -> String {
        while self.piece().await {}
        self.1
    }
}

struct Answer {
    status: u16,
    head: String,
    body: String,
}

impl Answer {
    fn header(&self, name: &str) -> Option<&str> {
        self.head
            .lines()
            .find_map(|line| line.strip_prefix(name)?.strip_prefix(": "))
    }
}

fn answer_of(text: &str) -> Answer {
    let (head, body) = text
        .split_once("\r\n\r\n")
        .unwrap_or_else(|| panic!("no answer: {text:?}"));
    Answer {
        status: head.split(' ').nth(1).unwrap().parse().unwrap(),
        head: head.into(),
        body: body.into(),
    }
}

// One request on a connection of its own, which it asks to close.
async fn send(port: u16, text: &str) -> Answer {
    let text = text.replacen("\r\n", "\r\nConnection: close\r\n", 1);
    answer_of(&Client::new(port, &text).await.all().await)
}

async fn ping(port: u16, token: &str) -> u16 {
    send(port, &message(port, token, PING)).await.status
}

fn ms(ms: u64) -> Duration {
    Duration::from_millis(ms)
}

#[tokio::test(flavor = "multi_thread")]
async fn each_check_in_its_order() {
    let world = world();
    let token = world.token();
    let token = token.as_str();
    let listener = world
        .start(Limits {
            max_body: 200,
            wrong_max: 1000,
            ..Limits::default()
        })
        .await;
    let port = port_of(&listener);
    let own = format!("127.0.0.1:{port}");
    // The parts of a request, with some changed.
    let request = |first: &str, changes: &[(&str, Option<&str>)], body: &str| {
        let (length, bearer) = (body.len().to_string(), format!("Bearer {token}"));
        let mut headers = vec![
            ("Host", Some(own.as_str())),
            ("Authorization", Some(bearer.as_str())),
            ("Content-Type", Some("application/json")),
            ("Content-Length", Some(length.as_str())),
        ];
        for change in changes {
            headers.retain(|(name, _)| *name != change.0);
            headers.push(*change);
        }
        let lines = headers
            .iter()
            .filter_map(|(name, value)| Some(format!("{name}: {}\r\n", (*value)?)));
        format!("{first} HTTP/1.1\r\n{}\r\n{body}", lines.collect::<String>())
    };
    let expect = async |text: String, status: u16, body: &str| {
        let answer = send(port, &text).await;
        assert_eq!((answer.status, answer.body.as_str()), (status, body), "{text}");
        assert_eq!(answer.header("Content-Length"), Some(body.len().to_string().as_str()));
        answer
    };
    let post = "POST /mcp";
    let (evil, web) = (
        ("Host", Some("evil.example")),
        ("Origin", Some("http://web1.example.com")),
    );
    let wrong = ("Authorization", Some("Bearer ksp_wrong"));

    // The path and the project first: any method, any header.
    for path in [
        "/nope",
        "/mcp/",
        "/mcpx",
        "/p//mcp",
        "/p/shop/mcp",
        "/p/a/b/mcp",
        "/P/default/mcp",
        "http://x/mcp",
    ] {
        for method in ["POST", "GET"] {
            let answer = expect(
                request(&format!("{method} {path}"), &[evil, web], PING),
                404,
                "not served here",
            )
            .await;
            assert_eq!(answer.header("Content-Type"), Some("text/plain; charset=utf-8"));
        }
    }
    for method in ["GET", "PUT", "DELETE", "OPTIONS"] {
        let answer = expect(
            request(&format!("{method} /mcp"), &[web], ""),
            405,
            "only POST is served here",
        )
        .await;
        assert_eq!(answer.header("Allow"), Some("POST"));
    }
    let origin = "a request with an Origin header is refused";
    expect(request(post, &[web, evil, wrong], PING), 403, origin).await;
    for value in ["null", ""] {
        expect(request(post, &[("Origin", Some(value))], PING), 403, origin).await;
    }
    let other = "the Host header does not name this listener";
    for value in [
        "evil.example".into(),
        format!("evil.example:{port}"),
        format!("127.0.0.1:{}", port ^ 1),
        "127.0.0.1".into(),
        format!("127.0.0.1:0{port}"),
        format!("[::1]:{port}"),
        format!("[zz]:{port}"),
        format!("127.0.0.1:{port}:1"),
        "[::1]".into(),
        format!("{own}."),
        String::new(),
    ] {
        expect(request(post, &[("Host", Some(&value)), wrong], PING), 421, other).await;
    }
    expect(request(post, &[("Host", None)], PING), 421, other).await;
    for value in [own.clone(), format!("localhost:{port}"), format!("LOCALHOST:{port}")] {
        expect(request(post, &[("Host", Some(&value))], PING), 200, PONG).await;
    }
    for value in [
        None,
        Some(""),
        Some("Bearer"),
        Some("Bearer "),
        Some("Basic x"),
        Some(token),
        Some("Bearer x y"),
    ] {
        let text = request(post, &[("Authorization", value)], PING);
        let answer = expect(text, 401, "the request has no token").await;
        assert_eq!(answer.header("WWW-Authenticate"), Some("Bearer"));
    }
    expect(
        request(post, &[wrong, ("Content-Type", Some("text/plain"))], PING),
        401,
        "the token is wrong",
    )
    .await;
    let spaced = format!("bearer   {token}");
    expect(request(post, &[("Authorization", Some(&spaced))], PING), 200, PONG).await;
    for value in [
        Some("text/plain"),
        Some("application/jsonx"),
        Some("application/json-rpc"),
        None,
    ] {
        let text = request(post, &[("Content-Type", value)], PING);
        expect(text, 415, "the body must be application/json").await;
    }
    for value in [
        "application/json; charset=utf-8",
        "Application/JSON",
        " application/json ;x=1",
    ] {
        expect(request(post, &[("Content-Type", Some(value))], PING), 200, PONG).await;
    }

    // The size: by its Content-Length at once, or while it is read when it comes in chunks.
    let padded = |size: usize| {
        let start = PING.replace('}', r#","pad":""#);
        format!("{start}{}\"}}", "x".repeat(size - start.len() - 2))
    };
    let (exact, over) = (padded(200), padded(201));
    let large = "the body is over 200 bytes";
    let chunks = |body: &str| {
        let (a, b) = body.split_at(150);
        let chunk = |text: &str| format!("{:x}\r\n{text}\r\n", text.len());
        let body = format!("{}{}0\r\n\r\n", chunk(a), chunk(b));
        request(
            post,
            &[("Content-Length", None), ("Transfer-Encoding", Some("chunked"))],
            &body,
        )
    };
    expect(request(post, &[], &over), 413, large).await;
    expect(request(post, &[wrong], &over), 401, "the token is wrong").await;
    expect(chunks(&over), 413, large).await;
    expect(request(post, &[], &exact), 200, PONG).await;
    expect(chunks(&exact), 200, PONG).await;

    let parse = r#"{"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"Parse error"}}"#;
    for body in ["", "not json", r#"{"jsonrpc":"#, "ÿ"] {
        let answer = expect(request(post, &[], body), 400, parse).await;
        assert_eq!(answer.header("Content-Type"), Some("application/json"));
    }
    let invalid =
        |id: &str| format!(r#"{{"jsonrpc":"2.0","id":{id},"error":{{"code":-32600,"message":"Invalid Request"}}}}"#);
    expect(
        request(post, &[], r#"{"jsonrpc":"1.0","method":"ping"}"#),
        400,
        &invalid("null"),
    )
    .await;
    expect(request(post, &[], r#"{"jsonrpc":"1.0","id":5}"#), 200, &invalid("5")).await;
    let said = expect(request(post, &[], r#"{"jsonrpc":"2.0","method":"x"}"#), 202, "").await;
    assert_eq!(said.header("Content-Type"), None);
    expect(request("POST /mcp?x=1", &[], PING), 200, PONG).await;
    expect(request("POST /p/default/mcp", &[], PING), 200, PONG).await;

    // A good request noted the use of the token.
    let noted = fs::read_to_string(token_path(&world.env).unwrap()).unwrap();
    assert!(
        noted.contains(r#""lastAddress":"127.0.0.1""#) || noted.contains(r#""lastAddress": "127.0.0.1""#),
        "{noted}"
    );
    listener.close().await;
    for name in names_in(&world.dir.path("st/listen")) {
        let text = fs::read_to_string(world.dir.path(&format!("st/listen/{name}"))).unwrap();
        assert!(
            !text.contains(token) && !text.contains("ksp_wrong") && !text.contains("pad"),
            "{name}"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn wrong_tokens_block_their_address() {
    let world = world();
    world.clock.store(T0, Ordering::SeqCst);
    let token = new_token(&world.env, T0).unwrap();
    let token = token.as_str();
    let listener = world.start(Limits::default()).await;
    let port = port_of(&listener);
    let later = |ms: i64| world.clock.fetch_add(ms, Ordering::SeqCst);
    for _ in 0..12 {
        let missing = send(port, &(head(port, None, PING.len(), "") + PING)).await;
        assert_eq!(missing.status, 401, "a missing token never counts");
    }
    assert_eq!(ping(port, token).await, 200);
    for _ in 0..9 {
        later(1000);
        assert_eq!(ping(port, "ksp_not-the-token").await, 401);
    }
    assert_eq!(ping(port, token).await, 200);
    later(1000);
    assert_eq!(ping(port, "ksp_not-the-token").await, 401, "the tenth is still read");
    let blocked = send(port, &message(port, token, PING)).await;
    assert_eq!((blocked.status, blocked.header("Retry-After")), (429, Some("60")));
    assert_eq!(blocked.body, "too many wrong tokens from this address; try again later");
    assert_eq!(blocked.header("WWW-Authenticate"), None);
    // The path, the method, the Origin and the Host come before the block.
    let text = message(port, token, PING);
    for (from, to, status) in [
        ("/mcp", "/nope", 404),
        ("POST", "GET", 405),
        ("Host", "Origin: x\r\nHost", 403),
        ("Host: ", "Host: evil", 421),
    ] {
        assert_eq!(send(port, &text.replacen(from, to, 1)).await.status, status);
    }
    later(59_999);
    let late = send(port, &text).await;
    assert_eq!((late.status, late.header("Retry-After")), (429, Some("1")));
    later(1);
    assert_eq!(ping(port, token).await, 200);
    later(1000);
    assert_eq!(ping(port, "ksp_not-the-token").await, 401);
    let connected = Event::Connected {
        from: "127.0.0.1".into(),
        client: "unknown".into(),
        project: "default".into(),
    };
    assert_eq!(world.events(), [connected, refused("127.0.0.1", 1)]);
    let client = &listener.clients()[0];
    assert_eq!(
        (client["wrong"].as_u64(), client["calls"].as_u64()),
        (Some(11), Some(3))
    );
    listener.close().await;
}

// Many at the same time do not get past the limit: each token is looked at after the one before was counted.
#[tokio::test(flavor = "multi_thread")]
async fn wrong_tokens_at_the_same_time_are_blocked_too() {
    let world = world();
    world.token();
    let listener = world.start(Limits::default()).await;
    let port = port_of(&listener);
    let mut asked = JoinSet::new();
    for _ in 0..16 {
        asked.spawn(async move { ping(port, "ksp_not-the-token").await });
    }
    let mut got = asked.join_all().await;
    got.sort_unstable();
    assert_eq!((got[9], got[10], got.len()), (401, 429, 16));
    listener.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn one_token_is_looked_at_after_the_other() {
    let world = world();
    world.token();
    let listener = world.start(Limits::default()).await;
    let port = port_of(&listener);
    let turn = listener.shared.turn.clone().lock_owned().await;
    let mut client = Client::new(port, &message(port, "ksp_wrong", PING)).await;
    until("the connection", || listener.shared.book().open() == 1).await;
    assert!(
        timeout(ms(200), client.piece()).await.is_err(),
        "answered: {}",
        client.1
    );
    assert!(listener.clients().is_empty());
    drop(turn);
    assert_eq!(answer_of(&client.all().await).status, 401);
    listener.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_token_that_does_not_count_any_more_blocks_nobody() {
    let world = world();
    let listener = world.start(Limits::default()).await;
    let port = port_of(&listener);
    let refusal = async |token: &str, text: &str| {
        for _ in 0..11 {
            let answer = send(port, &message(port, token, PING)).await;
            assert_eq!((answer.status, answer.body.as_str()), (401, text));
            assert_eq!(answer.header("WWW-Authenticate"), Some("Bearer"));
        }
    };
    refusal("ksp_any", "the token file cannot be read").await;
    let token = world.token();
    assert_eq!(ping(port, token.as_str()).await, 200);
    revoke_token(&world.env, time::now_ms()).unwrap();
    refusal(token.as_str(), "the token was revoked").await;
    let old = new_token(&world.env, time::now_ms() - 400 * 24 * 60 * 60 * 1000).unwrap();
    refusal(old.as_str(), "the token expired").await;
    fs::write(token_path(&world.env).unwrap(), "not json").unwrap();
    refusal(old.as_str(), "the token file cannot be read").await;
    assert_eq!(ping(port, world.token().as_str()).await, 200, "nothing was blocked");
    assert_eq!(
        (world.events().len(), listener.clients()[0]["wrong"].as_u64()),
        (1, Some(0))
    );
    listener.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn listen_json_shows_the_clients_and_goes_at_the_close() {
    let world = world();
    let token = world.token();
    let listener = world
        .start_claimed(Limits {
            listen_write: ms(20),
            ..Limits::default()
        })
        .await;
    let port = port_of(&listener);
    assert_eq!(listener.bound(), [format!("127.0.0.1:{port}")]);
    assert_eq!(
        (mode_of(&world.file), mode_of(world.dir.path("st/listen"))),
        (0o600, 0o700)
    );
    let me = std::process::id();
    let started = session::process_start_time(me as i32);
    let record = json!({"version": 1, "pid": me, "processStartedAt": started, "addresses": listener.bound(), "tls": false, "keyFile": null, "clients": []});
    assert_eq!(
        fs::read_to_string(&world.file).unwrap(),
        js::stringify_pretty(&record) + "\n"
    );

    let hello = |name: &str| json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"clientInfo": {"name": name, "version": "2"}}});
    for body in [
        js::stringify(&hello("first")),
        PING.into(),
        js::stringify(&hello("second")),
    ] {
        let text = message(port, token.as_str(), &body).replacen("/mcp", "/p/default/mcp", 1);
        assert_eq!(send(port, &text).await.status, 200);
    }
    let connected = Event::Connected {
        from: "127.0.0.1".into(),
        client: "first 2".into(),
        project: "default".into(),
    };
    assert_eq!(world.events(), [connected]);
    let shows = || read(&world.file)["clients"] == Value::from(listener.clients());
    until("the connections to close", || listener.clients()[0]["open"] == 0).await;
    until("listen.json to show the calls", shows).await;
    let client = &listener.clients()[0];
    assert_eq!(
        (client["client"].as_str(), client["calls"].as_u64()),
        (Some("second 2"), Some(3))
    );

    let second = Listener::start(world.options(Limits::default())).await.err();
    assert_eq!(second, Some(format!("another ksproxy expose is listening (pid {me})")));
    assert!(shows());
    listener.close().await;
    assert!(!fs::exists(&world.file).unwrap());
    listener.close().await;
    refuses(port).await;
    assert_eq!(listener.clients()[0]["calls"], 3);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_start_that_fails_gives_its_claim_back() {
    let world = world();
    let busy = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let taken = busy.local_addr().unwrap().port();
    for (second, error) in [
        (
            address("127.0.0.1", taken),
            format!("listen EADDRINUSE: address already in use 127.0.0.1:{taken}"),
        ),
        (
            address("192.0.2.1", 7443),
            "listen EADDRNOTAVAIL: address not available 192.0.2.1:7443".into(),
        ),
        (
            address("fe80::1%nothing0", 7443),
            "listen EINVAL: invalid argument fe80::1%nothing0:7443".into(),
        ),
    ] {
        let mut options = world.options(Limits::default());
        options.addresses.push(second);
        assert_eq!(Listener::start(options).await.err(), Some(error));
        assert!(!fs::exists(&world.file).unwrap());
    }
    fs::remove_dir_all(world.dir.path("st/listen")).unwrap();
    fs::write(world.dir.path("st/listen"), "a file in the way").unwrap();
    let error = Listener::start(world.options(Limits::default())).await.err().unwrap();
    assert!(
        error.starts_with(&format!("cannot write {}: ENOTDIR", world.file)),
        "{error}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn connections_over_a_limit_are_closed_unread() {
    let world = world();
    let token = world.token();
    let mut options = world.options(Limits {
        max_connections: 20,
        ..Limits::default()
    });
    options.addresses.push(address("127.0.0.1", 0));
    let mut shared = options.limits.clone();
    let listener = Listener::start(options).await.unwrap();
    let port = port_of(&listener);
    assert_eq!(ping(port, token.as_str()).await, 200);
    let open = |listener: &Listener| listener.clients()[0]["open"].as_u64().unwrap();
    until("the first to close", || open(&listener) == 0).await;
    let mut kept = Vec::new();
    for _ in 0..16 {
        kept.push(Client::new(port, "").await);
    }
    until("16 open connections", || open(&listener) == 16).await;
    let text = message(port, token.as_str(), PING);
    assert_eq!(
        Client::new(port, &text).await.all().await,
        "",
        "the 17th of one address"
    );
    assert_eq!(open(&listener), 16);
    kept.pop();
    until("a place to be free", || open(&listener) == 15).await;
    assert_eq!(ping(port, token.as_str()).await, 200);
    drop(kept);
    listener.close().await;

    // The limit of all addresses is one for both ports.
    (shared.max_connections, shared.max_per_address) = (2, 16);
    let mut options = world.options(shared);
    options.addresses.push(address("127.0.0.1", 0));
    let listener = Listener::start(options).await.unwrap();
    let ports: Vec<u16> = listener
        .bound()
        .iter()
        .map(|b| b.rsplit_once(':').unwrap().1.parse().unwrap())
        .collect();
    assert_ne!(ports[0], ports[1]);
    assert_eq!(ping(ports[1], token.as_str()).await, 200);
    until("the first to close", || open(&listener) == 0).await;
    let kept = [Client::new(ports[0], "").await, Client::new(ports[1], "").await];
    until("two open connections", || open(&listener) == 2).await;
    assert_eq!(Client::new(ports[1], "").await.all().await, "");
    drop(kept);
    listener.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_slow_request_is_cut_and_an_idle_connection_closed() {
    let world = world();
    let token = world.token();
    let listener = world
        .start(Limits {
            request: ms(700),
            idle: ms(200),
            ..Limits::default()
        })
        .await;
    let port = port_of(&listener);
    let slow = "HTTP/1.1 408 Request Timeout\r\nConnection: close\r\n\r\n";
    let body = head(port, Some(token.as_str()), 50, "") + r#"{"jsonrpc""#;
    for text in ["", "POST /mcp HTTP/1.1\r\nHost: x\r\n", &body] {
        let from = Instant::now();
        assert_eq!(Client::new(port, text).await.all().await, slow, "{text}");
        assert!(from.elapsed() >= ms(690));
    }
    let from = Instant::now();
    let mut idle = Client::new(port, &message(port, token.as_str(), PING)).await;
    idle.until(PONG).await;
    // Two empty lines are no request yet, and the next one has its own time.
    idle.write("\r\n\r\n").await;
    idle.write(&message(port, token.as_str(), PING)).await;
    let text = idle.all().await;
    assert_eq!(text.matches(PONG).count(), 2);
    assert!(
        text.contains("\r\nConnection: keep-alive\r\nKeep-Alive: timeout=0\r\n\r\n"),
        "{text}"
    );
    assert!(from.elapsed() >= ms(1190), "{:?}", from.elapsed());
    listener.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_request_that_fails_inside_harms_no_other() {
    let world = world();
    let token = world.token();
    let mut options = world.options(Limits {
        max_calls: 1,
        ..Limits::default()
    });
    let failing = Arc::new(AtomicUsize::new(1));
    let fails = failing.clone();
    options.on_event = Arc::new(move |_| match fails.load(Ordering::SeqCst) {
        0 => Ok(()),
        _ => Err("the terminal is gone".into()),
    });
    let listener = Listener::start(options).await.unwrap();
    let port = port_of(&listener);
    for token in [token.as_str(), "ksp_wrong"] {
        assert_eq!(Client::new(port, &message(port, token, PING)).await.all().await, "");
    }
    failing.store(0, Ordering::SeqCst);
    // The one place is free after each of these.
    let panics = message(port, token.as_str(), &PING.replace("ping", "panic"));
    assert_eq!(Client::new(port, &panics).await.all().await, "");
    assert_eq!(ping(port, token.as_str()).await, 200);
    // A body that is cut half way is no call.
    let mut cut = Client::new(port, &(head(port, Some(token.as_str()), 50, "") + "{\"js")).await;
    cut.0.shutdown().await.unwrap();
    assert_eq!(cut.all().await, "HTTP/1.1 400 Bad Request\r\nConnection: close\r\n\r\n");
    let client = &listener.clients()[0];
    // The call whose event failed was counted before the event.
    assert_eq!((client["calls"].as_u64(), client["wrong"].as_u64()), (Some(3), Some(1)));
    listener.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn running_calls_have_a_limit_and_outlive_their_client() {
    let world = world();
    let token = world.token();
    let token = token.as_str();
    let listener = world
        .start(Limits {
            max_calls: 2,
            ..Limits::default()
        })
        .await;
    let port = port_of(&listener);
    let first = Client::new(port, &message(port, token, CALL)).await;
    world.call_runs(1).await;
    // One place is free: this one passes the check before its body, and is told to send it.
    let mut late = Client::new(port, &head(port, Some(token), PING.len(), EXPECT)).await;
    late.until(CONTINUE).await;
    let mut second = Client::new(port, &message(port, token, CALL)).await;
    world.call_runs(2).await;
    let (message_seen, origin, stop) = world.calls.seen.lock().unwrap()[0].clone();
    assert_eq!((js::stringify(&message_seen), *stop.borrow()), (CALL.into(), false));
    assert_eq!(
        js::stringify(&origin.into()),
        r#"{"from":"127.0.0.1","client":"unknown"}"#
    );
    late.write(PING).await;
    let late = answer_of(late.all().await.strip_prefix(CONTINUE).unwrap());
    let busy = (503, "too many calls at once; try again soon");
    assert_eq!((late.status, late.body.as_str()), busy);

    // The head alone gets the answer: no body is read, and no 100 Continue comes first.
    let third = Client::new(port, &head(port, Some(token), 100, EXPECT))
        .await
        .all()
        .await;
    let third = answer_of(&third);
    assert_eq!((third.status, third.body.as_str()), busy);
    assert_eq!(
        (third.header("Retry-After"), third.header("Connection")),
        (Some("1"), Some("close"))
    );
    assert_eq!(ping(port, "ksp_wrong").await, 401, "the token comes first");

    // The client of a call leaves: the call goes on and keeps its place.
    drop(first);
    until("the first connection to close", || listener.clients()[0]["open"] == 1).await;
    assert_eq!(ping(port, token).await, 503);
    world.calls.ends.add_permits(1);
    until("the first call to end", || {
        world.calls.ended.load(Ordering::SeqCst) == 1
    })
    .await;
    until("its place to be free", || *listener.shared.running.borrow() == 1).await;
    assert_eq!(ping(port, token).await, 200);
    world.calls.ends.add_permits(1);
    assert!(second.until("done").await.starts_with("HTTP/1.1 200 OK\r\n"));
    // Two calls and a ping were handed on; the refused ones were not.
    assert_eq!(
        (listener.clients()[0]["calls"].as_u64(), world.calls.seen()),
        (Some(3), 2)
    );
    listener.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn what_follows_a_request_waits_for_its_answer() {
    let world = world();
    let token = world.token();
    let token = token.as_str();
    let listener = world.start(Limits::default()).await;
    let port = port_of(&listener);
    let (call, ping) = (message(port, token, CALL), message(port, token, PING));
    let mut client = Client::new(port, &format!("{call}{ping}")).await;
    world.call_runs(1).await;
    // More than the listener keeps for later.
    client.write(&ping.repeat(400)).await;
    client.write("no request\r\n").await;
    world.calls.ends.add_permits(1);
    let text = client.all().await;
    let (first, rest) = text.split_once("done").unwrap();
    assert!(first.starts_with("HTTP/1.1 200 OK\r\n") && !first.contains(PONG));
    // The last one is refused when what is no request came together with it.
    assert!((400..=401).contains(&rest.matches(PONG).count()));
    assert!(
        rest.ends_with("HTTP/1.1 400 Bad Request\r\nConnection: close\r\n\r\n"),
        "{rest}"
    );
    // What is no request and came with the end of the first one refuses that one: it never runs.
    let refused = Client::new(port, &format!("{call}no request\r\n")).await.all().await;
    assert_eq!(refused, "HTTP/1.1 400 Bad Request\r\nConnection: close\r\n\r\n");
    assert_eq!(world.calls.seen(), 1);
    // After an answer that closes, nothing more is served.
    let wrong = message(port, "ksp_wrong", PING);
    let text = Client::new(port, &format!("{wrong}{call}")).await.all().await;
    assert_eq!((text.matches("HTTP/1.1").count(), world.calls.seen()), (1, 1));
    listener.close().await;
}

// What a client sends while its call runs stays with the system: the listener keeps one piece of it.
#[tokio::test(flavor = "multi_thread")]
async fn a_client_that_floods_while_its_call_runs_is_not_read_on() {
    let world = world();
    let token = world.token();
    let listener = world
        .start(Limits {
            close_wait: ms(50),
            ..Limits::default()
        })
        .await;
    let port = port_of(&listener);
    let mut client = Client::new(port, &message(port, token.as_str(), CALL)).await;
    world.call_runs(1).await;
    let flood = vec![b'\n'; 64 * 1024 * 1024];
    assert!(
        timeout(ms(1500), client.0.write_all(&flood)).await.is_err(),
        "all was read"
    );
    listener.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_client_is_told_to_continue_only_after_the_checks() {
    let world = world();
    let token = world.token();
    let token = token.as_str();
    let listener = world
        .start(Limits {
            max_body: 200,
            ..Limits::default()
        })
        .await;
    let port = port_of(&listener);
    let good = head(port, Some(token), 10, EXPECT);
    for (text, status) in [
        (good.replace("/mcp", "/nope"), 404),
        (head(port, None, 10, EXPECT), 401),
        (head(port, Some("ksp_wrong"), 10, EXPECT), 401),
        (good.replace("application/json", "text/plain"), 415),
        (head(port, Some(token), 201, EXPECT), 413),
    ] {
        assert_eq!(answer_of(&Client::new(port, &text).await.all().await).status, status);
    }
    let mut client = Client::new(port, &head(port, Some(token), PING.len(), EXPECT)).await;
    assert_eq!(client.until(CONTINUE).await, CONTINUE);
    client.write(PING).await;
    client.until(PONG).await;
    // Another Expect is refused, and the connection goes on.
    client
        .write(&(head(port, Some(token), 3, "Expect: x\r\n") + "abc"))
        .await;
    client.until("0\r\n\r\n").await;
    client.write(&message(port, token, PING)).await;
    while client.1.matches(PONG).count() < 2 {
        assert!(client.piece().await);
    }
    let statuses: Vec<&str> = client.1.split("HTTP/1.1 ").skip(1).map(|text| &text[..3]).collect();
    assert_eq!(statuses, ["100", "200", "417", "200"]);
    listener.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_close_waits_for_a_running_call_and_then_cuts_it() {
    let world = world();
    let token = world.token();
    let listener = world
        .start(Limits {
            close_wait: ms(300),
            ..Limits::default()
        })
        .await;
    let port = port_of(&listener);
    let client = Client::new(port, &message(port, token.as_str(), CALL)).await;
    world.call_runs(1).await;
    let from = Instant::now();
    tokio::join!(listener.close(), listener.close());
    assert!(from.elapsed() >= ms(290));
    assert!(*world.calls.seen.lock().unwrap()[0].2.borrow(), "the call was told");
    assert_eq!(client.all().await, "");
    assert!(!fs::exists(&world.file).unwrap());
    // The call itself goes on.
    world.calls.ends.add_permits(1);
    until("the call to end", || world.calls.ended.load(Ordering::SeqCst) == 1).await;

    // A call that ends at the stop still gets its answer out; without one the close does not wait.
    let listener = world
        .start(Limits {
            close_wait: LONG,
            ..Limits::default()
        })
        .await;
    let port = port_of(&listener);
    let _client = Client::new(port, &message(port, token.as_str(), CALL)).await;
    world.call_runs(2).await;
    let from = Instant::now();
    tokio::join!(listener.close(), async {
        tokio::time::sleep(ms(50)).await;
        world.calls.ends.add_permits(1);
    });
    let listener = world.start(Limits::default()).await;
    listener.close().await;
    assert!(from.elapsed() < LONG);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_listener_that_is_dropped_ends() {
    let world = world();
    let token = world.token();
    let listener = world
        .start_claimed(Limits {
            close_wait: ms(50),
            ..Limits::default()
        })
        .await;
    let port = port_of(&listener);
    let idle = Client::new(port, "").await;
    let client = Client::new(port, &message(port, token.as_str(), CALL)).await;
    world.call_runs(1).await;
    drop(listener);
    assert_eq!(client.all().await + &idle.all().await, "");
    until("listen.json to go", || !fs::exists(&world.file).unwrap()).await;
    refuses(port).await;
}

// The runtime ends without a close, as when ksproxy start fails: the file goes too.
#[test]
fn a_listener_whose_runtime_ends_takes_its_file_along() {
    let world = world();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let token = world.token();
    let listener = runtime.block_on(world.start(Limits::default()));
    let port = port_of(&listener);
    let mut client = TcpStream::connect(("127.0.0.1", port)).unwrap();
    client
        .write_all(message(port, token.as_str(), CALL).as_bytes())
        .unwrap();
    wait_for("the call to run", || world.calls.seen() == 1);
    drop(runtime);
    assert!(!fs::exists(&world.file).unwrap());
    assert!(!matches!(client.read(&mut [0; 9]), Ok(1..)));
    drop(listener);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_report_timer_goes_on_after_an_event_that_fails() {
    let world = world();
    world.token();
    let mut options = world.options(Limits {
        wrong_window: ms(300),
        ..Limits::default()
    });
    let events = world.events.clone();
    options.on_event = Arc::new(move |event| {
        events.lock().unwrap().push(event.clone());
        match event {
            Event::Refused { count: 2.., .. } => Err("the terminal is gone".into()),
            _ => Ok(()),
        }
    });
    let listener = Listener::start(options).await.unwrap();
    let port = port_of(&listener);
    let sum = |events: &[Event]| -> u64 {
        let counts = events.iter().map(|event| match event {
            Event::Refused { count, .. } => *count,
            Event::Connected { .. } => 0,
        });
        counts.sum()
    };
    for round in 1..=2 {
        let asked = (ping(port, "ksp_a"), ping(port, "ksp_b"), ping(port, "ksp_c"));
        assert_eq!(tokio::join!(asked.0, asked.1, asked.2), (401, 401, 401));
        until("the report", || sum(&world.events()) == round * 3).await;
    }
    listener.close().await;
}

// A panic of the owner's function is as an error of it: at a tick of the timer, and in a request.
#[tokio::test(flavor = "multi_thread")]
async fn an_event_that_panics_does_not_end_the_listener() {
    let world = world();
    let token = world.token();
    let mut options = world.options(Limits {
        wrong_window: ms(100),
        ..Limits::default()
    });
    let events = world.events.clone();
    options.on_event = Arc::new(move |event| {
        events.lock().unwrap_or_else(PoisonError::into_inner).push(event);
        panic!("the terminal is gone");
    });
    let listener = Listener::start(options).await.unwrap();
    let port = port_of(&listener);
    let wrong = message(port, "ksp_wrong", PING);
    // The event of the first one is given at once, and cuts the request; the second one waits for the timer.
    assert_eq!(Client::new(port, &wrong).await.all().await, "");
    assert_eq!(ping(port, "ksp_wrong").await, 401);
    let told = || world.events.lock().unwrap_or_else(PoisonError::into_inner).len();
    until("the report", || told() == 2).await;
    tokio::time::sleep(ms(250)).await;
    // The first message of the address has an event too.
    assert_eq!(
        Client::new(port, &message(port, token.as_str(), PING))
            .await
            .all()
            .await,
        ""
    );
    assert_eq!(ping(port, token.as_str()).await, 200);
    assert!(fs::exists(&world.file).unwrap());
    listener.close().await;
}

// The answer to a request whose body is still coming arrives: the listener reads on for a moment before it closes.
#[tokio::test(flavor = "multi_thread")]
async fn a_refusal_arrives_while_the_body_is_still_coming() {
    let world = world();
    let token = world.token();
    let listener = world.start(Limits::default()).await;
    let port = port_of(&listener);
    let most = 1 << 30;
    for (text, status) in [
        (head(port, Some(token.as_str()), most, ""), 413),
        (head(port, Some("ksp_wrong"), most, ""), 401),
        (head(port, Some(token.as_str()), most, "").replace("/mcp", "/nope"), 404),
    ] {
        // None when the listener closed too early.
        let sent = move || {
            let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
            stream.write_all(text.as_bytes()).unwrap();
            let (from, piece) = (Instant::now(), vec![b'x'; 65_536]);
            while from.elapsed() < ms(300) {
                stream.write_all(&piece).ok()?;
            }
            let mut got = String::new();
            stream.read_to_string(&mut got).ok()?;
            Some(got)
        };
        // On a machine under load this client itself can stand still for longer than the listener waits.
        let tries = move || (0..5).find_map(|_| sent());
        let got = tokio::task::spawn_blocking(tries).await.unwrap();
        let got = got.expect("the listener closed while the body came");
        assert_eq!(answer_of(&got).status, status);
    }
    listener.close().await;
}

// How long a client that is refused and then drips on keeps its place.
async fn drips_on(listener: &Listener, port: u16, pause: Duration) -> Duration {
    let before = listener.shared.book().open();
    let from = Instant::now();
    let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let text = head(port, None, 1 << 30, "").replace("/mcp", "/nope");
    stream.write_all(text.as_bytes()).await.unwrap();
    let mut got = [0; 12];
    stream.read_exact(&mut got).await.unwrap();
    assert_eq!(&got, b"HTTP/1.1 404");
    while listener.shared.book().open() > before {
        stream.write_all(b"x").await.ok();
        tokio::time::sleep(pause).await;
    }
    from.elapsed()
}

// Whether it is so in one of a few tries: a machine under load can be slow by itself.
async fn once(listener: &Listener, port: u16, pause: Duration, is_so: fn(Duration) -> bool) -> bool {
    for _ in 0..5 {
        if is_so(drips_on(listener, port, pause).await) {
            return true;
        }
    }
    false
}

// Those that drip must not fill the places: with half of them taken, a refused client is closed at once.
#[tokio::test(flavor = "multi_thread")]
async fn with_half_of_the_places_taken_a_closing_connection_is_not_read_on() {
    for (max_connections, max_per_address) in [(4, 16), (64, 4)] {
        let world = world();
        let listener = world
            .start(Limits {
                max_connections,
                max_per_address,
                ..Limits::default()
            })
            .await;
        let port = port_of(&listener);
        // One of four: it is read on for as long as it drips, up to a second.
        assert!(once(&listener, port, ms(5), |time| time >= ms(900)).await);
        let _kept = Client::new(port, "").await;
        until("one open connection", || listener.shared.book().open() == 1).await;
        // So slowly that 16 waits for the next byte would take longer.
        assert!(once(&listener, port, ms(30), |time| time < ms(300)).await);
        listener.close().await;
    }
}

// A client that never stops sending is cut all the same.
#[tokio::test(flavor = "multi_thread")]
async fn a_client_that_sends_on_after_its_refusal_is_cut() {
    let world = world();
    let listener = world.start(Limits::default()).await;
    let port = port_of(&listener);
    let floods = move || {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream.write_all(head(port, None, 1 << 30, "").as_bytes()).unwrap();
        let (from, piece) = (Instant::now(), vec![b'x'; 65_536]);
        while stream.write_all(&piece).is_ok() {
            assert!(from.elapsed() < LONG, "never cut");
        }
    };
    tokio::task::spawn_blocking(floods).await.unwrap();
    until("its place to be free", || listener.shared.book().open() == 0).await;
    listener.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_write_that_fails_leaves_the_listener_running() {
    let world = world();
    let listener = world
        .start(Limits {
            listen_write: ms(1),
            ..Limits::default()
        })
        .await;
    let port = port_of(&listener);
    let folder = world.dir.path("st/listen");
    fs::remove_dir_all(&folder).unwrap();
    fs::write(&folder, "a file in the way").unwrap();
    let answer = send(port, &message(port, "ksp_any", PING)).await;
    assert_eq!(
        (answer.status, answer.body.as_str()),
        (401, "the token file cannot be read")
    );
    listener.close().await;
    assert_eq!(fs::read_to_string(&folder).unwrap(), "a file in the way");
}

// A pipe in the place of the token holds its reader. It holds one thread, and the requests are cut after their time.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_token_file_that_hangs_does_not_stop_the_listener() {
    let world = world();
    let listener = world
        .start(Limits {
            request: ms(300),
            close_wait: ms(50),
            ..Limits::default()
        })
        .await;
    let port = port_of(&listener);
    let path = token_path(&world.env).unwrap();
    let name = std::ffi::CString::new(path.clone()).unwrap();
    // SAFETY: the name ends with a 0 and lives until the call returns.
    assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
    let text = message(port, "ksp_any", PING);
    let asked = [&text, &text, &text].map(|text| async { Client::new(port, text).await.all().await });
    let [a, b, c] = asked;
    let (a, b, c) = tokio::join!(a, b, c);
    for got in [a, b, c] {
        assert!(
            got.starts_with("HTTP/1.1 408 ") || got.contains("the token file cannot be read"),
            "{got}"
        );
    }
    assert_eq!(send(port, "GET /nope HTTP/1.1\r\n\r\n").await.status, 404);
    // A writer lets the reader go, if it waits.
    let mut free = fs::OpenOptions::new();
    std::os::unix::fs::OpenOptionsExt::custom_flags(&mut free, libc::O_NONBLOCK);
    let writer = free.read(true).write(true).open(&path).unwrap();
    assert!(writer.as_raw_fd() >= 0);
    drop(writer);
    listener.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn each_project_gets_its_own_environment() {
    let world = world();
    let token = world.token();
    let mut options = world.options(Limits::default());
    options.projects = ["shop", "ops"]
        .map(|name| {
            (
                Some(name.to_owned()),
                Served {
                    env: Arc::new(paths::with_project(&world.env, Some(name))),
                    only: None,
                },
            )
        })
        .into();
    let listener = Listener::start(options).await.unwrap();
    let port = port_of(&listener);
    let text = message(port, token.as_str(), &PING.replace("ping", "project"));
    for name in ["shop", "ops"] {
        let answer = send(port, &text.replacen("/mcp", &format!("/p/{name}/mcp"), 1)).await;
        assert_eq!(js::parse(&answer.body).unwrap()["result"], name);
    }
    for path in ["/mcp", "/p/default/mcp", "/p/nope/mcp"] {
        assert_eq!(send(port, &text.replacen("/mcp", path, 1)).await.status, 404);
    }
    assert_eq!(listener.clients()[0]["projects"], json!(["shop", "ops"]));
    listener.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_ipv6_address_has_brackets() {
    if !own_interfaces().iter().any(|own| own.address.to_string() == "::1") {
        return;
    }
    let world = world();
    let token = world.token();
    let mut options = world.options(Limits::default());
    options.addresses = vec![address("::1", 0)];
    let listener = Listener::start(options).await.unwrap();
    let port = port_of(&listener);
    assert_eq!(listener.bound(), [format!("[::1]:{port}")]);
    for (host, status) in [
        ("[::1]", 200),
        ("[0:0:0:0:0:0:0:1]", 200),
        ("localhost", 200),
        ("127.0.0.1", 421),
    ] {
        let text = message(port, token.as_str(), PING).replacen("Host: 127.0.0.1", &format!("Host: {host}"), 1);
        let stream = tokio::net::TcpStream::connect(("::1", port)).await.unwrap();
        let mut client = Client(stream, String::new());
        client.write(&text).await;
        client.until("\r\n\r\n").await;
        assert_eq!(answer_of(&client.1).status, status, "{host}");
    }
    assert_eq!(listener.clients()[0]["from"], "::1");
    listener.close().await;
}

#[test]
fn a_link_local_peer_has_its_interface() {
    let text = |ip: &str, scope: u32| {
        super::super::address::peer_text(std::net::SocketAddrV6::new(ip.parse().unwrap(), 1, 0, scope).into())
    };
    assert_eq!(text("fd00::5", 0), "fd00::5");
    assert_eq!(text("fe80::1", 0), "fe80::1");
    assert_eq!(text("fe80::1", 4_000_000), "fe80::1%4000000");
    let loopback = own_interfaces()
        .into_iter()
        .find(|own| own.address.is_loopback())
        .unwrap()
        .name;
    let name = std::ffi::CString::new(loopback.clone()).unwrap();
    // SAFETY: the name ends with a 0 and lives until the call returns.
    let index = unsafe { libc::if_nametoindex(name.as_ptr()) };
    assert_eq!(text("fe80::1", index), format!("fe80::1%{loopback}"));
    let own = address(&format!("fe80::1%{loopback}"), 7443).to_socket().unwrap();
    assert_eq!(
        own,
        std::net::SocketAddrV6::new("fe80::1".parse().unwrap(), 7443, 0, index).into()
    );
}

// A certificate and its key, made for the tests of the part base.
fn material(name: &str) -> Tls {
    let all = js::parse(include_str!("../../../../base/tests/data/tls-cases.json")).unwrap();
    let part = |key: &str| all["certificates"][name][key].as_str().unwrap().as_bytes().to_vec();
    Tls {
        cert: part("pem"),
        key: part("key"),
    }
}

// Takes one certificate alone, and checks that the server holds its key.
#[derive(Debug)]
struct Pinned(CertificateDer<'static>, rustls::crypto::WebPkiSupportedAlgorithms);

impl rustls::client::danger::ServerCertVerifier for Pinned {
    fn verify_server_cert(
        &self,
        shown: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &rustls::pki_types::ServerName<'_>,
        _: &[u8],
        _: rustls::pki_types::UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        assert_eq!(shown, &self.0);
        Ok(rustls::client::danger::ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signed: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, certificate, signed, &self.1)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signed: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, certificate, signed, &self.1)
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.1.supported_schemes()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn tls_with_the_certificate_of_the_owner() {
    let world = world();
    let token = world.token();
    let mut options = world.options(Limits {
        request: ms(1000),
        ..Limits::default()
    });
    options.tls = Some(material("direct"));
    let listener = Listener::start(options).await.unwrap();
    assert_eq!(read(&world.file)["tls"], true);
    let port = port_of(&listener);
    let provider = rustls::crypto::aws_lc_rs::default_provider();
    let algorithms = provider.signature_verification_algorithms;
    let shown = CertificateDer::from_pem_slice(&material("direct").cert).unwrap();
    let ask = async |version: &'static rustls::SupportedProtocolVersion, text: String| {
        let mut config = rustls::ClientConfig::builder_with_provider(Arc::new(provider.clone()))
            .with_protocol_versions(&[version])
            .unwrap()
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(Pinned(shown.clone(), algorithms)))
            .with_no_client_auth();
        config.alpn_protocols = vec![b"http/1.1".to_vec()];
        let stream = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        let name = "localhost".try_into().unwrap();
        let mut stream = tokio_rustls::TlsConnector::from(Arc::new(config))
            .connect(name, stream)
            .await
            .unwrap();
        assert_eq!(stream.get_ref().1.alpn_protocol(), Some(&b"http/1.1"[..]));
        stream.write_all(text.as_bytes()).await.unwrap();
        let mut answer = String::new();
        // It ends with the goodbye of TLS.
        stream.read_to_string(&mut answer).await.unwrap();
        answer_of(&answer)
    };
    let text = message(port, token.as_str(), PING).replacen("Host", "Connection: close\r\nHost", 1);
    for version in [&rustls::version::TLS12, &rustls::version::TLS13] {
        let answer = ask(version, text.clone()).await;
        assert_eq!((answer.status, answer.body.as_str()), (200, PONG));
        // A Host without a port means 443.
        let answer = ask(version, text.replace(&format!(":{port}"), "")).await;
        assert_eq!(answer.status, 421);
    }
    // A client without TLS gets no HTTP answer, and one that says nothing is dropped after its time.
    assert!(!Client::new(port, &text).await.all().await.contains("HTTP"));
    let from = Instant::now();
    assert_eq!(Client::new(port, "").await.all().await, "");
    assert!(from.elapsed() >= ms(990));
    listener.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn tls_material_that_makes_no_server_gives_the_claim_back() {
    let world = world();
    let (good, other) = (material("direct"), material("leaf"));
    let pem = |name: &str| format!("-----BEGIN {name}-----\nAAAA\n-----END {name}-----\n").into_bytes();
    let start = "error:0480006C:PEM routines::no start line";
    let tag = "error:068000A8:asn1 encoding routines::wrong tag";
    let key = "error:1E08010C:DECODER routines::unsupported";
    // The texts are those of Node 24.
    for (cert, private, error) in [
        (b"not a certificate".to_vec(), good.key.clone(), start),
        (Vec::new(), good.key.clone(), start),
        (good.key.clone(), good.cert.clone(), start),
        (pem("CERTIFICATE"), good.key.clone(), tag),
        ([good.cert.clone(), pem("CERTIFICATE")].concat(), good.key.clone(), tag),
        (b"-----BEGIN CERTIFICATE-----\n!".to_vec(), good.key.clone(), tag),
        (good.cert.clone(), b"not a key".to_vec(), key),
        (good.cert.clone(), Vec::new(), key),
        (good.cert.clone(), pem("PRIVATE KEY"), key),
        (
            good.cert.clone(),
            other.key,
            "error:05800074:x509 certificate routines::key values mismatch",
        ),
    ] {
        let mut options = world.options(Limits::default());
        options.tls = Some(Tls { cert, key: private });
        assert_eq!(Listener::start(options).await.err().as_deref(), Some(error));
        assert!(!fs::exists(&world.file).unwrap());
    }
    let mut options = world.options(Limits::default());
    options.tls = Some(good);
    Listener::start(options).await.unwrap().close().await;
}

// test/listen.test.js: the clientInfo of _meta, and the User-Agent until a message names the client.
#[tokio::test(flavor = "multi_thread")]
async fn a_client_is_named_by_its_meta_or_its_user_agent() {
    let world = world();
    let token = world.token();
    let listener = world.start(Limits::default()).await;
    let port = port_of(&listener);
    let ask = async |body: Value, agent: &str| {
        let body = js::stringify(&body);
        let extra = if agent.is_empty() {
            String::new()
        } else {
            format!("User-Agent: {agent}\r\n")
        };
        let text = head(port, Some(token.as_str()), body.len(), &extra) + &body;
        assert_eq!(send(port, &text).await.status, 200);
        listener.clients()[0]["client"].as_str().unwrap().to_owned()
    };
    let ping = json!({"jsonrpc": "2.0", "id": 1, "method": "ping"});
    // A byte that starts a terminal sequence goes, and at most 64 characters stay.
    let long = format!("ag\u{9b}31ment {}", "x".repeat(100));
    assert_eq!(ask(ping.clone(), &long).await, format!("ag31ment {}", "x".repeat(55)));
    let meta = json!({"_meta": {"io.modelcontextprotocol/clientInfo": {"name": "new-agent", "version": "2.1"}}});
    let discover = json!({"jsonrpc": "2.0", "id": 1, "method": "server/discover", "params": meta});
    assert_eq!(ask(discover, "").await, "new-agent 2.1");
    let init = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"clientInfo": {"name": "test-agent", "version": "1.0"}}});
    let agent = "claude-code/2.1 (cli)";
    assert_eq!(ask(ping.clone(), agent).await, agent);
    assert_eq!(ask(init, agent).await, "test-agent 1.0");
    for params in [
        json!(null),
        json!([]),
        json!({"_meta": null}),
        json!({"_meta": {"io.modelcontextprotocol/clientInfo": "x"}}),
    ] {
        let mut odd = ping.clone();
        odd["params"] = params;
        assert_eq!(
            ask(odd, agent).await,
            "test-agent 1.0",
            "a name that a message gave stays"
        );
    }
    listener.close().await;
}

// The handler gets what of the project is exposed, and listen.json says what the listener was started with.
#[tokio::test(flavor = "multi_thread")]
async fn what_is_exposed_reaches_the_handler_and_listen_json() {
    let mut world = world();
    world.only = Some(Arc::new(|kind: &str, name: &str| kind == "echo" && name == "say"));
    world.counts = Some(json!([{"project": "default", "targets": "1 of 2 targets: echo/say"}]));
    world.key_file = Some("/made-up/key.pem".into());
    let token = world.token();
    let listener = world.start(Limits::default()).await;
    let port = port_of(&listener);
    let body = r#"{"jsonrpc":"2.0","id":1,"method":"only"}"#;
    let answer = send(port, &message(port, token.as_str(), body)).await;
    assert_eq!(answer.body, r#"{"jsonrpc":"2.0","id":1,"result":[true,false]}"#);
    let record = read(&world.file);
    assert_eq!(record["keyFile"], "/made-up/key.pem");
    assert_eq!(record["counts"], world.counts.clone().unwrap());
    let keys: Vec<&String> = record.as_object().unwrap().keys().collect();
    assert_eq!(
        keys,
        [
            "version",
            "pid",
            "processStartedAt",
            "addresses",
            "tls",
            "keyFile",
            "counts",
            "clients"
        ]
    );
    listener.close().await;
}

// A call whose wait ends at the stop is answered before the close cuts the connections.
#[tokio::test(flavor = "multi_thread")]
async fn a_call_that_ends_at_the_stop_gets_its_answer_out() {
    let world = world();
    let token = world.token();
    for round in 1..=20 {
        let listener = world
            .start(Limits {
                close_wait: LONG,
                ..Limits::default()
            })
            .await;
        let port = port_of(&listener);
        let body = r#"{"jsonrpc":"2.0","id":1,"method":"waits"}"#;
        let client = Client::new(port, &message(port, token.as_str(), body)).await;
        world.call_runs(round).await;
        let from = Instant::now();
        let (answer, ()) = tokio::join!(client.all(), listener.close());
        assert!(from.elapsed() < LONG);
        assert!(
            answer.ends_with("did not answer\"}"),
            "round {round}: {} bytes",
            answer.len()
        );
    }
}
