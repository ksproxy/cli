//! test/reconnect-login.test.js: the browser login of an mcp target at a reconnect, through start itself, with the
//! stand-ins of the MCP server and of the authorization server, a terminal on fake streams and a real store. The test
//! plays the user's browser. What `ksproxy reconnect` prints and opens is in src/reconnect_cli_tests.rs; here the
//! messages on the control socket are looked at, and the test acts as that command does.
//!
//! Linux only: the store of some cases is locked by a passphrase, which a Mac has not.
#![cfg(target_os = "linux")]

#[path = "support/agent.rs"]
mod agent;
#[path = "support/auth.rs"]
mod auth;
#[path = "support/fake.rs"]
mod fake;
#[path = "../../mcpkind/tests/common/http.rs"]
mod http;
#[path = "../../mcpkind/tests/common/mcp.rs"]
mod mcp;
#[path = "support/ports.rs"]
mod ports;
#[path = "reconnect_support/mod.rs"]
mod reconnect;
#[path = "support/room.rs"]
mod room;
#[path = "support/session.rs"]
mod session;
mod support;
#[path = "support/term.rs"]
mod term;

use ports::Listening;
use std::collections::HashSet;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ksp_base::http::{Fetch, FetchError, FetchRequest, Reply};
use ksp_base::opening_line::Exclusive;
use ksp_base::traits::{Boxed, Hook, Kinds, OwnerTerminal, Stop, StoreRead, Turn};
use ksp_base::{Env, js};
use ksp_mcpkind::kind::McpKind;
use ksp_secrets::vault_access::{Numbers, Settings, VaultAccess};
use ksp_start::signals::{ProcessSignals, Signal};
use ksp_start::start::StartOptions;
use ksp_wire::control::{Asked, Message, ask_control};
use reconnect::again::lock;
use reconnect::tty::Tty;
use reconnect::{has_row, ready_all, rows, session_of, until};
use serde_json::{Value, json};
use session::{Running, World};

const BUS: &str = "unix:path=/run/user/1000/bus";
const PASTE: &str = "or paste here the address the browser ended on (hidden): ";
const ENDED: &str = "the login ended: log in again";
const C10: &str = "the store is locked in the running start: stop start and start it again";
const NEW_PASS: &str = "new passphrase for the ksproxy store (hidden): ";
const AGAIN: &str = "the same passphrase again (hidden): ";
const ASK_PASS: &str = "passphrase of the ksproxy store (hidden): ";
const PASSPHRASE: &str = "pass-phrase-q7w3";
const SHOP_TOKEN: &str = "shop-token-made-up-0123";

type Opened = Arc<Mutex<Vec<String>>>;

/// The network of the mcp kind. While `reachable` is off nothing is reached; `hold` keeps the next renewal by a long
/// token until `let_go`.
struct Network {
    reachable: AtomicBool,
    there: http::Loopback,
    hold: AtomicBool,
    held: AtomicBool,
    let_go: tokio::sync::watch::Sender<bool>,
    renewals: Mutex<Vec<u16>>,
}

impl Default for Network {
    fn default() -> Network {
        Network {
            reachable: true.into(),
            there: http::Loopback::default(),
            hold: false.into(),
            held: false.into(),
            let_go: tokio::sync::watch::Sender::new(false),
            renewals: Mutex::default(),
        }
    }
}

impl Fetch for Network {
    fn fetch<'a>(&'a self, request: FetchRequest<'a>) -> Boxed<'a, Result<Reply, FetchError>> {
        Box::pin(async move {
            if !self.reachable.load(Ordering::SeqCst) {
                return Err(FetchError {
                    reason: Some("the connection was refused"),
                });
            }
            let renewal = request
                .body
                .is_some_and(|body| String::from_utf8_lossy(body).contains("grant_type=refresh_token"));
            if renewal && self.hold.swap(false, Ordering::SeqCst) {
                self.held.store(true, Ordering::SeqCst);
                let mut let_go = self.let_go.subscribe();
                let _ = let_go.wait_for(|go| *go).await;
            }
            let answer = self.there.fetch(request).await;
            if renewal && let Ok(answer) = &answer {
                lock(&self.renewals).push(answer.status);
            }
            answer
        })
    }
}

// What a browser asks of an address on this machine: the status and where it is sent on to.
fn get(address: &str) -> (u16, Option<String>) {
    request("GET", address, "")
}

