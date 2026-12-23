//! The cases of test/mcp-login.test.js: the login of a browser login, its store, its renewals and their lock, against
//! the stand-ins of an authorization server and of an MCP server on loopback, with a stand-in of the store in memory.

mod common {
    pub mod auth;
    pub mod http;
    pub mod owner;
}

use common::auth::{AuthServer, McpServer};
use common::http::Loopback;
use common::owner::{Terminal, follow};
use ksp_base::answers;
use ksp_base::http::{Fetch, FetchError, FetchRequest, Reply};
use ksp_base::traits::{Boxed, Hook, ShowAddress, Stop, Store, StoreRead};
use ksp_base::{Env, js};
use ksp_mcpkind::client::STOPPED;
use ksp_mcpkind::login::{
    LockOptions, Login, LoginLimits, LoginTarget, NOT_LOGGED_IN, OpenLogin, login_name, open_login,
    plain_login_warning, with_login_lock,
};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{Semaphore, watch};

const NAME: &str = "shop/cloudflare";
const KEY: &str = "login shop/cloudflare";
const T10: &str = "the store is locked: no terminal to ask for the passphrase";
const PLAIN: &str = "the browser login: plain http at its issuer, authorization address, token address, registration address and revocation address: its tokens travel without TLS, and anyone on the way to the login server can read them; use https when the server has it";
const SAY_OPEN: &str = "open this address in a browser to log in:";
const DAMAGED: &str = "the remembered login of shop/cloudflare cannot be read; the next login replaces it";
const LOCK_NOT_TAKEN: &str = "the lock of the login cannot be taken";
const ENDED: &str = "the login ended: log in again";
/// A pid that no process can have: above the highest pid of Linux and macOS.
const NO_PID: u32 = 2_147_483_646;

fn now_ms() -> i64 {
    ksp_base::time::now_ms()
}

fn iso(from_now: i64) -> String {
    ksp_base::time::iso_string(now_ms() + from_now)
}

struct Folder(String);

impl Folder {
    fn new() -> Folder {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let name = format!(
            "ksp-login-t-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        );
        let path = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&path).unwrap();
        Folder(std::fs::canonicalize(path).unwrap().to_string_lossy().into_owned())
    }

    fn file(&self, name: &str) -> String {
        format!("{}/{name}", self.0)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

#[derive(Default)]
struct Events(Mutex<Vec<String>>);

impl Events {
    fn push(&self, event: String) {
        self.0.lock().unwrap().push(event);
    }

    fn all(&self) -> Vec<String> {
        self.0.lock().unwrap().clone()
    }

    fn len(&self) -> usize {
        self.all().len()
    }

    fn count(&self, start: &str) -> usize {
        self.all().iter().filter(|e| e.starts_with(start)).count()
    }
}

/// What the reads after the first one give in place of the item.
#[derive(Clone)]
enum Later {
    Read(StoreRead),
    Panic,
}

/// A store in memory. One map for two of them is two processes with one store.
struct Memory {
    items: Arc<Mutex<HashMap<String, Value>>>,
    folder: Arc<Folder>,
    events: Arc<Events>,
    writes: Mutex<Vec<Value>>,
    reads: AtomicUsize,
    read: Mutex<Option<StoreRead>>,
    later: Mutex<Option<Later>>,
    write_error: Mutex<Option<String>>,
    path_error: Mutex<Option<String>>,
    /// A write waits for a permit; `writing` says that one began.
    gate: Mutex<Option<Arc<Semaphore>>>,
    writing: AtomicBool,
    /// Run in a read, once: a test changes the lock between the read under it and the token request.
    on_read: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl Memory {
    fn lock_of(&self) -> String {
        self.folder.file("login-shop-cloudflare.json.lock")
    }

    fn writes(&self) -> Vec<Value> {
        self.writes.lock().unwrap().clone()
    }

    fn set_read(&self, read: StoreRead) {
        *self.read.lock().unwrap() = Some(read);
    }

    fn fail_writes(&self, error: Option<&str>) {
        *self.write_error.lock().unwrap() = error.map(str::to_owned);
    }
}

fn value(value: Value) -> StoreRead {
    StoreRead::Value {
        value,
        written: "2026-12-05T10:00:00.000Z".to_owned(),
    }
}

fn store_error(error: &str, damaged: bool) -> StoreRead {
    StoreRead::Failed {
        error: error.to_owned(),
        damaged,
    }
}

impl Store for Memory {
    fn read<'a>(&'a self, kind: &'a str, name: &'a str) -> Boxed<'a, StoreRead> {
        Box::pin(async move {
            let count = self.reads.fetch_add(1, Ordering::SeqCst) + 1;
            self.events.push(format!("read {kind} {name}"));
            let hook = self.on_read.lock().unwrap().take_if(|_| count > 1);
            if let Some(hook) = hook {
                hook();
            }
            if let Some(read) = self.read.lock().unwrap().clone() {
                return read;
            }
            if count > 1 {
                let later = self.later.lock().unwrap().clone();
                match later {
                    Some(Later::Read(read)) => return read,
                    Some(Later::Panic) => panic!("a mistake of the store"),
                    None => {}
                }
            }
            let items = self.items.lock().unwrap();
            items
                .get(&format!("{kind} {name}"))
                .map_or(StoreRead::Missing, |item| value(item.clone()))
        })
    }

    fn write<'a>(&'a self, kind: &'a str, name: &'a str, item: &'a Value) -> Boxed<'a, Result<(), String>> {
        Box::pin(async move {
            self.events.push(format!("write {kind} {name} {}", js::stringify(item)));
            self.writes.lock().unwrap().push(item.clone());
            self.writing.store(true, Ordering::SeqCst);
            let gate = self.gate.lock().unwrap().clone();
            if let Some(gate) = gate {
                gate.acquire().await.unwrap().forget();
            }
            if let Some(error) = self.write_error.lock().unwrap().clone() {
                return Err(error);
            }
            self.items
                .lock()
                .unwrap()
                .insert(format!("{kind} {name}"), item.clone());
            Ok(())
        })
    }

    fn item_path<'a>(&'a self, kind: &'a str, name: &'a str) -> Boxed<'a, Result<String, String>> {
        Box::pin(async move {
            self.events.push(format!("itemPath {kind} {name}"));
            if let Some(error) = self.path_error.lock().unwrap().clone() {
                return Err(error);
            }
            Ok(self.folder.file(&format!("{kind}-{}.json", name.replace('/', "-"))))
        })
    }
}

/// What the token address is answered with in place of the stand-in.
#[derive(Clone)]
enum Instead {
    Answer(u16, String),
    Broken,
}

/// `fetch` over loopback that puts each request in the events: its address, headers and body as one text.
struct Recorder {
    events: Arc<Events>,
    token: String,
    instead: Mutex<Option<Instead>>,
    /// A renewal waits for a permit; `out` says that one is on its way.
    hold: Mutex<Option<Arc<Semaphore>>>,
    out: AtomicBool,
    loopback: Loopback,
}

struct Body(Option<Vec<u8>>);

impl ksp_base::http::Chunks for Body {
    fn next(&mut self) -> Boxed<'_, Result<Option<Vec<u8>>, FetchError>> {
        let chunk = self.0.take();
        Box::pin(async move { Ok(chunk) })
    }
}

fn reply_of(status: u16, body: &str) -> Reply {
    let headers = vec![
        ("content-type".to_owned(), "application/json".to_owned()),
        ("location".to_owned(), "http://127.0.0.1:9/".to_owned()),
    ];
    Reply {
        status,
        headers,
        body: Box::new(Body(Some(body.as_bytes().to_vec()))),
    }
}

impl Fetch for Recorder {
    fn fetch<'a>(&'a self, request: FetchRequest<'a>) -> Boxed<'a, Result<Reply, FetchError>> {
        let body = String::from_utf8_lossy(request.body.unwrap_or_default()).into_owned();
        self.events
            .push(format!("request {} {:?} {body}", request.url, request.headers));
        Box::pin(async move {
            if body.contains("grant_type=refresh_token") {
                let hold = self.hold.lock().unwrap().clone();
                if let Some(hold) = hold {
                    self.out.store(true, Ordering::SeqCst);
                    hold.acquire().await.unwrap().forget();
                }
            }
            if request.url == self.token {
                let instead = self.instead.lock().unwrap().clone();
                match instead {
                    Some(Instead::Answer(status, body)) => return Ok(reply_of(status, &body)),
                    Some(Instead::Broken) => return Err(FetchError::default()),
                    None => {}
                }
            }
            self.loopback.fetch(request).await
        })
    }
}

/// The stand-ins of one test.
struct World {
    auth: AuthServer,
    mcp: McpServer,
    events: Arc<Events>,
    items: Arc<Mutex<HashMap<String, Value>>>,
    folder: Arc<Folder>,
    state: Folder,
    fetch: Arc<Recorder>,
}

/// One open and what it was given and said.
struct Opened {
    got: Result<Login, (String, Option<&'static str>)>,
    terminal: Arc<Terminal>,
    opened: Arc<Mutex<Vec<String>>>,
    said: Arc<Mutex<Vec<String>>>,
    store: Arc<Memory>,
}

impl Opened {
    fn login(&self) -> &Login {
        self.got.as_ref().unwrap_or_else(|(error, _)| panic!("{error}"))
    }

    fn error(&self) -> &str {
        match &self.got {
            Ok(_) => panic!("a login"),
            Err((error, _)) => error,
        }
    }

    fn said(&self) -> Vec<String> {
        self.said.lock().unwrap().clone()
    }