fn request(method: &str, address: &str, body: &str) -> (u16, Option<String>) {
    let rest = address.strip_prefix("http://").expect("an address of this machine");
    let (host, path) = rest.split_once('/').expect("a path");
    let mut connection = std::net::TcpStream::connect(host).expect("the server");
    let form = "content-type: application/x-www-form-urlencoded\r\n";
    write!(
        connection,
        "{method} /{path} HTTP/1.1\r\nHost: {host}\r\n{form}content-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    )
    .expect("asked");
    let mut answer = Vec::new();
    connection.read_to_end(&mut answer).ok();
    let answer = String::from_utf8_lossy(&answer).into_owned();
    let status = answer.split(' ').nth(1).and_then(|s| s.parse().ok()).expect("a status");
    let location = answer.lines().find_map(|line| {
        let (name, value) = line.split_once(": ")?;
        name.eq_ignore_ascii_case("location").then(|| value.to_owned())
    });
    (status, location)
}

/// The address the browser is sent to from the authorization address.
async fn authorize_only(address: &str) -> String {
    let address = address.to_owned();
    let asked = tokio::task::spawn_blocking(move || get(&address).1.expect("a redirect"));
    asked.await.expect("no panic")
}

// An opener that keeps each address and plays the user.
fn player(opened: &Opened) -> Hook {
    let opened = opened.clone();
    Arc::new(move |address: &str| {
        lock(&opened).push(address.to_owned());
        let address = address.to_owned();
        std::thread::spawn(move || {
            if let (_, Some(back)) = get(&address) {
                get(&back);
            }
        });
    })
}

struct W {
    world: World,
    env: Env,
    auth: auth::AuthServer,
    mcp: mcp::McpHttp,
    refused: Arc<Mutex<HashSet<String>>>,
    network: Arc<Network>,
    login_wait: Duration,
    by_start: Opened,
    // How long `stop` of the terminal of start holds its caller, once the questions have ended.
    stop_takes: Duration,
}

// The terminal of start, whose `stop` returns late: what its end of a question frees runs on meanwhile.
struct SlowStop(Arc<dyn OwnerTerminal>, Duration);

impl Exclusive for SlowStop {
    fn run<'a>(&'a self, work: Box<dyn FnOnce(bool) + Send + 'a>) -> Boxed<'a, ()> {
        self.0.run(work)
    }
}

impl OwnerTerminal for SlowStop {
    fn can_ask(&self) -> bool {
        self.0.can_ask()
    }
    fn exclusive(&self, hidden: bool) -> Boxed<'_, Box<dyn Turn + '_>> {
        self.0.exclusive(hidden)
    }
    fn note(&self, text: &str) {
        self.0.note(text);
    }
    fn ctrl_c_cancels<'a>(
        &'a self,
        stop: Option<Stop>,
        before_block: Option<Arc<dyn Fn() + Send + Sync>>,
        work: Boxed<'a, ()>,
    ) -> Boxed<'a, ()> {
        self.0.ctrl_c_cancels(stop, before_block, work)
    }
    fn stop(&self) {
        self.0.stop();
        std::thread::sleep(self.1);
    }
    fn stopped(&self) -> bool {
        self.0.stopped()
    }
}

fn inventory_of(mcp: &str, notes: &str) -> Value {
    json!({"mcp": [
        {"name": "cloudflare", "url": mcp, "login": "oauth", "allow": ["get_issue"]},
        {"name": "keep", "url": mcp, "login": "token", "tokenEnv": "SHOP_TOKEN", "allow": ["get_issue"]},
        {"name": "notes", "command": [notes], "allow": ["get_issue"]},
    ]})
}

// The stand-ins and the folders of one test. The MCP server takes a token the authorization server issued unless it is
// in `refused`; keep's token is refused, so it is skipped.
async fn world(keychain: bool) -> W {
    room::take(24);
    let auth = auth::AuthServer::new(json!({})).await;
    let tools = json!([{"name": "get_issue", "description": "Get one issue",
        "inputSchema": {"type": "object", "properties": {"issue_key": {"type": "string"}}}}]);
    let server = mcp::McpHttp::new(json!({"tools": tools, "oauth": {"authServer": auth.issuer}})).await;
    let refused: Arc<Mutex<HashSet<String>>> = Arc::default();
    let (given, not) = (auth.giver(), refused.clone());
    lock(&server.tokens).accept = Some(Box::new(move |token: &str| {
        given().iter().any(|one| one == token) && !lock(&not).contains(token)
    }));
    let scratch = World::new(&json!({}));
    let notes = scratch.folder.script("notes", agent::MCP);
    let world = World::new(&inventory_of(&server.url, &notes));
    // The program of notes lives as long as the test.
    std::mem::forget(scratch);
    let mut env = world.env.clone();
    env.insert("NO_COLOR".into(), "1".into());
    env.insert("KSPROXY_HEALTH_MS".into(), "200".into());
    env.insert("SHOP_TOKEN".into(), SHOP_TOKEN.into());
    env.remove("DBUS_SESSION_BUS_ADDRESS");
    if keychain {
        env.insert("DBUS_SESSION_BUS_ADDRESS".into(), BUS.into());
    }
    let stand = |name: &str| format!("{}/../secrets/tests/cases/{name}", env!("CARGO_MANIFEST_DIR"));
    env.insert("KSPROXY_SECRET_TOOL".into(), stand("fake-secret-tool.sh"));
    env.insert("KSPROXY_SECURITY".into(), stand("fake-security.sh"));
    env.insert("FAKE_KEYCHAIN".into(), world.folder.at("keychain"));
    std::fs::create_dir_all(world.folder.at("keychain")).expect("the folder");
    W {
        world,
        env,
        auth,
        mcp: server,
        refused,
        network: Arc::default(),
        login_wait: Duration::from_secs(60),
        by_start: Arc::default(),
        stop_takes: Duration::ZERO,
    }
}

struct Started {
    run: Running,
    tty: Arc<Tty>,
}

impl W {
    fn kinds(&self) -> Arc<Kinds> {
        let mut kinds = ksp_kinds::all();
        kinds.0.retain(|kind| kind.names().key != "mcp");
        let mut mcp = McpKind::new(self.network.clone());
        mcp.limits.login.login_wait = self.login_wait;
        kinds.0.push(Arc::new(mcp));
        Arc::new(kinds)
    }

    // A start with a terminal on a fake TTY, or none, whose opener plays the user.
    fn launch(&self, is_tty: bool) -> Started {
        let tty = Tty::new(is_tty);
        let (kinds, used) = (self.kinds(), tty.clone());
        let opener = player(&self.by_start);
        let stop_takes = self.stop_takes;
        let options = StartOptions {
            all: true,
            ..StartOptions::default()
        };
        let run = session::run(&self.env, options, move |host| {
            host.kinds = kinds;
            host.limits.follow = Duration::from_millis(50);
            host.limits.opening_ms = 600_000;
            host.limits.reconnect_stop = Duration::from_secs(20);
            host.limits.call_wait = Duration::from_millis(300);
            let terminal = used.terminal(host.io.stderr.clone(), host.signals.clone());
            host.terminal = Some(Arc::new(SlowStop(terminal, stop_takes)));
            host.hooks.open_browser = Some(opener);
        });
        Started { run, tty }
    }

    async fn begin(&self, is_tty: bool) -> Started {
        let started = self.launch(is_tty);
        ready_all(&started.run, &self.env).await;
        started
    }

    fn store(&self) -> Arc<VaultAccess> {
        let tty = Tty::new(true);
        for _ in 0..3 {
            tty.types(&format!("{PASSPHRASE}\r"));
        }
        let err: Arc<support::Kept> = Arc::default();
        let terminal = tty.terminal(err, ProcessSignals::listen().expect("listen"));
        let settings = Settings {
            platform: "linux",
            scrypt: Numbers { n: 1024, r: 8, p: 1 },
            ..Settings::default()
        };
        Arc::new(VaultAccess::with(self.env.clone(), terminal, settings).expect("a store"))
    }

    async fn item(&self, name: &str) -> Value {
        match self.store().read("login", name).await {
            StoreRead::Value { value, .. } => value,
            StoreRead::Missing => panic!("no login {name}"),
            StoreRead::Failed { error, .. } => panic!("{error}"),
        }
    }

    // The login of `name` ends: the MCP server refuses its short token, and the authorization server its long one.
    async fn end(&self, name: &str) -> Value {
        let item = self.item(name).await;
        lock(&self.refused).insert(js::to_text(&item["accessToken"]));
        let body = format!("token={}", js::to_text(&item["refreshToken"]));
        let address = format!("{}/revoke", self.auth.base);
        tokio::task::spawn_blocking(move || request("POST", &address, &body))
            .await
            .expect("revoked");
        item
    }

    fn token_forms(&self) -> Vec<String> {
        let got = self.auth.server.got().into_iter();
        got.filter(|g| g.path == "/token").map(|g| g.body.to_string()).collect()
    }

    fn grants(&self) -> Vec<String> {
        let grant = |form: &String| {
            let found = form.split('&').find_map(|pair| pair.strip_prefix("grant_type="));
            found.expect("a grant").to_owned()
        };
        self.token_forms().iter().map(grant).collect()
    }

    async fn call(&self, env: &Env) -> (String, bool) {
        let args = json!({"target": "cloudflare", "tool": "get_issue", "arguments": {"issue_key": "SHOP-1"}});
        let answer = agent::call(env, "mcp_call", args).await;
        (answer.text, answer.is_error)
    }

    fn no_store(&self) -> bool {
        !std::path::Path::new(&self.world.state("vault/key.json")).exists()
    }

    // A start whose login of cloudflare was made at its begin and has ended since: a call refused it, and start wrote
    // its DOWN line.
    async fn ended_in_run(&self, is_tty: bool) -> (Started, Value) {
        let started = self.begin(is_tty).await;
        let err = started.run.err.text();
        assert!(has_row(&err, "mcp UP cloudflare 1 of 1 tool"), "{err}");
        let old = self.end("default/cloudflare").await;
        assert!(self.call(&self.env).await.1);
        let err = started.run.err.clone();
        let down = |row: &String| row.ends_with("cloudflare DOWN");
        until("the DOWN line", || rows(&err.text()).iter().any(down)).await;
        // The line ends after DOWN: the reason is in the log.
        let logged = std::fs::read_to_string(self.world.state("logs/audit.log")).expect("the log");
        assert!(
            logged
                .lines()
                .any(|line| line.contains("\"target_down\"") && line.contains(ENDED)),
            "{logged}"
        );
        (started, old)
    }

    // A start that began while no server of the login could be reached: no store exists yet.
    async fn no_store_yet(&self, is_tty: bool) -> Started {
        self.network.reachable.store(false, Ordering::SeqCst);
        let started = self.begin(is_tty).await;
        let err = started.run.err.text();
        assert!(
            rows(&err)
                .iter()
                .any(|r| r.starts_with("mcp SKIPPED cloudflare the browser login failed: ")),
            "{err}"
        );
        assert!(self.no_store());
        self.network.reachable.store(true, Ordering::SeqCst);
        started
    }

    // The first start makes the passphrase store and remembers the login; a second one runs with it locked and ended.
    async fn locked_and_ended(&self) -> Started {
        let first = self.launch(true);
        said(&first, NEW_PASS, 1).await;
        first.tty.types(&format!("{PASSPHRASE}\r"));
        said(&first, AGAIN, 1).await;
        first.tty.types(&format!("{PASSPHRASE}\r"));
        ready_all(&first.run, &self.env).await;
        assert_eq!(first.run.stop().await.0, Ok(0));
        self.end("default/cloudflare").await;
        self.network.reachable.store(false, Ordering::SeqCst);
        let started = self.begin(true).await;
        self.network.reachable.store(true, Ordering::SeqCst);
        started
    }
}