    fn opened(&self) -> usize {
        self.opened.lock().unwrap().len()
    }
}

/// How one open differs from the usual.
#[derive(Default)]
struct With {
    store: Option<Arc<Memory>>,
    cannot_ask: bool,
    no_browser: bool,
    show: Option<ShowAddress>,
    stop: Option<Stop>,
    clock: Option<Arc<AtomicI64>>,
    limits: Option<LoginLimits>,
    all_hosts_plain: bool,
    ignore_remembered: bool,
    scopes: Option<Vec<Value>>,
    url: Option<String>,
    opener: Option<Hook>,
    /// The texts of the secret headers.
    secrets: Vec<String>,
    /// The time, which then stands still.
    at: Option<i64>,
}

fn limits() -> LoginLimits {
    LoginLimits {
        renew_before: Duration::from_secs(60),
        lock_wait: Duration::from_secs(5),
        lock_stale: Duration::from_secs(120),
        login_wait: Duration::from_secs(10),
    }
}

impl World {
    async fn new() -> World {
        World::with(json!({})).await
    }

    async fn with(auth: Value) -> World {
        let auth = AuthServer::new(auth).await;
        let mcp = McpServer::new(json!({ "oauth": { "authServer": auth.issuer, "accept": [] } })).await;
        let events = Arc::new(Events::default());
        let fetch = Arc::new(Recorder {
            events: events.clone(),
            token: format!("{}/token", auth.base),
            instead: Mutex::default(),
            hold: Mutex::default(),
            out: AtomicBool::new(false),
            loopback: Loopback::default(),
        });
        World {
            auth,
            mcp,
            events,
            items: Arc::default(),
            folder: Arc::new(Folder::new()),
            state: Folder::new(),
            fetch,
        }
    }

    fn store(&self) -> Arc<Memory> {
        Arc::new(Memory {
            items: self.items.clone(),
            folder: self.folder.clone(),
            events: self.events.clone(),
            writes: Mutex::default(),
            reads: AtomicUsize::new(0),
            read: Mutex::default(),
            later: Mutex::default(),
            write_error: Mutex::default(),
            path_error: Mutex::default(),
            gate: Mutex::default(),
            writing: AtomicBool::new(false),
            on_read: Mutex::default(),
        })
    }

    fn lock(&self) -> String {
        self.folder.file("login-shop-cloudflare.json.lock")
    }

    /// A remembered item with made-up tokens, put in the shared store.
    fn remember(&self, more: Value) -> Value {
        let mut item = json!({
            "version": 1, "url": self.mcp.url, "issuer": self.auth.issuer, "clientId": "client-made-up", "scopes": [],
            "accessToken": "ACCESS1", "refreshToken": "REFRESH1", "expiresAt": iso(600_000),
            "revocationAddress": format!("{}/revoke", self.auth.base),
        });
        for (key, value) in more.as_object().cloned().unwrap_or_default() {
            item[key] = value;
        }
        self.items.lock().unwrap().insert(KEY.to_owned(), item.clone());
        item
    }

    fn item(&self) -> Value {
        self.items.lock().unwrap().get(KEY).cloned().unwrap_or_default()
    }

    fn put(&self, item: Value) {
        self.items.lock().unwrap().insert(KEY.to_owned(), item);
    }

    fn gone(&self) {
        self.items.lock().unwrap().remove(KEY);
    }

    fn token_requests(&self) -> Vec<String> {
        let token = format!("request {}/token ", self.auth.base);
        self.events
            .all()
            .into_iter()
            .filter(|e| e.starts_with(&token))
            .collect()
    }

    fn refreshes(&self) -> Vec<String> {
        let all = self.token_requests().into_iter();
        all.filter_map(|r| {
            let body = r.rsplit(' ').next()?.to_owned();
            body.contains("grant_type=refresh_token").then_some(body)
        })
        .collect()
    }

    /// The long token of each renewal sent.
    fn sent(&self) -> Vec<String> {
        let of = |body: &String| {
            let pair = body.split('&').find_map(|p| p.strip_prefix("refresh_token="));
            pair.unwrap_or_default().to_owned()
        };
        self.refreshes().iter().map(of).collect()
    }

    /// The tokens and secrets the authorization server gave out.
    fn issued(&self) -> Vec<String> {
        self.auth.given()
    }

    fn never_sent(&self, token: &str) -> bool {
        !self
            .events
            .all()
            .iter()
            .any(|e| e.starts_with("request ") && e.contains(token))
    }

    async fn open(&self, with: With) -> Opened {
        let terminal = Arc::new(Terminal {
            cannot_ask: with.cannot_ask,
            ..Terminal::default()
        });
        let store = with.store.unwrap_or_else(|| self.store());
        let opened = Arc::new(Mutex::new(Vec::new()));
        let said = Arc::new(Mutex::new(Vec::new()));
        let (seen, lines) = (opened.clone(), said.clone());
        let player: Hook = Arc::new(move |address: &str| {
            seen.lock().unwrap().push(address.to_owned());
            tokio::spawn(follow(address.to_owned()));
        });
        let opener = with.opener.unwrap_or(player);
        let env = Env::from([("KSPROXY_STATE_DIR".to_owned(), self.state.0.clone())]);
        let target = LoginTarget {
            name: "cloudflare",
            url: with.url.as_deref().unwrap_or(&self.mcp.url),
            scopes: with.scopes.as_deref(),
            callback_port: None,
        };
        let clock = with.clock;
        let options = OpenLogin {
            env: &env,
            store: store.clone(),
            terminal: terminal.as_ref(),
            label: "",
            project: Some("shop"),
            browser: !with.no_browser,
            open_browser: Some(&opener),
            show_address: with.show.as_ref(),
            fetch: self.fetch.clone(),
            stop: with.stop,
            say: Arc::new(move |text: &str| lines.lock().unwrap().push(text.to_owned())),
            clock: match clock {
                _ if with.at.is_some() => {
                    let at = with.at.unwrap_or_default();
                    Arc::new(move || at)
                }
                Some(shift) => Arc::new(move || now_ms() + shift.load(Ordering::SeqCst)),
                None => Arc::new(now_ms),
            },
            limits: with.limits.unwrap_or_else(limits),
            local_hosts: if with.all_hosts_plain {
                Vec::new()
            } else {
                vec!["127.0.0.1".to_owned()]
            },
            ignore_remembered: with.ignore_remembered,
            server_headers: &[],
            hidden: &with.secrets,
            shown: Default::default(),
        };
        let got = tokio::time::timeout(Duration::from_secs(60), open_login(&target, &options)).await;
        let got = got.expect("the open did not end").map_err(|e| (e.error, e.reason));
        Opened {
            got,
            terminal,
            opened,
            said,
            store,
        }
    }