async fn said(started: &Started, text: &str, times: usize) {
    let err = started.run.err.clone();
    until(text, || err.text().matches(text).count() >= times).await;
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Sent {
    Login(String),
    Wait,
    Line(String),
}

struct Asking {
    sent: Arc<Mutex<Vec<Sent>>>,
    done: tokio::task::JoinHandle<Asked>,
}

// A reconnect on the control socket of `env`; `opener` gets the login address, as the command opens it.
fn asking(env: &Env, name: &str, opener: Option<Hook>) -> Asking {
    let socket = ksp_base::paths::control_socket_path(env).expect("the socket");
    let sent: Arc<Mutex<Vec<Sent>>> = Arc::default();
    let (keep, name) = (sent.clone(), name.to_owned());
    let done = tokio::spawn(async move {
        ask_control(&socket, &name, |message| {
            match message {
                Message::Login(address) => {
                    lock(&keep).push(Sent::Login(address.clone()));
                    if let Some(opener) = &opener {
                        opener(&address);
                    }
                }
                Message::Wait => lock(&keep).push(Sent::Wait),
                Message::Line(line) | Message::Error(line) => lock(&keep).push(Sent::Line(line)),
                Message::End(_) => {}
            }
            true
        })
        .await
    });
    Asking { sent, done }
}

impl Asking {
    async fn answer(self) -> (Vec<Sent>, Asked) {
        let asked = tokio::time::timeout(Duration::from_secs(60), self.done)
            .await
            .expect("it ends")
            .expect("no panic");
        let sent = lock(&self.sent).clone();
        (sent, asked)
    }

    fn address(&self) -> Option<String> {
        lock(&self.sent).iter().find_map(|one| match one {
            Sent::Login(address) => Some(address.clone()),
            _ => None,
        })
    }

    async fn login(&self) -> String {
        until("the login address", || self.address().is_some()).await;
        self.address().expect("an address")
    }
}

fn line(text: &str) -> Sent {
    Sent::Line(text.to_owned())
}

fn up() -> Sent {
    line("mcp cloudflare UP")
}

fn record(env: &Env) -> Option<Value> {
    let targets = session_of(env)["targets"].as_array().cloned().unwrap_or_default();
    targets.into_iter().find(|t| t["name"] == "cloudflare")
}

fn port_of(address: &str) -> u16 {
    let after = address
        .split("redirect_uri=http%3A%2F%2F127.0.0.1%3A")
        .nth(1)
        .expect("a redirect address");
    after.split('%').next().expect("a port").parse().expect("a number")
}

// The listener of the login, taken while it waits. The system chose its port and can give it to another test once it is
// closed, so what is asked for is this listener.
fn listener_of(address: &str) -> Listening {
    Listening::at(port_of(address))
}

async fn closed(listener: Listening) {
    until("the listener of the login to be closed", || listener.is_shut()).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_remembered_login_still_good_is_up_with_no_login_message() {
    let w = world(true).await;
    let started = w.begin(true).await;
    let opened = Opened::default();
    let (sent, asked) = asking(&w.env, "cloudflare", Some(player(&opened))).answer().await;
    assert_eq!((sent, asked), (vec![up()], Asked::End(true)));
    assert!(lock(&opened).is_empty());
    assert_eq!(started.run.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_login_whose_renewal_was_refused_is_made_again_through_the_address_for_the_command() {
    let w = world(true).await;
    let (started, old) = w.ended_in_run(true).await;
    let opened = Opened::default();
    let (sent, asked) = asking(&w.env, "cloudflare", Some(player(&opened))).answer().await;
    let addresses = lock(&opened).clone();
    assert_eq!(addresses.len(), 1);
    let address = addresses[0].clone();
    assert!(address.starts_with(&format!("{}/authorize?", w.auth.base)), "{address}");
    assert_eq!((sent, asked), (vec![Sent::Login(address), up()], Asked::End(true)));
    // The opener of start is not used at a reconnect.
    assert_eq!(lock(&w.by_start).len(), 1);
    // The paste question is asked in the terminal of start, at the begin and at the reconnect.
    assert_eq!(started.run.err.text().matches(PASTE).count(), 2);
    let item = w.item("default/cloudflare").await;
    assert_ne!(item["accessToken"], old["accessToken"]);
    assert_eq!(
        w.grants(),
        [
            "authorization_code",
            "refresh_token",
            "refresh_token",
            "authorization_code"
        ]
    );
    let record = record(&w.env).expect("a record");
    assert_eq!(record["state"], "up");
    assert!(record.get("reason").is_none());
    let answer = w.call(&w.env).await;
    assert_eq!(
        answer,
        (
            "exit code: 0\n--- stdout ---\ncalled get_issue with {\"issue_key\":\"SHOP-1\"}".into(),
            false
        )
    );
    let calls = w.mcp.calls();
    let bearer = format!("Bearer {}", js::to_text(&item["accessToken"]));
    assert_eq!(calls.last().expect("a call").0["authorization"], bearer);
    assert!(!started.run.err.text().contains("CLOSING"));
    assert_eq!(started.run.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn without_a_terminal_the_address_of_the_command_is_the_way_and_no_paste_is_asked() {
    let w = world(true).await;
    assert_eq!(w.begin(true).await.run.stop().await.0, Ok(0));
    lock(&w.by_start).clear();
    let (started, _) = w.ended_in_run(false).await;
    let opened = Opened::default();
    let (sent, asked) = asking(&w.env, "cloudflare", Some(player(&opened))).answer().await;
    let address = lock(&opened)[0].clone();
    assert_eq!((sent, asked), (vec![Sent::Login(address), up()], Asked::End(true)));
    assert_eq!(started.run.err.text().matches(PASTE).count(), 0);
    assert!(lock(&w.by_start).is_empty());
    assert!(!w.call(&w.env).await.1);
    assert_eq!(started.run.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_paste_in_the_terminal_of_start_ends_the_login_and_is_shown_nowhere() {
    let w = world(true).await;
    let (started, _) = w.ended_in_run(true).await;
    let pending = asking(&w.env, "cloudflare", None);
    let address = pending.login().await;
    said(&started, PASTE, 2).await;
    let back = authorize_only(&address).await;
    started.tty.types(&format!("{back}\r"));
    assert_eq!(
        pending.answer().await,
        (vec![Sent::Login(address), up()], Asked::End(true))
    );
    let code = back
        .split("code=")
        .nth(1)
        .expect("a code")
        .split('&')
        .next()
        .expect("a code");
    assert!(!started.run.err.text().contains(code) && !started.run.out.text().contains(code));
    assert!(!started.tty.raw.load(Ordering::SeqCst));
    assert_eq!(started.run.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_ctrl_c_at_the_paste_question_cancels_only_it() {
    let w = world(true).await;
    let (started, _) = w.ended_in_run(true).await;
    let pending = asking(&w.env, "cloudflare", None);
    let address = pending.login().await;
    said(&started, PASTE, 2).await;
    let tty = started.tty.clone();
    until("raw mode", || tty.raw.load(Ordering::SeqCst)).await;
    started.tty.types("\u{3}");
    until("the question to end", || !tty.raw.load(Ordering::SeqCst)).await;
    let back = authorize_only(&address).await;
    assert_eq!(
        tokio::task::spawn_blocking(move || get(&back).0).await.expect("asked"),
        200
    );
    assert_eq!(
        pending.answer().await,
        (vec![Sent::Login(address), up()], Asked::End(true))
    );
    assert_eq!(started.tty.interrupts.load(Ordering::SeqCst), 0, "no SIGINT");
    assert!(!started.run.err.text().contains("CLOSING"));
    assert_eq!(started.run.err.text().matches(PASTE).count(), 2, "not asked again");
    assert_eq!(started.run.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn no_answer_within_the_wait_of_the_login_skips_the_target_and_start_runs_on() {
    let mut w = world(true).await;
    w.login_wait = Duration::from_secs(3);
    let (started, _) = w.ended_in_run(true).await;
    let pending = asking(&w.env, "cloudflare", None);
    let address = pending.login().await;
    let listener = listener_of(&address);
    let why = "mcp cloudflare SKIPPED the browser login failed: no answer from the browser within 5 minutes";
    assert_eq!(
        pending.answer().await,
        (vec![Sent::Login(address.clone()), line(why)], Asked::End(false))
    );
    closed(listener).await;
    assert!(!started.run.err.text().contains("CLOSING"));
    assert_eq!(record(&w.env), None, "out of the session record");
    assert_eq!(started.run.stop().await.0, Ok(0));
}

// A stop at a question or a wait of the login of a reconnect: the command sees the connection close, start ends at once,
// no line of the target is written after CLOSING, CLOSED is the last line, raw mode is off and the port is free.
async fn stopped_at(started: Started, pending: Asking, signal: Signal) -> Vec<Sent> {
    // In some cases the browser has answered and the listener is closed already.
    let listener = pending.address().and_then(|address| Listening::find(port_of(&address)));
    let from = Instant::now();
    started.run.signals.send(signal);
    let (code, _, err) = started.run.ended().await;
    assert_eq!(code, Ok(0), "{err}");
    assert!(from.elapsed() < Duration::from_secs(10), "{:?}", from.elapsed());
    let (sent, asked) = pending.answer().await;
    assert_eq!(asked, Asked::Closed);
    let after = &err[err.find("CLOSING").expect("CLOSING")..];
    assert!(
        !after.lines().any(|l| l.split(' ').any(|w| w == "cloudflare")),
        "{after}"
    );
    assert!(err.lines().last().expect("lines").contains(" CLOSED "), "{err}");
    assert!(!started.tty.raw.load(Ordering::SeqCst));
    if let Some(listener) = listener {
        closed(listener).await;
    }
    sent
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_during_the_login_of_a_reconnect_ends_it_at_once() {
    let w = world(true).await;
    let (started, _) = w.ended_in_run(true).await;
    let pending = asking(&w.env, "cloudflare", None);
    pending.login().await;
    stopped_at(started, pending, Signal::Interrupt).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_at_the_paste_question_of_a_login() {
    let w = world(true).await;
    let (started, _) = w.ended_in_run(true).await;
    let pending = asking(&w.env, "cloudflare", None);
    pending.login().await;
    said(&started, PASTE, 2).await;
    stopped_at(started, pending, Signal::Terminate).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_while_a_login_waits_for_the_browser_without_a_terminal() {
    let w = world(true).await;
    assert_eq!(w.begin(true).await.run.stop().await.0, Ok(0));
    let (started, _) = w.ended_in_run(false).await;
    let pending = asking(&w.env, "cloudflare", None);
    pending.login().await;
    stopped_at(started, pending, Signal::Interrupt).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_store_that_must_be_made_waits_once_asks_twice_and_remembers_the_login() {
    let w = world(false).await;
    let started = w.no_store_yet(true).await;
    let opened = Opened::default();
    let pending = asking(&w.env, "cloudflare", Some(player(&opened)));
    said(&started, NEW_PASS, 1).await;
    // The wait is sent before the first prompt.
    let sent = pending.sent.clone();
    until("the wait", || lock(&sent).contains(&Sent::Wait)).await;
    started.tty.types(&format!("{PASSPHRASE}\r"));
    said(&started, AGAIN, 1).await;
    started.tty.types(&format!("{PASSPHRASE}\r"));
    let (sent, asked) = pending.answer().await;
    let address = lock(&opened)[0].clone();
    assert_eq!(
        (sent, asked),
        (vec![Sent::Login(address), Sent::Wait, up()], Asked::End(true))
    );
    assert!(w.item("default/cloudflare").await["accessToken"].is_string());
    assert!(!started.tty.raw.load(Ordering::SeqCst));
    assert_eq!(started.run.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_store_that_the_keychain_makes_needs_no_wait_and_no_question() {
    let w = world(true).await;
    let started = w.no_store_yet(true).await;
    let opened = Opened::default();
    let (sent, asked) = asking(&w.env, "cloudflare", Some(player(&opened))).answer().await;
    let address = lock(&opened)[0].clone();
    assert_eq!((sent, asked), (vec![Sent::Login(address), up()], Asked::End(true)));
    assert!(!started.run.err.text().contains(NEW_PASS));
    assert!(w.item("default/cloudflare").await["accessToken"].is_string());
    assert_eq!(started.run.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_ctrl_c_at_the_new_passphrase_leaves_the_target_up_and_the_login_not_remembered() {
    let w = world(false).await;
    let started = w.no_store_yet(true).await;
    let opened = Opened::default();
    let pending = asking(&w.env, "cloudflare", Some(player(&opened)));
    said(&started, NEW_PASS, 1).await;
    let tty = started.tty.clone();
    until("raw mode", || tty.raw.load(Ordering::SeqCst)).await;
    started.tty.types("\u{3}");
    let (sent, asked) = pending.answer().await;
    assert_eq!((sent.last(), asked), (Some(&up()), Asked::End(true)));
    assert_eq!(started.tty.interrupts.load(Ordering::SeqCst), 0, "no SIGINT");
    let err = started.run.err.text();
    let not = "cloudflare the login was not remembered: the store is locked";
    assert!(rows(&err).iter().any(|r| r.ends_with(not)), "{err}");
    assert!(!err.contains("CLOSING"));
    assert!(w.no_store());
    assert!(!started.tty.raw.load(Ordering::SeqCst));
    assert_eq!(started.run.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn without_a_terminal_a_store_that_must_be_made_is_not_made_and_the_target_is_up() {
    let w = world(false).await;
    let started = w.no_store_yet(false).await;
    let opened = Opened::default();
    let (sent, asked) = asking(&w.env, "cloudflare", Some(player(&opened))).answer().await;
    let address = lock(&opened)[0].clone();
    assert_eq!((sent, asked), (vec![Sent::Login(address), up()], Asked::End(true)));
    let err = started.run.err.text();
    let not = format!("cloudflare the login was not remembered: {C10}");
    assert!(rows(&err).iter().any(|r| r.ends_with(&not)), "{err}");
    assert!(!err.contains(NEW_PASS));
    assert!(w.no_store());
    assert_eq!(started.run.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_locked_store_with_the_ended_login_waits_asks_the_passphrase_then_gives_the_address() {
    let w = world(false).await;
    let started = w.locked_and_ended().await;
    let opened = Opened::default();
    let pending = asking(&w.env, "cloudflare", Some(player(&opened)));
    said(&started, ASK_PASS, 1).await;
    started.tty.types(&format!("{PASSPHRASE}\r"));
    let (sent, asked) = pending.answer().await;
    let address = lock(&opened)[0].clone();
    assert_eq!(
        (sent, asked),
        (vec![Sent::Wait, Sent::Login(address), up()], Asked::End(true))
    );
    assert_eq!(started.run.err.text().matches(ASK_PASS).count(), 1);
    assert_eq!(started.run.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_at_the_new_passphrase_of_a_store_that_a_login_makes_leaves_no_store() {
    for signal in [Signal::Interrupt, Signal::Terminate] {
        let w = world(false).await;
        let started = w.no_store_yet(true).await;
        let opened = Opened::default();
        let pending = asking(&w.env, "cloudflare", Some(player(&opened)));
        said(&started, NEW_PASS, 1).await;
        stopped_at(started, pending, signal).await;
        assert!(w.no_store());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_at_the_passphrase_of_a_locked_store_that_holds_the_ended_login() {
    let w = world(false).await;
    let started = w.locked_and_ended().await;
    let pending = asking(&w.env, "cloudflare", None);
    said(&started, ASK_PASS, 1).await;
    let sent = stopped_at(started, pending, Signal::Interrupt).await;
    assert_eq!(sent, [Sent::Wait], "no address");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_while_start_trades_the_code_of_a_login_writes_no_login() {
    let w = world(true).await;
    let (started, old) = w.ended_in_run(true).await;
    // The token address is held from the moment the browser is opened.
    let opened = Opened::default();
    let play = player(&opened);
    let options = w.auth.options.clone();
    let held: Hook = Arc::new(move |address: &str| {
        lock(&options)["delayMs"] = 20000.into();
        play(address);
    });
    let pending = asking(&w.env, "cloudflare", Some(held));
    until("the trade of the code", || {
        w.grants().iter().filter(|g| *g == "authorization_code").count() == 2
    })
    .await;
    stopped_at(started, pending, Signal::Interrupt).await;
    assert_eq!(w.item("default/cloudflare").await["accessToken"], old["accessToken"]);
}

// Every token and secret given out, and the state, code and verifier of each login.
fn secrets_of(w: &W) -> Vec<String> {
    let mut secrets = w.auth.given();
    secrets.push(SHOP_TOKEN.to_owned());
    for form in w.token_forms() {
        for pair in form.split('&') {
            if let Some((name, value)) = pair.split_once('=')
                && (name == "code" || name == "code_verifier")
            {
                secrets.push(value.to_owned());
            }
        }
    }
    secrets
}

#[tokio::test(flavor = "multi_thread")]
async fn no_token_code_or_secret_is_on_the_socket_in_an_output_the_log_or_the_session_files() {
    let w = world(true).await;
    let (started, _) = w.ended_in_run(true).await;
    let opened = Opened::default();
    let (sent, asked) = asking(&w.env, "cloudflare", Some(player(&opened))).answer().await;
    assert_eq!(asked, Asked::End(true));
    let session: Vec<String> = std::fs::read_dir(w.world.state("session"))
        .expect("the folder")
        .filter_map(|entry| std::fs::read(entry.expect("an entry").path()).ok())
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .collect();
    let (code, out, err) = started.run.stop().await;
    assert_eq!(code, Ok(0));
    let address = lock(&opened)[0].clone();
    let logins: Vec<&Sent> = sent.iter().filter(|m| matches!(m, Sent::Login(_))).collect();
    assert_eq!(logins, [&Sent::Login(address.clone())]);
    let audit = std::fs::read_to_string(w.world.state("logs/audit.log")).expect("the log");
    let mut seen = vec![format!("{sent:?}"), out.clone(), err.clone(), audit.clone()];
    seen.extend(session.clone());
    for secret in secrets_of(&w) {
        let chars: Vec<char> = secret.chars().collect();
        let ten = |from: usize| chars[from..from + 10.min(chars.len())].iter().collect::<String>();
        for part in [secret.clone(), ten(0), ten(chars.len().saturating_sub(10))] {
            assert!(seen.iter().all(|text| !text.contains(&part)), "a part of a secret");
        }
    }
    // The state is only in the login message and in the address lines, which are the address itself.
    let state = address
        .split("state=")
        .nth(1)
        .expect("a state")
        .split('&')
        .next()
        .expect("a state");
    let others: Vec<&Sent> = sent.iter().filter(|m| !matches!(m, Sent::Login(_))).collect();
    let mut without = vec![format!("{others:?}"), out, audit];
    without.extend(session);
    assert!(without.iter().all(|text| !text.contains(state)));
    for line in err.lines().filter(|l| l.contains(state)) {
        assert_eq!(line, address);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_renewal_of_the_old_entry_after_a_damaged_item_writes_nothing() {
    let w = world(true).await;
    let started = w.begin(true).await;
    // The item is damaged, so that the reconnect needs the browser; the server refuses the old short token, so that a
    // call starts the renewal, which is held.
    let old = w.item("default/cloudflare").await;
    let file = w
        .store()
        .item_path("login", "default/cloudflare")
        .await
        .expect("its path");
    std::fs::write(&file, "damaged").expect("damaged");
    lock(&w.refused).insert(js::to_text(&old["accessToken"]));
    w.network.hold.store(true, Ordering::SeqCst);
    let env = w.env.clone();
    let waiting = tokio::spawn(async move {
        let args = json!({"target": "cloudflare", "tool": "get_issue", "arguments": {"issue_key": "SHOP-1"}});
        agent::call(&env, "mcp_call", args).await
    });
    let network = w.network.clone();
    until("the renewal of the old entry", || network.held.load(Ordering::SeqCst)).await;
    let lock_file = format!("{file}.lock");
    assert!(std::path::Path::new(&lock_file).exists(), "the renewal holds the lock");
    let opened = Opened::default();
    let (sent, asked) = asking(&w.env, "cloudflare", Some(player(&opened))).answer().await;
    assert_eq!((sent.last(), asked), (Some(&up()), Asked::End(true)));
    let fresh = w.item("default/cloudflare").await;
    assert!(fresh["accessToken"] != old["accessToken"], "a new login");
    let printed = started.run.err.text();
    w.network.let_go.send_replace(true);
    until("the end of the renewal", || !std::path::Path::new(&lock_file).exists()).await;
    assert_eq!(
        w.grants().iter().filter(|g| *g == "refresh_token").count(),
        1,
        "the held renewal was sent"
    );
    let waiting = waiting.await.expect("the call");
    assert_eq!(
        waiting.text,
        "REFUSED (mcp cloudflare): the call failed inside the session"
    );
    assert!(
        w.item("default/cloudflare").await == fresh,
        "the store holds the new login"
    );
    assert_eq!(started.run.err.text(), printed, "nothing is said for the old entry");
    assert!(!w.call(&w.env).await.1);
    let bearer = format!("Bearer {}", js::to_text(&fresh["accessToken"]));
    assert!(
        w.mcp.calls().last().expect("a call").0["authorization"] == bearer,
        "the new token"
    );
    let (code, out, err) = started.run.stop().await;
    assert_eq!(code, Ok(0));
    assert!(
        w.auth
            .given()
            .iter()
            .all(|token| !out.contains(token) && !err.contains(token))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_renewal_of_the_old_entry_with_a_login_still_good_reaches_the_store_and_the_new_entry() {
    let w = world(true).await;
    let started = w.begin(true).await;
    let old = w.item("default/cloudflare").await;
    let short = js::to_text(&old["accessToken"]);
    lock(&w.refused).insert(short.clone());
    let file = w
        .store()
        .item_path("login", "default/cloudflare")
        .await
        .expect("its path");
    let lock_file = format!("{file}.lock");
    w.network.hold.store(true, Ordering::SeqCst);
    let env = w.env.clone();
    let waiting = tokio::spawn(async move {
        let args = json!({"target": "cloudflare", "tool": "get_issue", "arguments": {"issue_key": "SHOP-1"}});
        agent::call(&env, "mcp_call", args).await
    });
    let network = w.network.clone();
    until("the renewal of the old entry", || network.held.load(Ordering::SeqCst)).await;
    assert!(std::path::Path::new(&lock_file).exists(), "the renewal holds the lock");
    lock(&w.refused).remove(&short);
    let opened = Opened::default();
    let answer = asking(&w.env, "cloudflare", Some(player(&opened))).answer().await;
    assert_eq!(answer, (vec![up()], Asked::End(true)));
    assert!(lock(&opened).is_empty());
    assert_eq!(lock(&w.by_start).len(), 1, "only the login of the begin");
    let waiting = waiting.await.expect("the call");
    assert_eq!(
        waiting.text,
        "REFUSED (mcp cloudflare): the call failed inside the session"
    );
    let printed = started.run.err.text();
    w.network.let_go.send_replace(true);
    until("the end of the renewal", || !std::path::Path::new(&lock_file).exists()).await;
    assert_eq!(started.run.err.text(), printed, "nothing is said for the old entry");
    let renewed = w.item("default/cloudflare").await;
    assert!(renewed["refreshToken"] != old["refreshToken"] && renewed["accessToken"] != old["accessToken"]);
    assert!(w.auth.given().contains(&js::to_text(&renewed["refreshToken"])));
    // The server now refuses the old short token too: the new entry takes the renewed tokens from the store.
    lock(&w.refused).insert(short);
    assert!(!w.call(&w.env).await.1);
    let bearer = format!("Bearer {}", js::to_text(&renewed["accessToken"]));
    assert!(
        w.mcp.calls().last().expect("a call").0["authorization"] == bearer,
        "the renewed token"
    );
    let used = format!("refresh_token={}", js::to_text(&old["refreshToken"]));
    assert_eq!(w.token_forms().iter().filter(|f| f.contains(&used)).count(), 1);
    let statuses = lock(&w.network.renewals).clone();
    assert!(
        !statuses.is_empty() && statuses.iter().all(|s| *s == 200),
        "no renewal was refused: {statuses:?}"
    );
    assert!(
        !rows(&started.run.err.text())
            .iter()
            .any(|r| r.contains("cloudflare DOWN"))
    );
    assert_eq!(record(&w.env).expect("a record")["state"], "up");
    let (code, out, err) = started.run.stop().await;
    assert_eq!(code, Ok(0));
    assert!(
        w.auth
            .given()
            .iter()
            .all(|token| !out.contains(token) && !err.contains(token))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_login_is_per_project_and_target() {
    let w = world(true).await;
    let mut inventory = inventory_of(&w.mcp.url, &w.world.folder.script("notes-2", agent::MCP));
    inventory["mcp"].as_array_mut().expect("targets").remove(1);
    term::project(&w.world, "shop", &inventory);
    term::project(&w.world, "ops", &inventory);
    let (kinds, opener) = (w.kinds(), player(&w.by_start));
    let options = StartOptions {
        all: true,
        ..StartOptions::default()
    };
    let projects = [Some("shop"), Some("ops")];
    let tty = Tty::new(true);
    let used = tty.clone();
    let run = term::launch_many(&w.env, &projects, false, options, term::plain(), move |host, _| {
        host.terminal = Some(used.terminal(host.io.stderr.clone(), host.signals.clone()));
        host.kinds = kinds;
        host.hooks.open_browser = Some(opener);
    });
    let of = |name: &str| ksp_base::paths::with_project(&w.env, Some(name));
    for name in ["shop", "ops"] {
        run.shows(&format!("[{name}] Leave this running")).await;
        let socket = ksp_base::paths::control_socket_path(&of(name)).expect("the socket");
        run.until("the control socket", |_| {
            std::os::unix::net::UnixStream::connect(&socket).is_ok()
        })
        .await;
    }
    let ops = w.item("ops/cloudflare").await;
    w.end("shop/cloudflare").await;
    let opened = Opened::default();
    let (sent, asked) = asking(&of("shop"), "cloudflare", Some(player(&opened))).answer().await;
    assert_eq!((sent.last(), asked), (Some(&up()), Asked::End(true)));
    assert_eq!(lock(&opened).len(), 1);
    assert_eq!(w.item("ops/cloudflare").await, ops);
    assert!(!w.call(&of("shop")).await.1);
    let bearer = format!(
        "Bearer {}",
        js::to_text(&w.item("shop/cloudflare").await["accessToken"])
    );
    assert_eq!(w.mcp.calls().last().expect("a call").0["authorization"], bearer);
    assert_eq!(run.stop().await.0, Ok(0));
}

// A stop by a signal while the login write of a reconnect asks: nothing is said of the target any more, as in Node.
async fn stopped_at_the_new_passphrase(signal: Signal, stop_takes: Duration) {
    let mut w = world(false).await;
    w.stop_takes = stop_takes;
    let started = w.no_store_yet(true).await;
    let opened = Opened::default();
    let _pending = asking(&w.env, "cloudflare", Some(player(&opened)));
    said(&started, NEW_PASS, 1).await;
    let tty = started.tty.clone();
    until("raw mode", || tty.raw.load(Ordering::SeqCst)).await;
    let before = started.run.err.text().len();
    started.run.signals.send(signal);
    let (code, _, err) = started.run.ended().await;
    assert_eq!(code, Ok(0), "{err}");
    let said = &err[before..];
    let of_target: Vec<String> = rows(said)
        .into_iter()
        .filter(|row| row.split(' ').any(|word| word == "cloudflare"))
        .collect();
    assert_eq!(of_target, Vec::<String>::new(), "{said}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sigint_at_the_new_passphrase_stops_start_with_no_line_of_the_target() {
    stopped_at_the_new_passphrase(Signal::Interrupt, Duration::ZERO).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sigterm_at_the_new_passphrase_stops_start_with_no_line_of_the_target() {
    stopped_at_the_new_passphrase(Signal::Terminate, Duration::ZERO).await;
}

// The stop has begun for whatever the end of the question frees: the open that goes on finds it, though `stop` of the
// terminal has not returned.
#[tokio::test(flavor = "multi_thread")]
async fn the_open_that_the_stop_of_the_terminal_frees_says_nothing_of_its_target() {
    stopped_at_the_new_passphrase(Signal::Terminate, Duration::from_millis(500)).await;
}