    /// A first login in the browser, remembered.
    async fn first(&self) -> Opened {
        let opened = self.open(With::default()).await;
        opened.login().remember().await;
        opened
    }
}

async fn header(login: &Login) -> String {
    tokio::time::timeout(Duration::from_secs(30), login.header())
        .await
        .expect("the header did not come")
}

async fn renew(login: &Login) -> bool {
    let sent = header(login).await;
    renew_with(login, &sent).await
}

async fn renew_with(login: &Login, sent: &str) -> bool {
    tokio::time::timeout(Duration::from_secs(30), login.renew(sent))
        .await
        .expect("the renewal did not end")
}

fn token_of(header: &str) -> &str {
    header.strip_prefix("Bearer ").expect("a bearer token")
}

fn no_locks(world: &World) -> bool {
    std::fs::read_dir(&world.folder.0)
        .unwrap()
        .all(|e| !e.unwrap().file_name().to_string_lossy().ends_with(".lock"))
}

async fn wait_until(what: &str, mut check: impl FnMut() -> bool) {
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(std::time::Instant::now() < deadline, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

const LOGIN: &str = "kinds.mcp.login";

#[test]
fn the_name_and_the_plain_warning_answer_as_node() {
    answers::check(LOGIN, "loginName", |a| {
        Ok(login_name(a[0].as_str(), a[1].as_str().unwrap()).into())
    });
    answers::check(LOGIN, "plainLoginWarning", |a| {
        let addresses = a[0].as_array().unwrap();
        let local: Vec<String> = a.get(1).and_then(Value::as_array).map_or_else(
            || ksp_base::checks::LOCAL_HOSTS.map(str::to_owned).to_vec(),
            |all| all.iter().map(|v| v.as_str().unwrap().to_owned()).collect(),
        );
        Ok(plain_login_warning(addresses, &local).map_or(Value::Null, Into::into))
    });
}

#[test]
fn the_fixed_texts_the_limits_and_the_name_of_a_login() {
    assert_eq!(
        NOT_LOGGED_IN,
        "not logged in: run ksproxy start in a terminal once, or ksproxy reconnect for this target while start runs"
    );
    let limits = LoginLimits::default();
    assert_eq!(
        [
            limits.renew_before,
            limits.lock_wait,
            limits.lock_stale,
            limits.login_wait
        ]
        .map(|d| d.as_secs()),
        [60, 30, 120, 300]
    );
    assert_eq!(login_name(Some("shop"), "cloudflare"), NAME);
    assert_eq!(login_name(None, "cloudflare"), "default/cloudflare");
}

#[tokio::test]
async fn first_start_the_browser_login_runs_and_nothing_is_written_until_remember() {
    let w = World::new().await;
    let opened = w.open(With::default()).await;
    assert_eq!(opened.opened(), 1);
    let login = opened.login();
    assert!(login.fresh() && !login.ended());
    let header = header(login).await;
    let issued = w.issued();
    assert_eq!(header, format!("Bearer {}", issued[0]));
    assert!(opened.store.writes().is_empty(), "nothing is written before remember");
    login.remember().await;
    let writes = opened.store.writes();
    assert_eq!(writes.len(), 1);
    let item = &writes[0];
    let keys: Vec<&String> = item.as_object().unwrap().keys().collect();
    assert_eq!(
        keys,
        [
            "version",
            "url",
            "issuer",
            "clientId",
            "scopes",
            "accessToken",
            "refreshToken",
            "expiresAt",
            "revocationAddress"
        ]
    );
    assert_eq!(item["version"], 1);
    assert_eq!(item["url"], w.mcp.url.as_str());
    assert_eq!(item["issuer"], w.auth.issuer.as_str());
    assert!(item["clientId"].as_str().unwrap().starts_with("client-"));
    assert_eq!(item["scopes"], json!([]));
    assert_eq!(
        (item["accessToken"].as_str(), item["refreshToken"].as_str()),
        (Some(issued[0].as_str()), Some(issued[1].as_str()))
    );
    assert!(item["expiresAt"].as_str().unwrap() > iso(3_000_000).as_str());
    assert_eq!(item["revocationAddress"], format!("{}/revoke", w.auth.base));
    assert_eq!(w.events.count(&format!("write {KEY} ")), 1);
    login.remember().await;
    assert_eq!(opened.store.writes().len(), 1, "a second remember writes nothing");
    assert!(no_locks(&w));
    let shown = format!("{login:?} {:?}", opened.said());
    assert!(!shown.contains(&issued[0]) && !shown.contains(&issued[1]));
}

#[tokio::test]
async fn plain_http_is_said_once_before_any_other_line_and_never_its_host() {
    let w = World::new().await;
    let opened = w
        .open(With {
            all_hosts_plain: true,
            ..With::default()
        })
        .await;
    let said = opened.said();
    assert_eq!(said.iter().filter(|l| *l == PLAIN).count(), 1);
    assert_eq!(said[0], PLAIN);
    assert!(!said.iter().any(|l| l.contains("127.0.0.1")));
    assert!(said.contains(&SAY_OPEN.to_owned()));
    let plain_not = w.open(With::default()).await;
    assert_eq!(plain_not.said()[0], SAY_OPEN);
}

#[tokio::test]
async fn no_remembered_login_and_no_browser_or_no_terminal_is_not_logged_in() {
    let w = World::new().await;
    for with in [
        With {
            no_browser: true,
            ..With::default()
        },
        With {
            cannot_ask: true,
            ..With::default()
        },
    ] {
        let opened = w.open(with).await;
        assert_eq!(opened.error(), NOT_LOGGED_IN);
        assert_eq!(opened.opened(), 0);
        assert_eq!(opened.terminal.asked.load(Ordering::SeqCst), 0);
    }
    assert!(w.token_requests().is_empty());
}

#[tokio::test]
async fn a_reconnect_gives_show_address_and_the_login_runs_without_a_terminal_that_can_ask() {
    let w = World::new().await;
    let shown = Arc::new(AtomicUsize::new(0));
    let show = {
        let shown = shown.clone();
        let show: ShowAddress = Arc::new(move |address: &str| {
            shown.fetch_add(1, Ordering::SeqCst);
            tokio::spawn(follow(address.to_owned()));
            true
        });
        show
    };
    let opened = w
        .open(With {
            cannot_ask: true,
            show: Some(show.clone()),
            ..With::default()
        })
        .await;
    assert!(opened.login().fresh());
    assert_eq!((shown.load(Ordering::SeqCst), opened.opened()), (1, 0));
    assert_eq!(opened.terminal.asked.load(Ordering::SeqCst), 0);
    assert_eq!(w.token_requests().len(), 1);
    let none = w
        .open(With {
            no_browser: true,
            show: Some(show),
            ..With::default()
        })
        .await;
    assert_eq!(none.error(), NOT_LOGGED_IN);
    assert_eq!(shown.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_login_that_ends_later_is_used_and_one_that_ends_soon_is_renewed_first() {
    let w = World::new().await;
    w.remember(json!({}));
    let opened = w.open(With::default()).await;
    assert!(!opened.login().fresh());
    assert_eq!(header(opened.login()).await, "Bearer ACCESS1");
    assert!(w.token_requests().is_empty());
    assert_eq!(opened.opened(), 0);

    let first = w
        .open(With {
            ignore_remembered: true,
            ..With::default()
        })
        .await;
    first.login().remember().await;
    let mut before = w.item();
    before["expiresAt"] = iso(30_000).into();
    w.put(before.clone());
    let later = w.open(With::default()).await;
    assert!(!later.login().fresh());
    assert_eq!(later.opened(), 0);
    let refreshes = w.refreshes();
    assert_eq!(refreshes.len(), 1);
    let form = format!(
        "grant_type=refresh_token&refresh_token={}&client_id={}&resource={}",
        before["refreshToken"].as_str().unwrap(),
        before["clientId"].as_str().unwrap(),
        js::encode_form(&w.mcp.url)
    );
    assert_eq!(refreshes[0], form);
    let new = header(later.login()).await;
    assert_ne!(new, header(first.login()).await);
    assert_eq!(w.item()["accessToken"], token_of(&new));
}

#[tokio::test]
async fn a_login_is_never_sent_to_another_server() {
    let w = World::new().await;
    let other = AuthServer::new(json!({})).await;
    w.remember(json!({}));
    w.mcp.oauth("authServer", other.issuer.clone().into());
    let moved = w.open(With::default()).await;
    assert!(moved.login().fresh());
    assert_eq!(moved.opened(), 1);
    assert!(w.never_sent("REFRESH1") && w.never_sent("ACCESS1"));
    assert!(
        other
            .server
            .got()
            .iter()
            .all(|r| !r.body.contains("REFRESH1") && !r.path.contains("ACCESS1"))
    );

    let v = World::new().await;
    v.remember(json!({ "url": format!("{}/other", v.mcp.base) }));
    assert!(v.open(With::default()).await.login().fresh());
    assert!(v.never_sent("REFRESH1") && v.never_sent("ACCESS1"));

    // The short token goes only to the MCP server, the long one only to the token address of this discovery.
    let u = World::new().await;
    let opened = u.first().await;
    assert!(renew(opened.login()).await);
    let issued = u.issued();
    assert_eq!(issued.len(), 4);
    let token = format!("request {}/token ", u.auth.base);
    let events = u.events.all();
    for event in events.iter().filter(|e| e.starts_with("request ")) {
        assert!(
            !event.contains(&issued[0]) && !event.contains(&issued[2]),
            "no request here carries a short token"
        );
        for refresh in [&issued[1], &issued[3]] {
            assert!(
                !event.contains(refresh.as_str()) || event.starts_with(&token),
                "{event}"
            );
        }
    }
}

#[tokio::test]
async fn the_scopes_of_a_remembered_login_hold_every_name_of_the_target() {
    let w = World::new().await;
    w.remember(json!({ "scopes": ["user:read"] }));
    let both = || Some(vec![json!("user:read"), json!("dns.read")]);
    let lacking = w
        .open(With {
            scopes: both(),
            ..With::default()
        })
        .await;
    assert!(lacking.login().fresh());
    assert!(w.never_sent("ACCESS1") && w.never_sent("REFRESH1"));
    let none = w
        .open(With {
            scopes: both(),
            no_browser: true,
            ..With::default()
        })
        .await;
    assert_eq!(none.error(), NOT_LOGGED_IN);
    w.remember(json!({ "scopes": ["user:read", "dns.read"] }));
    let more = w
        .open(With {
            scopes: Some(vec![json!("dns.read"), json!("dns.read")]),
            ..With::default()
        })
        .await;
    assert!(!more.login().fresh());
    assert_eq!(header(more.login()).await, "Bearer ACCESS1");
    assert!(!w.open(With::default()).await.login().fresh());
    let asked = World::new().await;
    let opened = asked
        .open(With {
            scopes: Some(vec![json!("user:read")]),
            ..With::default()
        })
        .await;
    opened.login().remember().await;
    assert_eq!(asked.item()["scopes"], json!(["user:read"]));
    assert!(renew(opened.login()).await);
    assert_eq!(asked.item()["scopes"], json!(["user:read"]));
}

#[tokio::test]
async fn a_remembered_value_that_is_no_login_of_this_shape_is_not_used() {
    let w = World::new().await;
    let no = || With {
        no_browser: true,
        ..With::default()
    };
    for shape in [
        json!({ "version": 2 }),
        json!({ "version": "1" }),
        json!({ "clientId": "" }),
        json!({ "clientId": 7 }),
        json!({ "clientId": "client\u{1}made-up" }),
        json!({ "clientId": "c".repeat(1025) }),
        json!({ "scopes": "user:read" }),
        json!({ "scopes": [7] }),
        json!({ "accessToken": "has space" }),
        json!({ "accessToken": 7 }),
        json!({ "refreshToken": "has space" }),
        json!({ "refreshToken": 7 }),
        json!({ "expiresAt": "not a date" }),
        json!({ "expiresAt": 7 }),
        json!({ "url": 7 }),
        json!({ "issuer": null }),
    ] {
        w.remember(shape.clone());
        assert_eq!(w.open(no()).await.error(), NOT_LOGGED_IN, "{shape}");
    }
    for key in [
        "version",
        "url",
        "issuer",
        "clientId",
        "scopes",
        "accessToken",
        "refreshToken",
        "expiresAt",
    ] {
        let mut item = w.remember(json!({}));
        item.as_object_mut().unwrap().shift_remove(key);
        w.put(item);
        assert_eq!(w.open(no()).await.error(), NOT_LOGGED_IN, "without {key}");
    }
    for item in [json!("not an object"), Value::Null, json!([1])] {
        w.put(item);
        assert_eq!(w.open(no()).await.error(), NOT_LOGGED_IN);
    }
    assert!(w.never_sent("REFRESH1"));
    w.remember(json!({ "clientId": "c".repeat(1024), "refreshToken": null, "expiresAt": null }));
    let used = w.open(no()).await;
    assert_eq!(header(used.login()).await, "Bearer ACCESS1");
    assert!(w.token_requests().is_empty());
}

#[tokio::test]
async fn the_new_long_token_is_written_before_the_new_short_one_is_given() {
    let w = World::new().await;
    let opened = w.first().await;
    assert!(renew(opened.login()).await);
    let issued = w.issued();
    assert_eq!(token_of(&header(opened.login()).await), issued[2]);
    assert_eq!(w.item()["refreshToken"], issued[3].as_str());
    assert!(no_locks(&w));
}

#[tokio::test]
async fn renewals_never_overlap_also_between_two_processes() {
    let w = World::new().await;
    let opened = w.first().await;
    let old = header(opened.login()).await;
    let (a, b) = tokio::join!(renew_with(opened.login(), &old), renew_with(opened.login(), &old));
    assert!(a && b);
    assert_eq!(w.refreshes().len(), 1);

    let one = w.open(With::default()).await;
    let two = w.open(With::default()).await;
    let sent = header(one.login()).await;
    assert_eq!(header(two.login()).await, sent);
    let before = w.token_requests().len();
    let (a, b) = tokio::join!(renew_with(one.login(), &sent), renew_with(two.login(), &sent));
    assert!(a && b);
    assert_eq!(w.token_requests().len(), before + 1);
    let newest = w.item()["accessToken"].as_str().unwrap().to_owned();
    for login in [one.login(), two.login()] {
        assert_eq!(header(login).await, format!("Bearer {newest}"));
        assert!(login.hidden().read().unwrap().contains(&newest));
    }
    assert!(no_locks(&w));
}

fn lock_text(pid: u32) -> String {
    format!("{pid} {}\n", iso(0))
}

fn make_old(file: &str) {
    let old = std::time::SystemTime::now() - Duration::from_secs(200);
    std::fs::File::options()
        .write(true)
        .open(file)
        .unwrap()
        .set_modified(old)
        .unwrap();
}

#[tokio::test]
async fn a_lock_of_a_gone_pid_or_an_old_one_is_taken_over_and_one_held_too_long_keeps_the_login() {
    let w = World::new().await;
    let opened = w.first().await;
    let lock = w.lock();
    std::fs::write(&lock, lock_text(NO_PID)).unwrap();
    assert!(renew(opened.login()).await);
    assert!(!std::path::Path::new(&lock).exists());
    std::fs::write(&lock, lock_text(std::process::id())).unwrap();
    make_old(&lock);
    assert!(renew(opened.login()).await);
    assert!(!std::path::Path::new(&lock).exists());

    std::fs::write(&lock, lock_text(std::process::id())).unwrap();
    let short = LoginLimits {
        lock_wait: Duration::from_millis(300),
        ..limits()
    };
    let held = w
        .open(With {
            limits: Some(short),
            ..With::default()
        })
        .await;
    let sent = header(held.login()).await;
    let count = w.token_requests().len();
    assert!(!renew_with(held.login(), &sent).await);
    assert!(!held.login().ended());
    assert_eq!(held.login().renewal_error().as_deref(), Some(LOCK_NOT_TAKEN));
    assert_eq!(header(held.login()).await, sent);
    assert_eq!(w.token_requests().len(), count);
    assert!(std::path::Path::new(&lock).exists(), "a lock of another is not removed");
}

fn waiting(wait: u64) -> LockOptions {
    LockOptions {
        wait: Duration::from_millis(wait),
        stale: Duration::from_secs(120),
        stop: None,
    }
}

#[tokio::test]
async fn the_lock_file_its_release_a_stop_and_a_lock_that_cannot_be_made() {
    use std::os::unix::fs::PermissionsExt;
    let dir = Folder::new();
    let lock = dir.file("item.json.lock");
    let path = lock.clone();
    let got = with_login_lock(&lock, &waiting(1000), |held| async move {
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(
            text.starts_with(&format!("{} 2", std::process::id())) && text.ends_with("Z\n"),
            "{text}"
        );
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        let mut states = vec![held.held()];
        std::fs::write(&path, "another").unwrap();
        states.push(held.held());
        std::fs::remove_file(&path).unwrap();
        states.push(held.held());
        std::fs::write(&path, &text).unwrap();
        states.push(held.held());
        states
    })
    .await;
    assert_eq!(got.ok(), Some(vec![true, false, false, true]));
    assert!(!std::path::Path::new(&lock).exists());
    // A lock that is no longer this one's when the work ends is left in place.
    let path = lock.clone();
    with_login_lock(&lock, &waiting(1000), |_| async move {
        std::fs::write(&path, "another").unwrap()
    })
    .await
    .ok();
    assert_eq!(std::fs::read_to_string(&lock).unwrap(), "another");
    std::fs::remove_file(&lock).unwrap();

    let (stopper, stop) = watch::channel(true);
    let stopped = LockOptions {
        stop: Some(stop.clone()),
        ..waiting(1000)
    };
    let got = with_login_lock(&lock, &stopped, |_| async {}).await.err().unwrap();
    assert_eq!((got.error, got.gone), (STOPPED, false));
    std::fs::write(&lock, format!("{} now\n", std::process::id())).unwrap();
    stopper.send_replace(false);
    let later = LockOptions {
        stop: Some(stop),
        ..waiting(20_000)
    };
    let (got, ()) = tokio::join!(with_login_lock(&lock, &later, |_| async {}), async {
        tokio::time::sleep(Duration::from_millis(200)).await;
        stopper.send_replace(true);
    });
    assert_eq!(got.err().unwrap().error, STOPPED);
    std::fs::remove_file(&lock).unwrap();

    let got = with_login_lock(&dir.file("gone/x.lock"), &waiting(1000), |_| async {})
        .await
        .err()
        .unwrap();
    assert_eq!((got.error, got.gone), (LOCK_NOT_TAKEN, true));
    assert!(!std::path::Path::new(&dir.file("gone")).exists());
    std::fs::write(dir.file("file"), "").unwrap();
    let got = with_login_lock(&dir.file("file/x.lock"), &waiting(200), |_| async {})
        .await
        .err()
        .unwrap();
    assert_eq!((got.error, got.gone), (LOCK_NOT_TAKEN, false));
    // A folder, and a link to itself, at the place of the lock: never read, waited for.
    std::fs::create_dir(&lock).unwrap();
    let got = with_login_lock(&lock, &waiting(200), |_| async {}).await.err().unwrap();
    assert_eq!((got.error, got.gone), (LOCK_NOT_TAKEN, false));
    std::fs::remove_dir(&lock).unwrap();
    std::os::unix::fs::symlink(&lock, &lock).unwrap();
    assert!(with_login_lock(&lock, &waiting(200), |_| async {}).await.is_err());
    std::fs::remove_file(&lock).unwrap();
    // A text that names no pid, of a lock that is not old, is waited for.
    std::fs::write(&lock, "").unwrap();
    assert!(with_login_lock(&lock, &waiting(200), |_| async {}).await.is_err());
    make_old(&lock);
    assert!(with_login_lock(&lock, &waiting(200), |_| async {}).await.is_ok());
}

#[tokio::test]
async fn a_named_pipe_at_the_place_of_the_lock_is_waited_for_and_does_not_hang() {
    let dir = Folder::new();
    let lock = dir.file("item.json.lock");
    let name = std::ffi::CString::new(lock.clone()).unwrap();
    // SAFETY: the name is a text that ends in one byte 0.
    assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
    let options = LockOptions {
        stale: Duration::ZERO,
        ..waiting(300)
    };
    let got = tokio::time::timeout(Duration::from_secs(10), with_login_lock(&lock, &options, |_| async {})).await;
    assert!(got.expect("it hangs").is_err());
    use std::os::unix::fs::FileTypeExt;
    assert!(
        std::fs::symlink_metadata(&lock).unwrap().file_type().is_fifo(),
        "never taken over"
    );
}

#[tokio::test]
async fn work_under_a_lock_that_is_dropped_releases_it() {
    let dir = Folder::new();
    let lock = dir.file("item.json.lock");
    let options = waiting(1000);
    let started = tokio::time::timeout(
        Duration::from_millis(200),
        with_login_lock(&lock, &options, |_| std::future::pending::<()>()),
    );
    assert!(started.await.is_err());
    assert!(!std::path::Path::new(&lock).exists());
}

#[tokio::test]
async fn a_header_that_is_no_longer_the_current_one_sends_nothing_and_gives_true() {
    let w = World::new().await;
    let opened = w.first().await;
    let old = header(opened.login()).await;
    assert!(renew_with(opened.login(), &old).await);
    let count = w.token_requests().len();
    assert!(renew_with(opened.login(), &old).await);
    assert!(renew_with(opened.login(), "Bearer something-else").await);
    assert_eq!(w.token_requests().len(), count);
}

#[tokio::test]
async fn a_refused_renewal_ends_the_login_once_and_nothing_more_is_sent() {
    let w = World::new().await;
    let opened = w.first().await;
    let login = opened.login();
    let calls = Arc::new(Mutex::new(Vec::new()));
    let hook = |name: &'static str| -> Hook {
        let calls = calls.clone();
        Arc::new(move |reason: &str| calls.lock().unwrap().push(format!("{name} {reason}")))
    };
    login.on_ended(hook("a"));
    login.on_ended(hook("b"));
    w.auth.set("refuse", true.into());
    let sent = header(login).await;
    let asks = opened.terminal.asked.load(Ordering::SeqCst);
    assert!(!renew_with(login, &sent).await);
    assert!(login.ended());
    assert_eq!(*calls.lock().unwrap(), [format!("a {ENDED}"), format!("b {ENDED}")]);
    assert_eq!(opened.opened(), 1);
    assert_eq!(opened.terminal.asked.load(Ordering::SeqCst), asks);
    let count = w.token_requests().len();
    assert_eq!(header(login).await, sent);
    assert!(!renew_with(login, &sent).await);
    assert_eq!(w.token_requests().len(), count);
    login.on_ended(hook("c"));
    assert_eq!(calls.lock().unwrap()[2], format!("c {ENDED}"));

    let v = World::new().await;
    v.remember(json!({ "refreshToken": null }));
    let lone = v.open(With::default()).await;
    assert!(!renew_with(lone.login(), "Bearer ACCESS1").await);
    assert!(lone.login().ended());
    assert!(v.token_requests().is_empty());
}

#[tokio::test]
async fn each_refusal_of_the_token_address_ends_the_login_and_any_other_failure_keeps_it() {
    for (status, error, ends) in [
        (400, "invalid_grant", true),
        (401, "invalid_client", true),
        (400, "unauthorized_client", true),
        (400, "invalid_request", false),
        (500, "invalid_grant", false),
        (200, "", false),
    ] {
        let w = World::new().await;
        w.first().await;
        let body = if error.is_empty() {
            json!({ "token_type": "Bearer" })
        } else {
            json!({ "error": error })
        };
        *w.fetch.instead.lock().unwrap() = Some(Instead::Answer(status, js::stringify(&body)));
        let opened = w.open(With::default()).await;
        assert!(!renew(opened.login()).await, "{status} {error}");
        assert_eq!(opened.login().ended(), ends, "{status} {error}");
    }
    let w = World::new().await;
    let opened = w.first().await;
    *w.fetch.instead.lock().unwrap() = Some(Instead::Broken);
    let sent = header(opened.login()).await;
    assert!(!renew_with(opened.login(), &sent).await);
    assert!(!opened.login().ended());
    assert_eq!(header(opened.login()).await, sent);
}

#[tokio::test]
async fn at_open_a_refused_renewal_of_a_remembered_login_is_a_login_that_is_not_there() {
    let w = World::new().await;
    w.remember(json!({ "expiresAt": iso(1000) }));
    let opened = w.open(With::default()).await;
    assert!(opened.login().fresh());
    assert_eq!(opened.opened(), 1);
    assert_eq!(w.sent()[0], "REFRESH1");
    w.remember(json!({ "expiresAt": iso(1000) }));
    assert_eq!(
        w.open(With {
            no_browser: true,
            ..With::default()
        })
        .await
        .error(),
        NOT_LOGGED_IN
    );
    w.remember(json!({}));
    let ignored = w
        .open(With {
            ignore_remembered: true,
            no_browser: true,
            ..With::default()
        })
        .await;
    assert_eq!(ignored.error(), NOT_LOGGED_IN);
    assert_eq!(ignored.store.reads.load(Ordering::SeqCst), 0);
    let fresh = w
        .open(With {
            ignore_remembered: true,
            ..With::default()
        })
        .await;
    assert!(fresh.login().fresh());
    assert_eq!(fresh.store.reads.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn a_damaged_item_is_no_login_and_an_error_of_the_store_skips_the_target() {
    let w = World::new().await;
    let store = w.store();
    store.set_read(store_error(DAMAGED, true));
    assert!(
        w.open(With {
            store: Some(store),
            ..With::default()
        })
        .await
        .login()
        .fresh()
    );
    for error in [T10, "the store cannot be read"] {
        let store = w.store();
        store.set_read(store_error(error, false));
        let locked = w
            .open(With {
                store: Some(store),
                ..With::default()
            })
            .await;
        assert_eq!(locked.error(), error);
        assert_eq!(locked.opened(), 0);
        assert_eq!(locked.terminal.asked.load(Ordering::SeqCst), 0);
    }
}

#[tokio::test]
async fn the_writes_of_a_renewal_none_before_remember_and_a_failed_one_is_said() {
    let w = World::new().await;
    let store = w.store();
    let opened = w
        .open(With {
            store: Some(store.clone()),
            ..With::default()
        })
        .await;
    assert!(renew(opened.login()).await);
    assert!(store.writes().is_empty());
    assert!(no_locks(&w));
    opened.login().remember().await;
    assert_eq!(store.writes()[0]["accessToken"], w.issued()[2].as_str());

    let failing = w.store();
    failing.fail_writes(Some(T10));
    let said = w
        .open(With {
            store: Some(failing),
            ..With::default()
        })
        .await;
    let sent = header(said.login()).await;
    assert!(renew_with(said.login(), &sent).await);
    assert_eq!(
        said.said().last().unwrap(),
        &format!("the renewed login was not remembered: {T10}; the next start logs in again")
    );
    assert_ne!(header(said.login()).await, sent);

    let lost = w.store();
    lost.fail_writes(Some(T10));
    let fresh = w
        .open(With {
            store: Some(lost.clone()),
            ignore_remembered: true,
            ..With::default()
        })
        .await;
    fresh.login().remember().await;
    assert_eq!(
        fresh.said().last().unwrap(),
        &format!("the login was not remembered: {T10}")
    );
    assert!(renew(fresh.login()).await);
    assert_eq!(lost.writes().len(), 1);
    let ended = w.store();
    let gone = w
        .open(With {
            store: Some(ended.clone()),
            ignore_remembered: true,
            ..With::default()
        })
        .await;
    w.auth.set("refuse", true.into());
    assert!(!renew(gone.login()).await);
    gone.login().remember().await;
    assert!(ended.writes().is_empty());
}

#[tokio::test]
async fn a_renewal_whose_store_fails_gives_false_and_keeps_the_login() {
    let w = World::new().await;
    w.first().await;
    for case in 0..3 {
        let store = w.store();
        match case {
            0 => *store.path_error.lock().unwrap() = Some(T10.to_owned()),
            1 => *store.later.lock().unwrap() = Some(Later::Panic),
            _ => *store.later.lock().unwrap() = Some(Later::Read(store_error(T10, false))),
        }
        let opened = w
            .open(With {
                store: Some(store),
                ..With::default()
            })
            .await;
        let sent = header(opened.login()).await;
        let count = w.token_requests().len();
        assert!(!renew_with(opened.login(), &sent).await);
        assert!(!opened.login().ended());
        assert_eq!(header(opened.login()).await, sent);
        assert_eq!(w.token_requests().len(), count);
        let reason = if case == 1 { "the renewal failed" } else { T10 };
        assert_eq!(opened.login().renewal_error().as_deref(), Some(reason));
        assert!(no_locks(&w), "{case}");
    }
}

#[tokio::test]
async fn under_the_lock_a_damaged_or_wrong_item_is_renewed_with_the_own_token_and_replaced() {
    let w = World::new().await;
    w.first().await;
    for answer in [
        store_error(DAMAGED, true),
        value(json!({ "version": 2 })),
        value(json!("not an object")),
    ] {
        let store = w.store();
        *store.later.lock().unwrap() = Some(Later::Read(answer));
        let opened = w
            .open(With {
                store: Some(store.clone()),
                ..With::default()
            })
            .await;
        let own = w.item();
        assert!(renew(opened.login()).await);
        assert_eq!(w.sent().last().unwrap(), own["refreshToken"].as_str().unwrap());
        assert_eq!(store.writes().len(), 1);
        assert_eq!(w.item()["accessToken"], token_of(&header(opened.login()).await));
    }
}

#[tokio::test]
async fn under_the_lock_an_item_gone_or_of_another_login_is_not_written_over() {
    let changes = [
        None,
        Some(("url", json!("http://127.0.0.1:9/mcp"))),
        Some(("issuer", json!("http://127.0.0.1:9"))),
        Some(("scopes", json!([]))),
    ];
    for change in changes {
        let w = World::new().await;
        let scoped = || Some(vec![json!("user:read")]);
        w.open(With {
            scopes: scoped(),
            ..With::default()
        })
        .await
        .login()
        .remember()
        .await;
        let store = w.store();
        let opened = w
            .open(With {
                store: Some(store.clone()),
                scopes: scoped(),
                ..With::default()
            })
            .await;
        let own = w.item();
        match &change {
            None => w.gone(),
            Some((key, to)) => {
                let mut other = own.clone();
                other[*key] = to.clone();
                other["accessToken"] = "ACCESS9".into();
                other["refreshToken"] = "REFRESH9".into();
                w.put(other);
            }
        }
        let item = w.item();
        assert!(renew(opened.login()).await);
        assert_eq!(
            w.sent().last().unwrap(),
            own["refreshToken"].as_str().unwrap(),
            "{change:?}"
        );
        assert!(w.never_sent("REFRESH9"));
        assert!(store.writes().is_empty());
        assert_eq!(w.item(), item);
        // From now on: no lock, no store.
        let paths = w.events.count("itemPath ");
        assert!(renew(opened.login()).await);
        assert_eq!(w.events.count("itemPath "), paths);
        opened.login().remember().await;
        assert!(store.writes().is_empty());
        assert_eq!(w.item(), item);
    }
}

#[tokio::test]
async fn after_a_failed_write_the_login_keeps_its_own_long_token() {
    let w = World::new().await;
    w.first().await;
    let stored = w.item();
    let store = w.store();
    store.fail_writes(Some(T10));
    let opened = w
        .open(With {
            store: Some(store),
            ..With::default()
        })
        .await;
    for _ in 0..3 {
        assert!(renew(opened.login()).await);
    }
    let issued = w.issued();
    assert_eq!(w.sent(), [issued[1].clone(), issued[3].clone(), issued[5].clone()]);
    assert!(!opened.login().ended());
    let said = opened.said();
    assert_eq!(
        said.iter()
            .filter(|l| l.starts_with("the renewed login was not remembered: "))
            .count(),
        3
    );
    assert_eq!(w.item(), stored);
}

#[tokio::test]
async fn remember_waits_for_a_renewal_under_way_and_a_renewal_waits_for_remember() {
    let w = World::with(json!({ "delayMs": 200 })).await;
    let store = w.store();
    let opened = w
        .open(With {
            store: Some(store.clone()),
            ..With::default()
        })
        .await;
    let sent = header(opened.login()).await;
    let login = opened.login();
    let (renewed, ()) = tokio::join!(biased; renew_with(login, &sent), login.remember());
    assert!(renewed);
    let issued = w.issued();
    let writes = store.writes();
    assert_eq!(writes.len(), 1);
    assert_eq!(
        (writes[0]["accessToken"].as_str(), writes[0]["refreshToken"].as_str()),
        (Some(issued[2].as_str()), Some(issued[3].as_str()))
    );

    let v = World::new().await;
    let store = v.store();
    let opened = v
        .open(With {
            store: Some(store.clone()),
            ..With::default()
        })
        .await;
    let sent = header(opened.login()).await;
    let login = opened.login();
    let ((), renewed) = tokio::join!(biased; login.remember(), renew_with(login, &sent));
    assert!(renewed);
    let written: Vec<String> = store
        .writes()
        .iter()
        .map(|w| w["accessToken"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(written, [token_of(&sent).to_owned(), v.issued()[2].clone()]);
}

#[tokio::test]
async fn the_new_short_token_is_given_only_after_its_write() {
    let w = World::new().await;
    w.first().await;
    let store = w.store();
    let gate = Arc::new(Semaphore::new(0));
    *store.gate.lock().unwrap() = Some(gate.clone());
    let opened = w
        .open(With {
            store: Some(store.clone()),
            ..With::default()
        })
        .await;
    let old = header(opened.login()).await;
    let login = opened.login();
    let (renewed, ()) = tokio::join!(renew_with(login, &old), async {
        wait_until("the write", || store.writing.load(Ordering::SeqCst)).await;
        assert_eq!(header(login).await, old);
        gate.add_permits(1);
    });
    assert!(renewed);
    assert_ne!(header(login).await, old);
}

#[tokio::test]
async fn a_renewal_that_its_caller_gives_up_still_ends_and_writes() {
    let w = World::new().await;
    w.first().await;
    let store = w.store();
    let gate = Arc::new(Semaphore::new(0));
    *store.gate.lock().unwrap() = Some(gate.clone());
    let opened = w
        .open(With {
            store: Some(store.clone()),
            ..With::default()
        })
        .await;
    let old = header(opened.login()).await;
    tokio::select! {
        _ = opened.login().renew(&old) => panic!("the write is held"),
        () = wait_until("the write", || store.writing.load(Ordering::SeqCst)) => {}
    }
    gate.add_permits(1);
    wait_until("the new token", || w.item()["accessToken"] != token_of(&old)).await;
    wait_until("the lock to go", || no_locks(&w)).await;
    assert!(renew_with(opened.login(), &old).await);
    assert_ne!(header(opened.login()).await, old);
}

#[tokio::test]
async fn a_remembered_login_about_to_end_without_a_long_token_is_no_login() {
    let w = World::new().await;
    w.remember(json!({ "refreshToken": null, "expiresAt": iso(1000) }));
    let opened = w.open(With::default()).await;
    assert!(opened.login().fresh());
    assert_eq!(opened.opened(), 1);
    assert_eq!(
        w.open(With {
            no_browser: true,
            ..With::default()
        })
        .await
        .error(),
        NOT_LOGGED_IN
    );
    w.remember(json!({ "refreshToken": null }));
    let used = w
        .open(With {
            no_browser: true,
            ..With::default()
        })
        .await;
    assert_eq!(header(used.login()).await, "Bearer ACCESS1");
}

#[tokio::test]
async fn a_short_lived_token_is_renewed_at_half_of_its_lifetime_and_a_long_one_near_its_end() {
    let w = World::with(json!({ "expiresIn": 30 })).await;
    let clock = Arc::new(AtomicI64::new(0));
    let opened = w
        .open(With {
            clock: Some(clock.clone()),
            ..With::default()
        })
        .await;
    for _ in 0..10 {
        header(opened.login()).await;
    }
    assert!(w.refreshes().is_empty());
    clock.fetch_add(20_000, Ordering::SeqCst);
    header(opened.login()).await;
    assert_eq!(w.refreshes().len(), 1);
    for _ in 0..9 {
        header(opened.login()).await;
    }
    assert_eq!(w.refreshes().len(), 1);

    let v = World::new().await;
    let clock = Arc::new(AtomicI64::new(0));
    let opened = v
        .open(With {
            clock: Some(clock.clone()),
            ..With::default()
        })
        .await;
    clock.fetch_add((3600 - 600) * 1000, Ordering::SeqCst);
    header(opened.login()).await;
    assert!(v.refreshes().is_empty(), "with 10 minutes left");
    clock.fetch_add((600 - 30) * 1000, Ordering::SeqCst);
    header(opened.login()).await;
    assert_eq!(v.refreshes().len(), 1, "with 30 seconds left");
}

#[tokio::test]
async fn the_item_read_again_under_the_lock_is_taken_when_newer_and_good() {
    let w = World::new().await;
    let first = w.first().await;
    let one = w.open(With::default()).await;
    assert!(renew(first.login()).await);
    let newer = w.item();
    let mut due = newer.clone();
    due["expiresAt"] = iso(1000).into();
    w.put(due);
    let count = w.token_requests().len();
    assert!(renew(one.login()).await);
    assert_eq!(w.token_requests().len(), count + 1);
    assert_eq!(w.sent().last().unwrap(), newer["refreshToken"].as_str().unwrap());

    let two = w.open(With::default()).await;
    let own = w.item();
    let mut other = own.clone();
    other["issuer"] = "http://127.0.0.1:9".into();
    other["accessToken"] = "ACCESS9".into();
    other["refreshToken"] = "REFRESH9".into();
    w.put(other);
    assert!(renew(two.login()).await);
    assert_eq!(w.sent().last().unwrap(), own["refreshToken"].as_str().unwrap());
    assert!(w.never_sent("REFRESH9"));
    assert_eq!(
        w.item()["refreshToken"],
        "REFRESH9",
        "another login is not written over"
    );
    w.put(own);

    let three = w.open(With::default()).await;
    let mut endless = w.item();
    endless["accessToken"] = "ACCESS8".into();
    endless["expiresAt"] = Value::Null;
    w.put(endless);
    let before = w.token_requests().len();
    assert!(renew(three.login()).await);
    assert_eq!(w.token_requests().len(), before);
    assert_eq!(header(three.login()).await, "Bearer ACCESS8");
}

#[tokio::test]
async fn a_token_answer_without_a_long_token_keeps_the_old_one() {
    let w = World::new().await;
    w.first().await;
    let long = w.item()["refreshToken"].clone();
    *w.fetch.instead.lock().unwrap() = Some(Instead::Answer(
        200,
        "{\"access_token\":\"ACCESS2\",\"token_type\":\"Bearer\"}".to_owned(),
    ));
    let opened = w.open(With::default()).await;
    assert!(renew(opened.login()).await);
    assert_eq!(header(opened.login()).await, "Bearer ACCESS2");
    assert_eq!(w.item()["refreshToken"], long);
    assert_eq!(w.item()["expiresAt"], Value::Null);
}

#[tokio::test]
async fn hidden_holds_every_token_the_login_held_as_it_is_and_in_its_json_forms() {
    let forms = |token: &str| {
        let mut all = vec![token.to_owned()];
        for form in ksp_base::shared::json_body_forms(&[token]) {
            if !all.contains(&form) {
                all.push(form);
            }
        }
        all
    };
    let w = World::new().await;
    let opened = w.first().await;
    let hidden = opened.login().hidden();
    let issued = w.issued();
    let expected: Vec<String> = [&issued[0], &issued[1]].into_iter().flat_map(|t| forms(t)).collect();
    assert_eq!(*hidden.read().unwrap(), expected);
    assert!(renew(opened.login()).await);
    for token in w.issued() {
        assert!(hidden.read().unwrap().contains(&token), "the same list");
    }
    let all = hidden.read().unwrap().clone();
    let once: std::collections::BTreeSet<&String> = all.iter().collect();
    assert_eq!(once.len(), all.len(), "each form once");
    let v = World::new().await;
    v.remember(json!({ "accessToken": "ACC/ESS<1>", "refreshToken": "REF\"RESH" }));
    let odd = v.open(With::default()).await;
    let hidden = odd.login().hidden();
    for form in forms("ACC/ESS<1>").into_iter().chain(forms("REF\"RESH")) {
        assert!(hidden.read().unwrap().contains(&form), "{form}");
    }
}

#[tokio::test]
async fn no_renewal_after_a_stop_or_once_the_entry_is_closed() {
    let w = World::new().await;
    w.first().await;
    let (stopper, stop) = watch::channel(false);
    let opened = w
        .open(With {
            stop: Some(stop),
            ..With::default()
        })
        .await;
    stopper.send_replace(true);
    let events = w.events.len();
    let sent = header(opened.login()).await;
    assert!(!renew_with(opened.login(), &sent).await);
    assert!(!opened.login().ended());
    assert_eq!(w.events.len(), events, "no request and no call of the store");

    for close in [false, true] {
        let due = World::new().await;
        due.remember(json!({ "expiresAt": iso(1000) }));
        // The clock of the open is 10 minutes behind, so that the login is not due at the open; then it is due.
        let clock = Arc::new(AtomicI64::new(-600_000));
        let (stopper, stop) = watch::channel(false);
        let opened = due
            .open(With {
                clock: Some(clock.clone()),
                stop: Some(stop),
                ..With::default()
            })
            .await;
        assert!(due.token_requests().is_empty());
        clock.store(0, Ordering::SeqCst);
        if close {
            opened.login().close();
        } else {
            stopper.send_replace(true);
        }
        let events = due.events.len();
        assert_eq!(header(opened.login()).await, "Bearer ACCESS1");
        assert!(!renew_with(opened.login(), "Bearer ACCESS1").await);
        assert!(!opened.login().ended());
        assert_eq!(due.events.len(), events);
    }
}

#[tokio::test]
async fn the_reasons_of_a_failed_login_are_wrapped_and_the_stopped_text_passes_through() {
    let w = World::new().await;
    let bare = McpServer::new(json!({})).await;
    let none = w
        .open(With {
            url: Some(bare.url.clone()),
            ..With::default()
        })
        .await;
    assert_eq!(
        none.error(),
        "the browser login failed: the server names no resource metadata"
    );
    let refused = World::with(json!({ "registerStatus": 400 })).await;
    assert_eq!(
        refused.open(With::default()).await.error(),
        "the browser login failed: the registration was refused (HTTP 400)"
    );
    let closed = McpServer::new(json!({})).await;
    let url = closed.url.clone();
    closed.server.stop().await;
    let unreached = w
        .open(With {
            url: Some(url),
            ..With::default()
        })
        .await;
    assert_eq!(
        unreached.got.err().unwrap(),
        (
            "the browser login failed: a server of the login could not be reached".to_owned(),
            Some("the connection was refused")
        )
    );
    let (stopper, stop) = watch::channel(true);
    assert_eq!(
        w.open(With {
            stop: Some(stop.clone()),
            ..With::default()
        })
        .await
        .error(),
        STOPPED
    );
    stopper.send_replace(false);
    let opener: Hook = Arc::new(move |_| {
        stopper.send_replace(true);
    });
    assert_eq!(
        w.open(With {
            stop: Some(stop),
            opener: Some(opener),
            ..With::default()
        })
        .await
        .error(),
        STOPPED
    );
}

#[tokio::test]
async fn renewal_error_is_the_reason_of_the_last_failure_and_none_after_one_that_works() {
    for (reason, instead) in [
        ("a server of the login could not be reached", Instead::Broken),
        (
            "a server of the login answered with a redirect, which is not followed",
            Instead::Answer(302, String::new()),
        ),
        (
            "the token address answered HTTP 503",
            Instead::Answer(503, "{\"error\":\"server_error\"}".to_owned()),
        ),
        (
            "the token address answered HTTP 400",
            Instead::Answer(400, "{\"error\":\"invalid_request\"}".to_owned()),
        ),
        (
            "a server of the login gave an answer that cannot be used",
            Instead::Answer(200, "{\"token_type\":\"Bearer\"}".to_owned()),
        ),
    ] {
        let w = World::new().await;
        w.first().await;
        *w.fetch.instead.lock().unwrap() = Some(instead);
        let opened = w.open(With::default()).await;
        let sent = header(opened.login()).await;
        assert_eq!(opened.login().renewal_error(), None);
        assert!(!renew_with(opened.login(), &sent).await, "{reason}");
        assert_eq!(opened.login().renewal_error().as_deref(), Some(reason));
        assert!(!opened.login().ended());
        *w.fetch.instead.lock().unwrap() = None;
        assert!(renew_with(opened.login(), &sent).await);
        assert_eq!(opened.login().renewal_error(), None);
    }
}

#[tokio::test]
async fn a_refusal_leaves_the_renewal_error_as_it_was() {
    let w = World::new().await;
    w.first().await;
    let opened = w.open(With::default()).await;
    let login = opened.login();
    w.auth.set("tokenStatus", 503.into());
    assert!(!renew(login).await);
    w.auth.set("tokenStatus", Value::Null);
    w.auth.set("refuse", true.into());
    assert!(!renew(login).await);
    assert!(login.ended());
    assert_eq!(
        login.renewal_error().as_deref(),
        Some("the token address answered HTTP 503")
    );
}

#[tokio::test]
async fn held_is_asked_before_the_long_token_is_sent() {
    // The lock of another process is put at its place by the read under the lock, just before the token request.
    for case in ["newer", "damaged", "wrong", "gone", "other", "own"] {
        let w = World::new().await;
        let first = w.first().await;
        let store = w.store();
        let opened = w
            .open(With {
                store: Some(store.clone()),
                ..With::default()
            })
            .await;
        match case {
            "newer" => {
                assert!(renew(first.login()).await);
                let mut due = w.item();
                due["expiresAt"] = iso(1000).into();
                w.put(due);
            }
            "damaged" => *store.later.lock().unwrap() = Some(Later::Read(store_error(DAMAGED, true))),
            "wrong" => *store.later.lock().unwrap() = Some(Later::Read(value(json!({ "version": 2 })))),
            "gone" => w.gone(),
            "other" => {
                let mut other = w.item();
                other["issuer"] = "http://127.0.0.1:9".into();
                w.put(other);
            }
            _ => {}
        }
        let lock = w.lock();
        let other = format!("{} another\n", std::process::id());
        let (path, text) = (lock.clone(), other.clone());
        *store.on_read.lock().unwrap() = Some(Box::new(move || std::fs::write(path, text).unwrap()));
        let count = w.token_requests().len();
        let sent = header(opened.login()).await;
        assert!(!renew_with(opened.login(), &sent).await, "{case}");
        assert!(!opened.login().ended());
        assert_eq!(opened.login().renewal_error().as_deref(), Some(LOCK_NOT_TAKEN));
        assert_eq!(w.token_requests().len(), count, "no token request: {case}");
        assert_eq!(
            std::fs::read_to_string(&lock).unwrap(),
            other,
            "the lock of another is left"
        );
        assert_eq!(store.lock_of(), lock);
    }
}

#[tokio::test]
async fn the_folder_of_the_store_gone_the_login_is_renewed_in_memory_with_its_own_token() {
    let w = World::new().await;
    w.first().await;
    let opened = w.open(With::default()).await;
    let own = w.item()["refreshToken"].as_str().unwrap().to_owned();
    std::fs::remove_dir_all(&w.folder.0).unwrap();
    let count = w.token_requests().len();
    let sent = header(opened.login()).await;
    assert!(renew_with(opened.login(), &sent).await);
    assert_eq!(w.token_requests().len(), count + 1);
    assert_eq!(w.sent().last().unwrap(), &own);
    assert_eq!(opened.login().renewal_error(), None);
    assert_ne!(header(opened.login()).await, sent);
    assert!(!std::path::Path::new(&w.folder.0).exists(), "no folder is made");
    let paths = w.events.count("itemPath ");
    assert!(renew(opened.login()).await);
    assert_eq!(w.events.count("itemPath "), paths);
    assert!(opened.store.writes().is_empty());
}

/// A remembered login whose entry is closed while its renewal's token request is out; `change` changes the store
/// before the request goes on. Gives the login, the header before, the item before, what renew gave and the writes.
async fn closed_while_out(
    w: &World,
    instead: Option<Instead>,
    change: impl FnOnce(&Memory, Value),
) -> (Opened, String, Value, bool, usize) {
    w.first().await;
    let hold = Arc::new(Semaphore::new(0));
    let store = w.store();
    let opened = w
        .open(With {
            store: Some(store.clone()),
            ..With::default()
        })
        .await;
    let before = w.item();
    let sent = header(opened.login()).await;
    *w.fetch.hold.lock().unwrap() = Some(hold.clone());
    *w.fetch.instead.lock().unwrap() = instead;
    let login = opened.login().clone();
    let (renewed, writes) = tokio::join!(renew_with(&login, &sent), async {
        wait_until("the token request", || w.fetch.out.load(Ordering::SeqCst)).await;
        login.close();
        let writes = store.writes().len();
        change(&store, before.clone());
        hold.add_permits(1);
        writes
    });
    let writes = store.writes().len() - writes;
    (opened, sent, before, renewed, writes)
}

async fn nothing_taken(w: &World, opened: &Opened, sent: &str, renewed: bool) {
    assert!(!renewed);
    assert_eq!(header(opened.login()).await, sent);
    assert!(!opened.login().ended());
    assert_eq!(opened.login().renewal_error(), None);
    assert!(opened.said().is_empty(), "{:?}", opened.said());
    assert!(no_locks(w));
}

#[tokio::test]
async fn a_closed_renewal_writes_the_new_tokens_over_the_long_token_it_sent_and_takes_none() {
    let w = World::new().await;
    let (opened, sent, before, renewed, writes) = closed_while_out(&w, None, |_, _| {}).await;
    nothing_taken(&w, &opened, &sent, renewed).await;
    let item = w.item();
    assert_eq!(writes, 1);
    assert!(item["refreshToken"] != before["refreshToken"] && item["accessToken"] != before["accessToken"]);
    let mut same = item.clone();
    for key in ["accessToken", "refreshToken", "expiresAt"] {
        same[key] = before[key].clone();
    }
    assert_eq!(same, before);
    let hidden = opened.login().hidden();
    assert!(
        !hidden
            .read()
            .unwrap()
            .iter()
            .any(|t| item["refreshToken"] == t.as_str()),
        "it took nothing"
    );

    // Without a new long token: the new short one with the long one it sent. A new short token in the store with the
    // same long token is written over.
    for change in [false, true] {
        let w = World::new().await;
        let answer = Instead::Answer(
            200,
            "{\"access_token\":\"ACCESS7\",\"token_type\":\"Bearer\",\"expires_in\":3600}".to_owned(),
        );
        let items = w.items.clone();
        let (opened, sent, before, renewed, writes) = closed_while_out(&w, Some(answer), move |_, mut before| {
            if change {
                before["accessToken"] = "ACCESS9".into();
                items.lock().unwrap().insert(KEY.to_owned(), before);
            }
        })
        .await;
        nothing_taken(&w, &opened, &sent, renewed).await;
        assert_eq!(writes, 1);
        assert_eq!(w.item()["accessToken"], "ACCESS7");
        assert_eq!(w.item()["refreshToken"], before["refreshToken"]);
    }
}

#[tokio::test]
async fn a_closed_renewal_writes_nothing_over_other_tokens_or_without_new_ones() {
    let w = World::new().await;
    let items = w.items.clone();
    let (opened, sent, before, renewed, writes) = closed_while_out(&w, None, move |_, mut before| {
        before["refreshToken"] = "REFRESH9".into();
        items.lock().unwrap().insert(KEY.to_owned(), before);
    })
    .await;
    nothing_taken(&w, &opened, &sent, renewed).await;
    assert_eq!(writes, 0);
    assert_eq!(w.item()["refreshToken"], "REFRESH9");
    assert_eq!(w.item()["accessToken"], before["accessToken"]);

    let w = World::new().await;
    let items = w.items.clone();
    let (opened, sent, _, renewed, writes) = closed_while_out(&w, None, move |_, _| {
        items.lock().unwrap().remove(KEY);
    })
    .await;
    nothing_taken(&w, &opened, &sent, renewed).await;
    assert_eq!((writes, w.item()), (0, Value::Null));

    for read in [store_error(DAMAGED, true), store_error(T10, false)] {
        let w = World::new().await;
        let (opened, sent, before, renewed, writes) =
            closed_while_out(&w, None, move |store, _| store.set_read(read)).await;
        nothing_taken(&w, &opened, &sent, renewed).await;
        assert_eq!((writes, w.item()), (0, before));
    }
    for instead in [
        Instead::Answer(400, "{\"error\":\"invalid_grant\"}".to_owned()),
        Instead::Answer(503, "{\"error\":\"server_error\"}".to_owned()),
        Instead::Answer(200, "{\"token_type\":\"Bearer\"}".to_owned()),
        Instead::Broken,
    ] {
        let w = World::new().await;
        let (opened, sent, before, renewed, writes) = closed_while_out(&w, Some(instead), |_, _| {}).await;
        nothing_taken(&w, &opened, &sent, renewed).await;
        assert_eq!((writes, w.item()), (0, before));
    }
    let w = World::new().await;
    let (opened, sent, before, renewed, _) = closed_while_out(&w, None, |store, _| {
        store.fail_writes(Some("the store cannot be written"))
    })
    .await;
    nothing_taken(&w, &opened, &sent, renewed).await;
    assert_eq!(w.item(), before);
}

#[tokio::test]
async fn a_closed_renewal_of_a_login_that_is_not_remembered_reads_and_writes_nothing() {
    let w = World::new().await;
    let store = w.store();
    let opened = w
        .open(With {
            store: Some(store.clone()),
            ..With::default()
        })
        .await;
    let hold = Arc::new(Semaphore::new(0));
    *w.fetch.hold.lock().unwrap() = Some(hold.clone());
    let sent = header(opened.login()).await;
    let login = opened.login();
    let (renewed, reads) = tokio::join!(renew_with(login, &sent), async {
        wait_until("the token request", || w.fetch.out.load(Ordering::SeqCst)).await;
        login.close();
        let reads = store.reads.load(Ordering::SeqCst);
        hold.add_permits(1);
        reads
    });
    assert!(!renewed);
    assert_eq!(store.reads.load(Ordering::SeqCst), reads);
    assert!(store.writes().is_empty());
    assert_eq!(header(login).await, sent);
    assert_eq!(w.item(), Value::Null);
}

#[tokio::test]
async fn a_renewal_asked_during_a_slow_remember_waits_for_it() {
    let w = World::new().await;
    let store = w.store();
    let gate = Arc::new(Semaphore::new(0));
    *store.gate.lock().unwrap() = Some(gate.clone());
    let opened = w
        .open(With {
            store: Some(store.clone()),
            ..With::default()
        })
        .await;
    let login = opened.login();
    let sent = header(login).await;
    let ((), renewed, ()) = tokio::join!(biased; login.remember(), renew_with(login, &sent), async {
        wait_until("the write", || store.writing.load(Ordering::SeqCst)).await;
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(w.refreshes().is_empty(), "no renewal while remember writes");
        gate.add_permits(2);
    });
    assert!(renewed);
    assert_eq!(store.writes().len(), 2, "remembered first, then renewed under the lock");
}

/// The store holds what was last written well; a write that failed never sends the login back to it.
#[tokio::test]
async fn a_good_write_then_a_failed_one_never_sends_the_login_back() {
    for first in ["renewal", "remember"] {
        let w = World::new().await;
        if first == "renewal" {
            w.first().await;
        }
        let store = w.store();
        let opened = w
            .open(With {
                store: Some(store.clone()),
                ..With::default()
            })
            .await;
        let login = opened.login();
        if first == "renewal" {
            assert!(renew(login).await);
        } else {
            login.remember().await;
        }
        store.fail_writes(Some(T10));
        for _ in 0..2 {
            assert!(renew(login).await, "{first}");
        }
        let issued = w.issued();
        assert_eq!(
            token_of(&header(login).await),
            issued[issued.len() - 2],
            "the newest, not an older one: {first}"
        );
        assert!(!login.ended());
        assert_eq!(w.sent().len(), if first == "renewal" { 3 } else { 2 });
        assert_eq!(
            w.sent().last().unwrap(),
            &issued[issued.len() - 3],
            "its own long token"
        );
    }
}

const EDGE_KEY: &str = "edge-key-9f3c2a7b";

fn with_secret() -> With {
    With {
        secrets: vec![EDGE_KEY.to_owned()],
        ..With::default()
    }
}

#[tokio::test]
async fn a_token_that_holds_a_secret_header_is_not_used_at_a_login_nor_at_a_renewal() {
    let w = World::new().await;
    w.auth.set("token", json!({ "access_token": EDGE_KEY }));
    let refused = w.open(with_secret()).await;
    assert!(
        refused.error().starts_with("the browser login failed: "),
        "{}",
        refused.error()
    );

    let w = World::new().await;
    w.remember(json!({ "expiresAt": iso(600_000) }));
    let opened = w.open(with_secret()).await;
    w.auth.set("token", json!({ "access_token": EDGE_KEY }));
    *w.fetch.instead.lock().unwrap() = Some(Instead::Answer(
        200,
        json!({ "access_token": EDGE_KEY, "token_type": "Bearer" }).to_string(),
    ));
    assert!(!renew(opened.login()).await);
    assert_eq!(header(opened.login()).await, "Bearer ACCESS1");
    assert!(opened.store.writes().is_empty());
}

#[tokio::test]
async fn an_address_that_holds_a_secret_header_ends_the_discovery() {
    let w = World::with(json!({ "path": format!("/{EDGE_KEY}") })).await;
    let refused = w.open(with_secret()).await;
    assert!(
        refused.error().ends_with("holds the value of a secret header"),
        "{}",
        refused.error()
    );
}

#[tokio::test]
async fn the_tokens_of_a_login_of_another_process_that_is_renewed_are_hidden() {
    let w = World::new().await;
    let opened = w.first().await;
    // Another process wrote a login that is about to end: it is renewed with its long token.
    w.put({
        let mut item = w.item();
        item["accessToken"] = "ACCESS-OTHER".into();
        item["expiresAt"] = iso(1000).into();
        item
    });
    *w.fetch.instead.lock().unwrap() = Some(Instead::Answer(
        200,
        json!({ "access_token": "ACCESS-NEXT", "token_type": "Bearer" }).to_string(),
    ));
    assert!(renew(opened.login()).await);
    let hidden = opened.login().hidden().read().unwrap().clone();
    assert!(hidden.iter().any(|one| one == "ACCESS-OTHER"), "{hidden:?}");
}

#[tokio::test]
async fn a_token_that_ends_in_exactly_the_margin_is_not_renewed_yet() {
    let end = now_ms() + 600_000;
    for (before, renewals) in [(60_000, 0), (59_999, 1)] {
        let w = World::new().await;
        w.remember(json!({ "expiresAt": ksp_base::time::iso_string(end) }));
        w.open(With {
            at: Some(end - before),
            ..With::default()
        })
        .await;
        assert_eq!(w.refreshes().len(), renewals, "{before}");
    }
}

#[tokio::test]
async fn a_403_of_the_token_address_does_not_end_the_login() {
    let w = World::new().await;
    let opened = w.first().await;
    *w.fetch.instead.lock().unwrap() = Some(Instead::Answer(403, json!({ "error": "invalid_grant" }).to_string()));
    assert!(!renew(opened.login()).await);
    assert!(!opened.login().ended());
    assert_eq!(
        opened.login().renewal_error().as_deref(),
        Some("the token address answered HTTP 403")
    );
}

#[tokio::test]
async fn a_newer_login_taken_from_the_store_is_the_stored_one_from_then_on() {
    let w = World::new().await;
    let opened = w.first().await;
    w.put({
        let mut item = w.item();
        item["accessToken"] = "ACCESS-OTHER".into();
        item
    });
    assert!(renew(opened.login()).await);
    assert_eq!(header(opened.login()).await, "Bearer ACCESS-OTHER");
    // The next renewal cannot be written: the store keeps the login taken above, which is still this login's own.
    opened.store.fail_writes(Some("full"));
    *w.fetch.instead.lock().unwrap() = Some(Instead::Answer(
        200,
        json!({ "access_token": "ACCESS-3", "token_type": "Bearer" }).to_string(),
    ));
    assert!(renew(opened.login()).await);
    *w.fetch.instead.lock().unwrap() = Some(Instead::Answer(
        200,
        json!({ "access_token": "ACCESS-4", "token_type": "Bearer" }).to_string(),
    ));
    assert!(renew(opened.login()).await);
    assert_eq!(header(opened.login()).await, "Bearer ACCESS-4");
}

#[tokio::test]
async fn a_stop_ends_the_wait_for_the_lock() {
    let w = World::new().await;
    w.first().await;
    let (stopper, stop) = watch::channel(false);
    let opened = w
        .open(With {
            stop: Some(stop),
            ..With::default()
        })
        .await;
    std::fs::write(w.lock(), lock_text(std::process::id())).unwrap();
    let started = std::time::Instant::now();
    let (done, ()) = tokio::join!(renew(opened.login()), async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        stopper.send_replace(true);
    });
    assert!(!done);
    assert!(started.elapsed() < Duration::from_secs(3), "{:?}", started.elapsed());
}

#[tokio::test]
async fn a_login_without_a_long_token_is_not_renewed_by_its_header() {
    let w = World::new().await;
    w.remember(json!({ "refreshToken": null, "expiresAt": iso(600_000) }));
    let clock = Arc::new(AtomicI64::new(0));
    let opened = w
        .open(With {
            clock: Some(clock.clone()),
            ..With::default()
        })
        .await;
    clock.store(590_000, Ordering::SeqCst);
    assert_eq!(header(opened.login()).await, "Bearer ACCESS1");
    assert!(!opened.login().ended());
}

#[tokio::test]
async fn the_answer_of_a_closed_renewal_that_holds_a_secret_header_is_not_written() {
    let w = World::new().await;
    w.remember(json!({ "expiresAt": iso(600_000) }));
    let opened = w.open(with_secret()).await;
    let gate = Arc::new(Semaphore::new(0));
    *w.fetch.hold.lock().unwrap() = Some(gate.clone());
    *w.fetch.instead.lock().unwrap() = Some(Instead::Answer(
        200,
        json!({ "access_token": EDGE_KEY, "token_type": "Bearer" }).to_string(),
    ));
    let (done, ()) = tokio::join!(renew(opened.login()), async {
        wait_until("the renewal on its way", || w.fetch.out.load(Ordering::SeqCst)).await;
        opened.login().close();
        gate.add_permits(1);
    });
    assert!(!done);
    assert!(opened.store.writes().is_empty(), "{:?}", opened.store.writes());
}
