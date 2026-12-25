//! The cases of test/browser-login.test.js: steps 3 to 7 of the browser login against the stand-in of an authorization
//! server, all on loopback. The browser is played by the test: no test starts a program that opens one.

mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

mod common {
    pub mod auth;
    pub mod http;
    pub mod ports;
}

use common::auth::AuthServer;
use common::http::Loopback;
use ksp_base::answers;
use ksp_base::http::{Fetch, FetchError, FetchRequest, Reply};
use ksp_base::opening_line::Exclusive;
use ksp_base::traits::{Boxed, Hook, OwnerTerminal, ShowAddress, Stop, Turn, Typed, stopped};
use ksp_base::{Env, js};
use ksp_mcpkind::browser_login::{
    AnswerWait, HEADERS_LIMIT, Listener, LoggedIn, Login, LoginTarget, WAIT_MS, authorize_address, browser_login,
    challenge_of, listen_for_answer, listen_for_answer_within, new_state, open_browser, pkce_pair, read_tokens,
};
use ksp_mcpkind::discover::{Found, MAX_SCOPES};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{Notify, watch};

const NO_ANSWER: &str = "no answer from the browser within 5 minutes";
const OTHER_ISSUER: &str = "the answer of the browser names another issuer";
const UNUSABLE: &str = "a server of the login gave an answer that cannot be used";
const NOT_THE_ANSWER: &str = "that address is not the answer of this login";
const STOPPED: &str = "the start of the MCP server was stopped";
const DONE_PAGE: &str = "ksproxy: the browser's part of the login is done; you can close this tab.";
const FAILED_PAGE: &str = "ksproxy: the login did not succeed; see the terminal.";
const WRONG_PAGE: &str = "ksproxy: this is not the answer this login waits for.";
const PROMPT: &str = "or paste here the address the browser ended on (hidden): ";
const SAY_OPEN: &str = "open this address in a browser to log in:";
const SAY_WAIT: &str = "waiting for the login in the browser";

/// The fake terminal: every say, note and question in one list, in order. A question waits until an answer is typed or
/// its stop says true.
#[derive(Default)]
struct Terminal {
    cannot_ask: bool,
    events: Arc<Mutex<Vec<String>>>,
    queue: Mutex<VecDeque<Typed>>,
    typed: Notify,
    asked: AtomicUsize,
    stopped_asks: AtomicUsize,
    entered: AtomicUsize,
    left: AtomicUsize,
    turn: tokio::sync::Mutex<()>,
}

impl Terminal {
    fn events(&self) -> Vec<String> {
        self.events.lock().unwrap().clone()
    }

    fn push(&self, event: String) {
        self.events.lock().unwrap().push(event);
    }

    fn type_in(&self, answer: Typed) {
        self.queue.lock().unwrap().push_back(answer);
        self.typed.notify_waiters();
    }

    fn notes(&self) -> Vec<String> {
        let events = self.events();
        events
            .iter()
            .filter_map(|e| e.strip_prefix("note ").map(str::to_owned))
            .collect()
    }

    async fn asks(&self, n: usize) {
        wait_until("the question", || self.asked.load(Ordering::SeqCst) >= n).await;
    }
}

impl Exclusive for Terminal {
    fn run<'a>(&'a self, work: Box<dyn FnOnce(bool) + Send + 'a>) -> Boxed<'a, ()> {
        Box::pin(async move { work(false) })
    }
}

struct Held<'a> {
    terminal: &'a Terminal,
    _turn: tokio::sync::MutexGuard<'a, ()>,
}

impl Drop for Held<'_> {
    fn drop(&mut self) {
        self.terminal.left.fetch_add(1, Ordering::SeqCst);
    }
}

impl Turn for Held<'_> {
    fn ask<'a>(&'a mut self, prompt: &'a str, stop: Option<Stop>) -> Boxed<'a, Typed> {
        Box::pin(async move {
            let terminal = self.terminal;
            terminal.push(format!("ask {prompt}"));
            terminal.asked.fetch_add(1, Ordering::SeqCst);
            loop {
                let typed = terminal.typed.notified();
                tokio::pin!(typed);
                typed.as_mut().enable();
                if stop.as_ref().is_some_and(|stop| *stop.borrow()) {
                    terminal.stopped_asks.fetch_add(1, Ordering::SeqCst);
                    return Typed::Cancelled;
                }
                if let Some(answer) = terminal.queue.lock().unwrap().pop_front() {
                    return answer;
                }
                match &stop {
                    Some(stop) => tokio::select! { () = typed => {}, () = stopped(stop.clone()) => {} },
                    None => typed.await,
                }
            }
        })
    }

    fn note(&mut self, text: &str) {
        self.terminal.push(format!("note {text}"));
    }

    fn ended(&self) -> bool {
        false
    }
}

impl OwnerTerminal for Terminal {
    fn can_ask(&self) -> bool {
        !self.cannot_ask
    }

    fn exclusive(&self, _: bool) -> Boxed<'_, Box<dyn Turn + '_>> {
        Box::pin(async {
            let turn = self.turn.lock().await;
            self.entered.fetch_add(1, Ordering::SeqCst);
            Box::new(Held {
                terminal: self,
                _turn: turn,
            }) as Box<dyn Turn + '_>
        })
    }

    fn note(&self, text: &str) {
        self.push(format!("note outside a turn {text}"));
    }

    fn ctrl_c_cancels<'a>(
        &'a self,
        _: Option<Stop>,
        _: Option<Arc<dyn Fn() + Send + Sync>>,
        work: Boxed<'a, ()>,
    ) -> Boxed<'a, ()> {
        work
    }

    fn stop(&self) {}

    fn stopped(&self) -> bool {
        false
    }
}

async fn wait_until(what: &str, mut check: impl FnMut() -> bool) {
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(std::time::Instant::now() < deadline, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// A GET or POST without following: status, location and body.
async fn request(method: &str, url: &str) -> (u16, Option<String>, String) {
    let asked = tokio::time::timeout(Duration::from_secs(20), unbounded(method, url));
    asked.await.unwrap_or_else(|_| panic!("no answer to {method} {url}"))
}

async fn unbounded(method: &str, url: &str) -> (u16, Option<String>, String) {
    let fetch = Loopback::default();
    let request = FetchRequest {
        method,
        url,
        headers: &[],
        body: None,
    };
    let mut reply = fetch.fetch(request).await.expect("an answer");
    let mut body = Vec::new();
    while let Some(chunk) = reply.body.next().await.expect("the body") {
        body.extend(chunk);
    }
    (reply.status, reply.header("location"), String::from_utf8(body).unwrap())
}

async fn get(url: &str) -> (u16, String) {
    let (status, _, body) = request("GET", url).await;
    (status, body)
}

/// What the browser does at the authorization address, without going on to the callback: the address it is sent to.
async fn authorize_only(address: &str) -> String {
    request("GET", address).await.1.expect("a redirect")
}

/// The value of a parameter of the query of an address.
fn param(address: &str, name: &str) -> Option<String> {
    let url = js::url::parse(address).expect("an address");
    let search = url.search();
    let pairs = search
        .trim_start_matches('?')
        .split('&')
        .filter_map(|p| p.split_once('='));
    let decode = |v: &str| {
        let v = v.replace('+', " ");
        let mut out = Vec::new();
        let mut bytes = v.bytes();
        while let Some(b) = bytes.next() {
            if b == b'%' {
                let hex: String = [bytes.next(), bytes.next()]
                    .into_iter()
                    .flatten()
                    .map(char::from)
                    .collect();
                out.push(u8::from_str_radix(&hex, 16).unwrap());
            } else {
                out.push(b);
            }
        }
        String::from_utf8(out).unwrap()
    };
    pairs.into_iter().find(|(n, _)| *n == name).map(|(_, v)| decode(v))
}

/// The address with one parameter set to another value, or taken away.
fn with_param(address: &str, name: &str, value: Option<&str>) -> String {
    let (head, query) = address.split_once('?').expect("a query");
    let mut pairs: Vec<String> = query
        .split('&')
        .filter(|pair| pair.split_once('=').is_none_or(|(n, _)| n != name))
        .map(str::to_owned)
        .collect();
    if let Some(value) = value {
        let escaped: String = value
            .bytes()
            .map(|b| {
                if b.is_ascii_alphanumeric() {
                    char::from(b).to_string()
                } else {
                    format!("%{b:02X}")
                }
            })
            .collect();
        pairs.push(format!("{name}={escaped}"));
    }
    format!("{head}?{}", pairs.join("&"))
}

fn port_of(address: &str) -> u16 {
    let redirect = param(address, "redirect_uri").expect("a redirect");
    js::url::parse(&redirect).unwrap().port().parse().unwrap()
}

/// A port for a login of these tests. The system never gives it by itself, so that no other test takes it between the
/// end of a login and the look whether the port is free.
fn free_port() -> u16 {
    common::ports::free_port(9_000)
}

/// Looks while no program is starting: one that another test forks holds every socket of this process until its exec,
/// and may let go of them a moment after the start returned. The wait lets no task of the test run, so a listener that
/// the login did not close stays.
fn port_free(port: u16) -> bool {
    (0..100).any(|_| {
        let free = !ksp_base::started::port_is_held(port);
        if !free {
            std::thread::sleep(Duration::from_millis(5));
        }
        free
    })
}

fn state_env() -> (Env, StateDir) {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let name = format!(
        "ksp-browser-{}-{}",
        tmp_names::tag(),
        NEXT.fetch_add(1, Ordering::SeqCst)
    );
    let path = std::env::temp_dir().join(name);
    std::fs::create_dir_all(&path).unwrap();
    let folder = std::fs::canonicalize(path).unwrap().to_string_lossy().into_owned();
    (
        Env::from([("KSPROXY_STATE_DIR".to_owned(), folder.clone())]),
        StateDir(folder),
    )
}

struct StateDir(String);

impl Drop for StateDir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

fn found(auth: &AuthServer) -> Found {
    Found {
        resource: "http://127.0.0.1:9/mcp".to_owned(),
        issuer: auth.issuer.clone(),
        authorization: format!("{}/authorize", auth.base),
        token: format!("{}/token", auth.base),
        registration: Some(format!("{}/register", auth.base)),
        revocation: Some(format!("{}/revoke", auth.base)),
        iss_in_answer: true,
        asked_scopes: None,
        listed_scopes: None,
        server_scopes: None,
    }
}

async fn auth(options: Value) -> (AuthServer, Found) {
    let server = AuthServer::new(options).await;
    let found = found(&server);
    (server, found)
}

/// What an opener of the test does with the address: nothing but keep it, or play the user.
#[derive(Clone, Default)]
struct Browser {
    opened: Arc<Mutex<Vec<String>>>,
    /// The status and the page of each answer the callback gave to the played user.
    pages: Arc<Mutex<Vec<(u16, String)>>>,
}

impl Browser {
    /// Keeps the address.
    fn keeper(&self) -> Hook {
        let opened = self.opened.clone();
        Arc::new(move |address: &str| opened.lock().unwrap().push(address.to_owned()))
    }

    /// Follows the redirect to the callback, the address changed on the way by `change`.
    fn player(&self, change: fn(&str) -> String) -> Hook {
        let (opened, pages) = (self.opened.clone(), self.pages.clone());
        Arc::new(move |address: &str| {
            let (address, pages) = (address.to_owned(), pages.clone());
            opened.lock().unwrap().push(address.clone());
            tokio::spawn(async move {
                let back = change(&authorize_only(&address).await);
                let page = get(&back).await;
                pages.lock().unwrap().push(page);
            });
        })
    }

    async fn address(&self) -> String {
        wait_until("the opener", || !self.opened.lock().unwrap().is_empty()).await;
        self.opened.lock().unwrap()[0].clone()
    }

    async fn page(&self) -> (u16, String) {
        wait_until("the page", || !self.pages.lock().unwrap().is_empty()).await;
        self.pages.lock().unwrap()[0].clone()
    }
}

fn same(address: &str) -> String {
    address.to_owned()
}

/// One login and what it is given.
struct Run {
    env: Env,
    _folder: StateDir,
    terminal: Terminal,
    opener: Option<Hook>,
    show: Option<ShowAddress>,
    stop: watch::Sender<bool>,
    wait: Duration,
    label: &'static str,
    hidden: Vec<String>,
    port: Option<u16>,
    scopes: Option<Value>,
}

impl Run {
    fn new() -> Run {
        let (env, folder) = state_env();
        Run {
            env,
            _folder: folder,
            terminal: Terminal::default(),
            opener: None,
            show: None,
            stop: watch::channel(false).0,
            wait: WAIT_MS,
            label: "",
            hidden: Vec::new(),
            port: Some(free_port()),
            scopes: None,
        }
    }

    fn opener(opener: Hook) -> Run {
        Run {
            opener: Some(opener),
            ..Run::new()
        }
    }

    async fn login_with(&self, found: &Found, fetch: &dyn Fetch) -> Result<LoggedIn, String> {
        let events = self.terminal.events.clone();
        let say = move |text: &str| events.lock().unwrap().push(format!("say {text}"));
        let target = LoginTarget {
            callback_port: self.port,
            scopes: self.scopes.as_ref(),
        };
        let login = Login {
            env: &self.env,
            terminal: &self.terminal,
            label: self.label,
            open_browser: self.opener.as_ref(),
            show_address: self.show.as_ref(),
            fetch,
            stop: Some(self.stop.subscribe()),
            say: &say,
            wait: self.wait,
            hidden: &self.hidden,
        };
        let ended = tokio::time::timeout(Duration::from_secs(60), browser_login(&target, found, &login));
        ended.await.expect("the login did not end").map_err(|error| error.error)
    }

    async fn login(&self, found: &Found) -> Result<LoggedIn, String> {
        self.login_with(found, &Loopback::default()).await
    }

    fn turns(&self) -> (usize, usize) {
        let load = |n: &AtomicUsize| n.load(Ordering::SeqCst);
        (load(&self.terminal.entered), load(&self.terminal.left))
    }
}

fn error_of(result: Result<LoggedIn, String>) -> String {
    match result {
        Ok(_) => panic!("logged in"),
        Err(error) => error,
    }
}

fn tokens(result: Result<LoggedIn, String>) -> LoggedIn {
    result.unwrap_or_else(|error| panic!("{error}"))
}

fn form(auth: &AuthServer, path: &str) -> Vec<(String, String)> {
    let got = auth.server.got();
    let request = got
        .iter()
        .find(|r| r.path.split('?').next() == Some(path))
        .expect("a request");
    let text = if request.method == "GET" {
        request.path.split_once('?').unwrap().1
    } else {
        &request.body
    };
    let address = format!("http://form.invalid/?{text}");
    text.split('&')
        .filter_map(|p| p.split_once('='))
        .map(|(n, _)| (n.to_owned(), param(&address, n).unwrap()))
        .collect()
}

fn field(form: &[(String, String)], name: &str) -> String {
    form.iter()
        .find(|(n, _)| n == name)
        .map(|(_, v)| v.clone())
        .unwrap_or_default()
}

fn names(form: &[(String, String)]) -> Vec<&str> {
    let mut names: Vec<&str> = form.iter().map(|(n, _)| n.as_str()).collect();
    names.sort_unstable();
    names
}

fn count(auth: &AuthServer, path: &str) -> usize {
    auth.paths().iter().filter(|p| *p == path).count()
}

fn b64url_43(text: &str) -> bool {
    text.len() == 43
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

const LOGIN: &str = "kinds.mcp.browser-login";

#[test]
fn the_pure_functions_answer_as_node() {
    answers::check(
        LOGIN,
        "challengeOf",
        |a| Ok(challenge_of(a[0].as_str().unwrap()).into()),
    );
    answers::check(LOGIN, "authorizeAddress", |a| {
        let text = |key: &str| a[0][key].as_str().unwrap();
        let scopes: Vec<String> = a[0]["scopes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s.as_str().unwrap().to_owned())
            .collect();
        let request = ksp_mcpkind::browser_login::Authorize {
            authorization: text("authorization"),
            client_id: text("clientId"),
            redirect_uri: text("redirectUri"),
            challenge: text("challenge"),
            state: text("state"),
            resource: text("resource"),
            scopes: &scopes,
        };
        Ok(authorize_address(&request).map_or(Value::Null, Into::into))
    });
    answers::check(LOGIN, "openBrowser", |a| {
        Ok(open_browser(a[0].as_str().unwrap(), &Env::new(), ksp_base::paths::PLATFORM).into())
    });
}

#[test]
fn challenge_is_s256_and_the_pair_and_the_state_are_new_random_texts() {
    assert_eq!(
        challenge_of("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
        "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
    );
    let (a, b) = (pkce_pair().unwrap(), pkce_pair().unwrap());
    assert_ne!(a.verifier, b.verifier);
    for pair in [&a, &b] {
        assert!(b64url_43(&pair.verifier));
        assert_eq!(pair.challenge, challenge_of(&pair.verifier));
    }
    let (s, r) = (new_state().unwrap(), new_state().unwrap());
    assert!(s != r && b64url_43(&s) && b64url_43(&r));
    assert_eq!(WAIT_MS, Duration::from_secs(300));
}

#[tokio::test]
async fn pkce_with_s256_and_the_exact_redirect_address() {
    let (server, mut at) = auth(json!({ "scopes": ["user:read", "offline_access"] })).await;
    at.server_scopes = Some(vec!["user:read".to_owned(), "offline_access".to_owned()]);
    let browser = Browser::default();
    let mut run = Run::opener(browser.player(same));
    run.scopes = Some(json!(["user:read"]));
    let done = tokens(run.login(&at).await);
    assert_eq!(done.scopes, ["user:read", "offline_access"]);
    let query = form(&server, "/authorize");
    assert_eq!(
        names(&query),
        [
            "client_id",
            "code_challenge",
            "code_challenge_method",
            "redirect_uri",
            "resource",
            "response_type",
            "scope",
            "state"
        ]
    );
    let redirect = field(&query, "redirect_uri");
    assert!(
        redirect.starts_with("http://127.0.0.1:") && redirect.ends_with("/callback"),
        "{redirect}"
    );
    assert_eq!(field(&query, "response_type"), "code");
    assert_eq!(field(&query, "client_id"), done.client_id);
    assert_eq!(field(&query, "code_challenge_method"), "S256");
    assert!(b64url_43(&field(&query, "state")));
    assert_eq!(field(&query, "resource"), at.resource);
    assert_eq!(field(&query, "scope"), "user:read offline_access");
    let token = form(&server, "/token");
    assert_eq!(
        names(&token),
        [
            "client_id",
            "code",
            "code_verifier",
            "grant_type",
            "redirect_uri",
            "resource"
        ]
    );
    assert_eq!(field(&token, "grant_type"), "authorization_code");
    assert_eq!(field(&token, "redirect_uri"), redirect);
    assert_eq!(field(&token, "client_id"), done.client_id);
    assert_eq!(field(&token, "resource"), at.resource);
    assert_eq!(
        challenge_of(&field(&token, "code_verifier")),
        field(&query, "code_challenge")
    );
    assert!(b64url_43(&field(&token, "code_verifier")));
    let issued = server.given();
    assert_eq!(
        [
            done.tokens.access_token.clone(),
            done.tokens.refresh_token.clone().unwrap()
        ],
        [issued[0].clone(), issued[1].clone()]
    );
    assert_eq!(browser.page().await, (200, DONE_PAGE.to_owned()));
    let opened = browser.opened.lock().unwrap().clone();
    assert_eq!(opened.len(), 1);
    assert!(port_free(port_of(&opened[0])));
    let events: Vec<String> = run
        .terminal
        .events()
        .into_iter()
        .filter(|e| !e.starts_with("ask "))
        .collect();
    assert_eq!(
        events,
        [
            format!("say {SAY_OPEN}"),
            format!("note {}", opened[0]),
            format!("say {SAY_WAIT}"),
            "say logged in".to_owned()
        ]
    );
    assert_eq!(run.turns(), (1, 1));
    let shown = run.terminal.events().join("\n");
    for secret in [
        field(&token, "code"),
        field(&token, "code_verifier"),
        issued[0].clone(),
        issued[1].clone(),
    ] {
        assert!(!shown.contains(&secret));
    }
    let debug = format!("{:?} {:?}", done.tokens, done);
    assert!(!debug.contains(&issued[0]) && !debug.contains(&issued[1]), "{debug}");
}

#[tokio::test]
async fn the_scope_is_left_out_when_there_is_none_and_the_resource_is_as_written() {
    let (server, mut at) = auth(json!({ "iss": false })).await;
    at.resource = "https://mcp.example.com".to_owned();
    at.iss_in_answer = false;
    let run = Run::opener(Browser::default().player(same));
    assert!(tokens(run.login(&at).await).scopes.is_empty());
    assert!(!names(&form(&server, "/authorize")).contains(&"scope"));
    assert_eq!(
        field(&form(&server, "/authorize"), "resource"),
        "https://mcp.example.com"
    );
    assert_eq!(field(&form(&server, "/token"), "resource"), "https://mcp.example.com");
}

fn expected(state: &str) -> AnswerWait<'_> {
    AnswerWait {
        state,
        issuer: "http://127.0.0.1:1",
        iss_required: false,
        label: "",
        stop: None,
        wait: WAIT_MS,
        hidden: &[],
    }
}

#[tokio::test]
async fn the_listener_is_on_127_0_0_1_only_on_a_free_port_or_the_one_given() {
    let listener = listen_for_answer(0).await.unwrap();
    let redirect = listener.redirect_uri().to_owned();
    assert!(redirect.starts_with("http://127.0.0.1:") && redirect.ends_with("/callback"));
    let port: u16 = js::url::parse(&redirect).unwrap().port().parse().unwrap();
    assert!(
        tokio::net::TcpStream::connect(("127.0.0.2", port)).await.is_err(),
        "no other address"
    );
    assert!(!port_free(port));
    listener.close().await;

    let given = free_port();
    let listener = listen_for_answer(given).await.unwrap();
    assert!(!port_free(given));
    listener.close().await;
    assert!(port_free(given));

    let (server, at) = auth(json!({})).await;
    let fixed = free_port();
    let mut run = Run::opener(Browser::default().player(same));
    run.port = Some(fixed);
    tokens(run.login(&at).await);
    assert_eq!(
        field(&form(&server, "/authorize"), "redirect_uri"),
        format!("http://127.0.0.1:{fixed}/callback")
    );

    let blocker = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let taken = blocker.local_addr().unwrap().port();
    let text = format!("the port {taken} for the answer of the browser cannot be used");
    assert_eq!(listen_for_answer(taken).await.err().unwrap(), text);
    let mut run = Run::opener(Browser::default().player(same));
    run.port = Some(taken);
    let before = server.server.got().len();
    assert_eq!(error_of(run.login(&at).await), text);
    assert_eq!(
        server.server.got().len(),
        before,
        "no request after a port that cannot be used"
    );
    assert_eq!(run.turns(), (1, 1));
}

#[tokio::test]
async fn a_wrong_state_path_or_method_gets_400_and_the_wait_goes_on() {
    let (server, at) = auth(json!({})).await;
    let browser = Browser::default();
    let run = Run::opener(browser.keeper());
    let (done, ()) = tokio::join!(run.login(&at), async {
        let back = authorize_only(&browser.address().await).await;
        let wrong = |url: String| async move { assert_eq!(get(&url).await, (400, WRONG_PAGE.to_owned()), "{url}") };
        wrong(with_param(&back, "state", Some(&new_state().unwrap()))).await;
        wrong(with_param(&back, "state", None)).await;
        for path in [
            "/other",
            "/callback/x",
            "/",
            "//evil.example.com/callback",
            "/x/../other",
        ] {
            wrong(back.replacen("/callback", path, 1)).await;
        }
        assert_eq!(request("POST", &back).await.0, 400);
        wrong(with_param(&back, "code", None)).await;
        wrong(with_param(&back, "code", Some(""))).await;
        // Without its state, nothing else of an answer counts: not an error, not another issuer.
        wrong(with_param(
            &with_param(&back, "state", None),
            "error",
            Some("access_denied"),
        ))
        .await;
        let other = with_param(
            &with_param(&back, "state", Some("x")),
            "iss",
            Some("http://evil.example.com"),
        );
        wrong(other).await;
        assert_eq!(count(&server, "/token"), 0);
        assert_eq!(get(&back).await, (200, DONE_PAGE.to_owned()));
    });
    tokens(done);
    assert_eq!(
        run.terminal.stopped_asks.load(Ordering::SeqCst),
        1,
        "the question was ended through its stop"
    );
}

#[tokio::test]
async fn an_error_or_another_issuer_in_the_answer_ends_the_login() {
    let (server, at) = auth(json!({ "authorizeError": "access_denied" })).await;
    let browser = Browser::default();
    let run = Run::opener(browser.player(same));
    assert_eq!(
        error_of(run.login(&at).await),
        "the browser answered with the error access_denied"
    );
    assert!(port_free(port_of(&browser.address().await)));
    assert_eq!(count(&server, "/token"), 0);

    // Only [A-Za-z0-9_.-] of an error is shown, at most 64 characters.
    let browser = Browser::default();
    let run = Run::opener(browser.player(|back| {
        with_param(
            back,
            "error",
            Some(&format!("bad<script>\u{1b}[2Jx{}", "y".repeat(100))),
        )
    }));
    assert_eq!(
        error_of(run.login(&at).await),
        format!("the browser answered with the error badscript2Jx{}", "y".repeat(52))
    );
    assert_eq!(browser.page().await, (200, FAILED_PAGE.to_owned()));
    let odd: [fn(&str) -> String; 2] = [
        |back| with_param(back, "error", Some("<>")),
        |back| with_param(back, "error", Some("")),
    ];
    for change in odd {
        let browser = Browser::default();
        let run = Run::opener(browser.player(change));
        assert_eq!(error_of(run.login(&at).await), "the browser answered with an error");
        assert_eq!(browser.page().await, (200, FAILED_PAGE.to_owned()));
    }

    let (server, at) = auth(json!({})).await;
    let other: [fn(&str) -> String; 2] = [
        |back| with_param(back, "iss", Some("http://127.0.0.1:1/other")),
        |back| with_param(back, "iss", None),
    ];
    for change in other {
        let browser = Browser::default();
        let run = Run::opener(browser.player(change));
        assert_eq!(error_of(run.login(&at).await), OTHER_ISSUER);
        assert_eq!(browser.page().await, (200, FAILED_PAGE.to_owned()));
    }
    assert_eq!(count(&server, "/token"), 0);
    // Without iss in the answer and without the promise of the server to send it, the answer is taken.
    let unpromised = Found {
        iss_in_answer: false,
        ..found(&server)
    };
    let browser = Browser::default();
    let run = Run::opener(browser.player(|back| with_param(back, "iss", None)));
    tokens(run.login(&unpromised).await);
    assert_eq!(browser.page().await, (200, DONE_PAGE.to_owned()));
    // An iss given is compared also when the server does not promise it.
    let run = Run::opener(Browser::default().player(|back| {
        let issuer = param(back, "iss").unwrap();
        with_param(back, "iss", Some(&format!("{issuer}/")))
    }));
    assert_eq!(error_of(run.login(&unpromised).await), OTHER_ISSUER);
}

#[tokio::test]
async fn the_pasted_address_gives_the_code_and_any_other_is_said_and_asked_again() {
    let (server, at) = auth(json!({})).await;
    let browser = Browser::default();
    let mut run = Run::opener(browser.keeper());
    run.label = "[shop] ";
    let wrong_count = 5;
    let (done, code) = tokio::join!(run.login(&at), async {
        let back = authorize_only(&browser.address().await).await;
        run.terminal.asks(1).await;
        let port = port_of(&browser.address().await);
        let other_port = back.replacen(&format!(":{port}/"), &format!(":{}/", port ^ 1), 1);
        for wrong in [
            Typed::Text(other_port),
            Typed::Text(back.replacen("/callback", "/other", 1)),
            Typed::Text(with_param(&back, "state", Some(&new_state().unwrap()))),
            Typed::Text("not an address".to_owned()),
            Typed::TooLong,
        ] {
            run.terminal.type_in(wrong);
        }
        run.terminal.asks(wrong_count + 1).await;
        run.terminal.type_in(Typed::Text(format!("  {back}  ")));
        param(&back, "code").unwrap()
    });
    tokens(done);
    assert_eq!(field(&form(&server, "/token"), "code"), code);
    let events = run.terminal.events();
    let asked: Vec<&String> = events.iter().filter(|e| e.starts_with("ask ")).collect();
    assert_eq!(asked.len(), wrong_count + 1);
    assert!(asked.iter().all(|a| **a == format!("ask [shop] {PROMPT}")));
    assert_eq!(
        events
            .iter()
            .filter(|e| **e == format!("note {NOT_THE_ANSWER}"))
            .count(),
        wrong_count
    );
    assert_eq!(events.last().unwrap(), "say logged in");
    assert!(port_free(port_of(&browser.address().await)));
    assert_eq!(run.terminal.stopped_asks.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn a_question_that_ends_leaves_the_callback_and_a_terminal_that_cannot_ask_opens_nothing() {
    let (_server, at) = auth(json!({})).await;
    let browser = Browser::default();
    let run = Run::opener(browser.keeper());
    run.terminal.type_in(Typed::Cancelled);
    let (done, ()) = tokio::join!(run.login(&at), async {
        let back = authorize_only(&browser.address().await).await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(get(&back).await.0, 200);
    });
    tokens(done);
    assert_eq!(run.terminal.asked.load(Ordering::SeqCst), 1, "not asked again");

    let browser = Browser::default();
    let mut run = Run::opener(browser.keeper());
    run.terminal.cannot_ask = true;
    let (done, ()) = tokio::join!(run.login(&at), async {
        // The address is on the terminal: the owner opens it by hand.
        wait_until("the address", || !run.terminal.notes().is_empty()).await;
        let back = authorize_only(&run.terminal.notes()[0]).await;
        assert_eq!(get(&back).await, (200, DONE_PAGE.to_owned()));
    });
    tokens(done);
    assert!(browser.opened.lock().unwrap().is_empty());
    assert_eq!(run.terminal.asked.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn a_callback_that_comes_before_wait_is_held_and_one_after_the_answer_gets_400() {
    let mut listener = listen_for_answer(0).await.unwrap();
    let redirect = listener.redirect_uri().to_owned();
    let state = new_state().unwrap();
    // 15 wrong answers and the right one reach the listener before wait is called: they are held until then.
    let mut held = Vec::new();
    for i in 0..15 {
        let url = format!("{redirect}?code=w{i}&state=wrong");
        held.push(tokio::spawn(async move { get(&url).await }));
    }
    let url = format!("{redirect}?code=c1&state={state}");
    held.push(tokio::spawn(async move { get(&url).await }));
    wait_until("16 requests", || listener.held() == 16).await;
    assert_eq!(
        get(&format!("{redirect}?code=c3&state={state}")).await,
        (400, WRONG_PAGE.to_owned())
    );
    assert_eq!(listener.wait(&expected(&state), None).await, Ok("c1".to_owned()));
    let mut answers = Vec::new();
    for one in held {
        answers.push(one.await.unwrap());
    }
    assert!(answers[..15].iter().all(|a| *a == (400, WRONG_PAGE.to_owned())));
    assert_eq!(answers[15], (200, DONE_PAGE.to_owned()));
    assert_eq!(
        get(&format!("{redirect}?code=c2&state={state}")).await,
        (400, WRONG_PAGE.to_owned())
    );
    listener.close().await;

    let mut listener = listen_for_answer(0).await.unwrap();
    let (stopper, stop) = watch::channel(false);
    stopper.send_replace(true);
    let wait = AnswerWait {
        stop: Some(stop),
        ..expected(&state)
    };
    assert_eq!(listener.wait(&wait, None).await, Err(STOPPED.to_owned()));
}

#[tokio::test]
async fn an_answer_that_comes_during_a_wait_without_a_terminal_is_taken_and_nothing_is_held_after() {
    let mut listener = listen_for_answer(0).await.unwrap();
    let url = format!("{}?code=c1&state=s1", listener.redirect_uri());
    let wait = expected("s1");
    let (code, answered) = tokio::join!(listener.wait(&wait, None), async {
        tokio::time::sleep(Duration::from_millis(100)).await;
        get(&url).await
    });
    assert_eq!((code, answered.0), (Ok("c1".to_owned()), 200));
    assert_eq!(listener.held(), 0);
}

#[tokio::test]
async fn the_time_limit_and_the_stop_end_the_wait_close_the_listener_and_end_the_question() {
    let (server, at) = auth(json!({})).await;
    let browser = Browser::default();
    let mut run = Run::opener(browser.keeper());
    run.wait = Duration::from_millis(200);
    assert_eq!(error_of(run.login(&at).await), NO_ANSWER);
    assert!(port_free(port_of(&browser.address().await)));
    assert_eq!(run.terminal.stopped_asks.load(Ordering::SeqCst), 1);
    assert_eq!(run.turns(), (1, 1));

    let browser = Browser::default();
    let run = Run::opener(browser.keeper());
    let (done, ()) = tokio::join!(run.login(&at), async {
        run.terminal.asks(1).await;
        run.stop.send_replace(true);
    });
    assert_eq!(error_of(done), STOPPED);
    assert!(port_free(port_of(&browser.address().await)));
    assert_eq!(run.terminal.stopped_asks.load(Ordering::SeqCst), 1);
    assert_eq!(run.turns(), (1, 1));
    assert!(!run.terminal.events().contains(&"say logged in".to_owned()));

    // A stop that was said already: nothing starts.
    let run = Run::opener(Browser::default().keeper());
    run.stop.send_replace(true);
    let before = server.server.got().len();
    assert_eq!(error_of(run.login(&at).await), STOPPED);
    assert!(run.terminal.events().is_empty());
    assert_eq!(server.server.got().len(), before);
    assert_eq!(run.turns(), (1, 1));
}

#[tokio::test]
async fn a_login_that_is_dropped_frees_its_port_and_its_turn() {
    let (_server, at) = auth(json!({})).await;
    let browser = Browser::default();
    let run = Run::opener(browser.keeper());
    let port = tokio::select! {
        _ = run.login(&at) => panic!("it ended"),
        port = async {
            run.terminal.asks(1).await;
            port_of(&browser.address().await)
        } => port,
    };
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while !port_free(port) {
        assert!(std::time::Instant::now() < deadline, "the port stays taken");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(run.turns(), (1, 1));
}

/// A fetch that says the stop when one path is asked, and may answer it itself.
struct Watching {
    path: &'static str,
    stop: Option<watch::Sender<bool>>,
    instead: Option<(u16, &'static str)>,
    asked: Mutex<Vec<String>>,
    loopback: Loopback,
}

impl Watching {
    fn new(path: &'static str) -> Watching {
        Watching {
            path,
            stop: None,
            instead: None,
            asked: Mutex::default(),
            loopback: Loopback::default(),
        }
    }
}

struct Body(Option<Vec<u8>>);

impl ksp_base::http::Chunks for Body {
    fn next(&mut self) -> Boxed<'_, Result<Option<Vec<u8>>, FetchError>> {
        let chunk = self.0.take();
        Box::pin(async move { Ok(chunk) })
    }
}

impl Fetch for Watching {
    fn fetch<'a>(&'a self, request: FetchRequest<'a>) -> Boxed<'a, Result<Reply, FetchError>> {
        self.asked.lock().unwrap().push(request.url.to_owned());
        if request.url.ends_with(self.path) {
            if let Some(stop) = &self.stop {
                stop.send_replace(true);
            }
            if let Some((status, body)) = self.instead {
                let headers = vec![("content-type".to_owned(), "application/json".to_owned())];
                let body = Box::new(Body(Some(body.as_bytes().to_vec())));
                return Box::pin(async move { Ok(Reply { status, headers, body }) });
            }
        }
        self.loopback.fetch(request)
    }
}

#[tokio::test]
async fn a_stop_during_the_registration_or_the_trade_gives_the_stopped_text() {
    let (_server, at) = auth(json!({})).await;
    for path in ["/register", "/token"] {
        let run = Run::opener(Browser::default().player(same));
        let fetch = Watching {
            stop: Some(run.stop.clone()),
            ..Watching::new(path)
        };
        assert_eq!(error_of(run.login_with(&at, &fetch).await), STOPPED, "{path}");
        assert!(!run.terminal.events().contains(&"say logged in".to_owned()));
    }
}

#[tokio::test]
async fn a_refused_registration_ends_the_login_before_anything_is_shown() {
    let (_server, at) = auth(json!({ "registerStatus": 500 })).await;
    let browser = Browser::default();
    let run = Run::opener(browser.keeper());
    let fetch = Watching::new("/none");
    assert_eq!(
        error_of(run.login_with(&at, &fetch).await),
        "the registration was refused (HTTP 500)"
    );
    assert!(run.terminal.events().is_empty() && browser.opened.lock().unwrap().is_empty());
    assert_eq!(fetch.asked.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_token_answer_that_is_refused_redirects_or_cannot_be_used() {
    let (_server, at) = auth(json!({ "tokenStatus": 400 })).await;
    let run = Run::opener(Browser::default().player(same));
    assert_eq!(
        error_of(run.login(&at).await),
        "the token address refused the code (HTTP 400)"
    );
    let (_server, at) = auth(json!({})).await;
    for (status, body, text) in [
        (
            302,
            "",
            "a server of the login answered with a redirect, which is not followed",
        ),
        (200, "{\"access_token\":\"at-1\",\"token_type\":\"mac\"}", UNUSABLE),
    ] {
        let run = Run::opener(Browser::default().player(same));
        let fetch = Watching {
            instead: Some((status, body)),
            ..Watching::new("/token")
        };
        assert_eq!(error_of(run.login_with(&at, &fetch).await), text);
        assert!(!run.terminal.events().contains(&"say logged in".to_owned()));
    }
}

#[tokio::test]
async fn without_an_opener_the_login_ends_through_the_callback_or_the_paste() {
    let (_server, at) = auth(json!({})).await;
    for paste in [false, true] {
        let run = Run::new();
        let (done, ()) = tokio::join!(run.login(&at), async {
            run.terminal.asks(1).await;
            let back = authorize_only(&run.terminal.notes()[0]).await;
            if paste {
                run.terminal.type_in(Typed::Text(back));
            } else {
                assert_eq!(get(&back).await, (200, DONE_PAGE.to_owned()));
            }
        });
        tokens(done);
    }
}

#[tokio::test]
async fn show_address_gets_the_address_in_place_of_the_opener() {
    let (_server, at) = auth(json!({})).await;
    for can_ask in [false, true] {
        let browser = Browser::default();
        let played = Browser::default();
        let mut run = Run::opener(browser.keeper());
        run.terminal.cannot_ask = !can_ask;
        let (events, play) = (run.terminal.events.clone(), played.player(same));
        run.show = Some(Arc::new(move |address: &str| {
            events.lock().unwrap().push("shown".to_owned());
            play(address);
            true
        }));
        tokens(run.login(&at).await);
        assert!(browser.opened.lock().unwrap().is_empty(), "the opener is not called");
        let note = run.terminal.notes()[0].clone();
        assert_eq!(*played.opened.lock().unwrap(), std::slice::from_ref(&note));
        let order: Vec<String> = run
            .terminal
            .events()
            .into_iter()
            .filter(|e| !e.starts_with("ask "))
            .collect();
        assert_eq!(
            order[..4],
            [
                format!("say {SAY_OPEN}"),
                format!("note {note}"),
                "shown".to_owned(),
                format!("say {SAY_WAIT}")
            ]
        );
        assert_eq!(run.terminal.asked.load(Ordering::SeqCst), usize::from(can_ask));
    }
}

#[tokio::test]
async fn show_address_that_cannot_give_the_address_ends_the_login_and_frees_the_port() {
    let (server, at) = auth(json!({})).await;
    let mut run = Run::new();
    let port = Arc::new(Mutex::new(0));
    let seen = port.clone();
    run.show = Some(Arc::new(move |address: &str| {
        *seen.lock().unwrap() = port_of(address);
        false
    }));
    assert_eq!(
        error_of(run.login(&at).await),
        "the login address could not be given to ksproxy reconnect"
    );
    assert_eq!(run.terminal.asked.load(Ordering::SeqCst), 0);
    assert!(!run.terminal.events().contains(&format!("say {SAY_WAIT}")));
    let port = *port.lock().unwrap();
    assert!(port_free(port));
    assert_eq!(count(&server, "/token"), 0);
}

#[tokio::test]
async fn close_ends_a_connection_that_sent_half_a_request() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener: Listener = listen_for_answer(free_port()).await.unwrap();
    let port: u16 = js::url::parse(listener.redirect_uri()).unwrap().port().parse().unwrap();
    let mut socket = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    socket
        .write_all(b"GET /callback?state=x HTTP/1.1\r\nHost: 127.0.0.1\r\n")
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    listener.close().await;
    let mut rest = Vec::new();
    let ended = tokio::time::timeout(Duration::from_secs(10), socket.read_to_end(&mut rest)).await;
    assert!(ended.is_ok(), "the connection stays open");
    assert!(port_free(port));
}

#[test]
fn what_a_token_answer_must_hold() {
    // 2026-12-04T10:00:00Z
    let now = 1_796_378_400_000;
    let good = json!({ "access_token": "at-1", "token_type": "Bearer", "refresh_token": "rt-1", "expires_in": 3600, "scope": "user:read dns.read user:read bad\"name" });
    let read = |body: &Value| read_tokens(body.as_object(), now, &[]);
    let with = |key: &str, value: Value| {
        let mut body = good.clone();
        body[key] = value;
        body
    };
    let tokens = read(&good).unwrap();
    assert_eq!(tokens.access_token, "at-1");
    assert_eq!(tokens.refresh_token.as_deref(), Some("rt-1"));
    assert_eq!(tokens.expires_at.as_deref(), Some("2026-12-04T11:00:00.000Z"));
    assert_eq!(tokens.scope, Some(vec!["user:read".to_owned(), "dns.read".to_owned()]));
    let bare = read(&json!({ "access_token": "at-1", "token_type": "bearer" })).unwrap();
    assert_eq!((bare.refresh_token, bare.expires_at, bare.scope), (None, None, None));
    assert_eq!(read(&with("scope", json!(["user:read"]))).unwrap().scope, None);
    let mut none = with("expires_in", Value::Null);
    none["refresh_token"] = Value::Null;
    assert_eq!(read(&none).unwrap().expires_at, None);
    assert_eq!(
        read(&with("expires_in", json!("3600"))).unwrap().expires_at.as_deref(),
        Some("2026-12-04T11:00:00.000Z")
    );
    assert_eq!(
        read(&with("expires_in", json!("9999999999")))
            .unwrap()
            .expires_at
            .as_deref(),
        Some("2343-10-25T03:46:39.000Z")
    );
    let many = |count: usize| (0..count).map(|i| format!("s{i}")).collect::<Vec<_>>();
    for count in [65, 100_000] {
        assert_eq!(
            read(&with("scope", many(count).join(" ").into())).unwrap().scope,
            Some(many(MAX_SCOPES))
        );
    }
    let mut bad = vec![
        json!({}),
        with("access_token", Value::Null),
        with("access_token", json!(7)),
        with("access_token", json!("")),
        with("access_token", json!("at\u{0}x")),
        with("access_token", json!("at x")),
        with("token_type", json!("mac")),
        with("token_type", Value::Null),
        with("refresh_token", json!(5)),
        with("refresh_token", json!("rt\nx")),
    ];
    let seconds = [
        json!(-1),
        json!(0),
        json!(1.5),
        json!(9_007_199_254_740_991_u64),
        json!(1e13),
        json!(1e300),
        json!("0"),
        json!("-1"),
        json!("3600.5"),
        json!(" 3600"),
        json!("3600 "),
        json!("1e3"),
        json!("03600"),
        json!(""),
        json!("12345678901"),
        json!(true),
        json!([3600]),
        json!({ "n": 3600 }),
    ];
    bad.extend(seconds.into_iter().map(|s| with("expires_in", s)));
    for body in bad {
        assert_eq!(read(&body).err(), Some(UNUSABLE), "{body}");
    }
    assert_eq!(read_tokens(None, now, &[]).err(), Some(UNUSABLE));
    let hidden = ["tnt-MARKER".to_owned()];
    let held = json!({ "access_token": "at-1-x", "token_type": "Bearer", "refresh_token": "rt-1-x" });
    let hides = |body: Value, hidden: &[String]| read_tokens(body.as_object(), now, hidden).err();
    assert_eq!(hides(held.clone(), &hidden), None);
    for key in ["access_token", "refresh_token"] {
        let mut body = held.clone();
        body[key] = "x-tnt-MARKER".into();
        assert_eq!(hides(body, &hidden), Some(UNUSABLE));
    }
    // A text shorter than 8 characters: only a token that is that whole text.
    let short = ["MARKER".to_owned()];
    let mut body = held.clone();
    body["access_token"] = "at-MARKER".into();
    assert_eq!(hides(body.clone(), &short), None);
    body["access_token"] = "MARKER".into();
    assert_eq!(hides(body, &short), Some(UNUSABLE));
}

#[tokio::test]
async fn the_address_shown_and_opened_is_the_href_of_the_server_address() {
    let (server, at) = auth(json!({})).await;
    let odd = "http://127.0.0.1:1/a$(id)`b'c;d/authorize";
    for authorization in ["https://auth.example.com\\@192.0.2.1/authorize", odd] {
        let browser = Browser::default();
        let mut run = Run::opener(browser.keeper());
        run.wait = Duration::from_millis(50);
        let found = Found {
            authorization: authorization.to_owned(),
            ..found(&server)
        };
        assert_eq!(error_of(run.login(&found).await), NO_ANSWER);
        let shown = run.terminal.notes()[0].clone();
        assert_eq!(browser.address().await, shown);
        assert_eq!(js::url::parse(&shown).unwrap().href(), shown);
        assert!(!shown.contains('\\') && !shown.contains('`'), "{shown}");
    }
    drop(at);
}

/// A folder with programs `open` and `xdg-open` that write their arguments and their environment to a file.
fn programs() -> (StateDir, Env) {
    use std::os::unix::fs::PermissionsExt;
    let (_, folder) = state_env();
    for name in ["open", "xdg-open"] {
        let file = format!("{}/{name}", folder.0);
        let script = format!(
            "#!/bin/sh\n[ -n \"$OUT\" ] || exit 0\n{{ echo \"{name}\"; for a in \"$@\"; do echo \"$a\"; done; echo \"env $MARK $HOME\"; }} > \"$OUT.new\" && /bin/mv \"$OUT.new\" \"$OUT\"\n"
        );
        std::fs::write(&file, script).unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let env = Env::from([
        ("PATH".to_owned(), folder.0.clone()),
        ("MARK".to_owned(), "m1".to_owned()),
        ("DISPLAY".to_owned(), ":0".to_owned()),
    ]);
    (folder, env)
}

#[tokio::test]
async fn open_browser_runs_open_on_macos_and_xdg_open_on_a_linux_desktop_else_nothing() {
    let address = "https://auth.example.com/authorize?state=s1&a=$(id);b";
    let (folder, env) = programs();
    for (platform, program) in [("darwin", "open"), ("linux", "xdg-open")] {
        let out = format!("{}/out-{platform}", folder.0);
        let mut env = env.clone();
        env.insert("OUT".to_owned(), out.clone());
        assert!(open_browser(address, &env, platform));
        wait_until("the program", || std::path::Path::new(&out).exists()).await;
        assert_eq!(
            std::fs::read_to_string(&out).unwrap(),
            format!("{program}\n{address}\nenv m1 \n"),
            "the address is the only argument, and the environment only the given one"
        );
    }
    let set = |pairs: &[(&str, &str)]| {
        let mut env = env.clone();
        env.remove("DISPLAY");
        for (name, value) in pairs {
            env.insert((*name).to_owned(), (*value).to_owned());
        }
        env
    };
    assert!(open_browser(address, &set(&[("WAYLAND_DISPLAY", "w")]), "linux"));
    assert!(open_browser(
        address,
        &set(&[("DISPLAY", ""), ("WAYLAND_DISPLAY", "w")]),
        "linux"
    ));
    for (env, platform) in [
        (set(&[]), "linux"),
        (set(&[("DISPLAY", ""), ("WAYLAND_DISPLAY", "")]), "linux"),
        (env.clone(), "win32"),
    ] {
        assert!(!open_browser(address, &env, platform));
    }
    // Not an http or https address: never started, so no program can read it as an option.
    for bad in [
        "-a Calculator",
        "file:///etc/hosts",
        "https://auth.example.com/a b",
        "-x",
    ] {
        assert!(!open_browser(bad, &env, "darwin"), "{bad}");
    }
    let nothing = Env::from([("PATH".to_owned(), "/nonexistent".to_owned())]);
    assert!(!open_browser(address, &nothing, "darwin"));
}

#[tokio::test]
async fn every_note_hides_the_hidden_texts_also_the_address_shown() {
    let (server, at) = auth(json!({})).await;
    let secret = "tnt-MARKER-browser-77";
    let found = Found {
        authorization: format!("{}?t={secret}", at.authorization),
        ..found(&server)
    };
    let browser = Browser::default();
    let mut run = Run::opener(browser.player(same));
    run.hidden = vec![secret.to_owned()];
    tokens(run.login(&found).await);
    assert!(
        browser.address().await.contains(secret),
        "the opener gets the address as it is"
    );
    let notes = run.terminal.notes();
    assert_eq!(notes.len(), 1);
    assert!(notes[0].contains("t=[hidden]"), "{}", notes[0]);
    assert!(!run.terminal.events().join("\n").contains("MARKER"));
    // A pasted address that is not the answer: its note goes through the same list. A text of 8 characters or more is
    // hidden there; a shorter one is not.
    let mut run = Run::opener(Browser::default().keeper());
    run.hidden = vec!["the answer".to_owned(), "that".to_owned()];
    run.wait = Duration::from_millis(2000);
    let (done, ()) = tokio::join!(run.login(&at), async {
        run.terminal.asks(1).await;
        run.terminal.type_in(Typed::Text("http://127.0.0.1:1/other".to_owned()));
        run.terminal.asks(2).await;
    });
    assert_eq!(error_of(done), NO_ANSWER);
    assert!(
        run.terminal
            .events()
            .contains(&"note that address is not [hidden] of this login".to_owned()),
        "{:?}",
        run.terminal.events()
    );
}

#[tokio::test]
async fn of_two_right_callbacks_held_for_the_wait_one_alone_is_the_answer() {
    let mut listener = listen_for_answer(0).await.unwrap();
    let redirect = listener.redirect_uri().to_owned();
    let state = new_state().unwrap();
    let mut held = Vec::new();
    for code in ["c1", "c2"] {
        let url = format!("{redirect}?code={code}&state={state}");
        held.push(tokio::spawn(async move { get(&url).await.0 }));
    }
    wait_until("2 requests", || listener.held() == 2).await;
    listener.wait(&expected(&state), None).await.unwrap();
    let mut statuses = Vec::new();
    for one in held {
        statuses.push(one.await.unwrap());
    }
    statuses.sort_unstable();
    assert_eq!(statuses, [200, 400]);
}

#[tokio::test]
async fn a_stop_that_was_said_wins_over_a_port_that_is_taken() {
    let (_server, at) = auth(json!({})).await;
    let blocker = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut run = Run::new();
    run.port = Some(blocker.local_addr().unwrap().port());
    run.stop.send_replace(true);
    assert_eq!(error_of(run.login(&at).await), STOPPED);
}

#[tokio::test]
async fn a_browser_that_keeps_its_connection_still_ends_the_wait_and_gets_the_page() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut listener = listen_for_answer(0).await.unwrap();
    let port = js::url::parse(listener.redirect_uri()).unwrap().port();
    let state = new_state().unwrap();
    let request = format!("GET /callback?code=c1&state={state} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n");
    let asked = async {
        let mut socket = tokio::net::TcpStream::connect(format!("127.0.0.1:{port}"))
            .await
            .unwrap();
        socket.write_all(request.as_bytes()).await.unwrap();
        let mut read = Vec::new();
        let ended = tokio::time::timeout(Duration::from_secs(20), socket.read_to_end(&mut read)).await;
        assert!(ended.is_ok(), "the listener keeps the connection");
        String::from_utf8(read).unwrap()
    };
    let with = expected(&state);
    let (code, page) = tokio::join!(
        tokio::time::timeout(Duration::from_secs(30), listener.wait(&with, None)),
        asked
    );
    assert_eq!(code.expect("the wait did not end"), Ok("c1".to_owned()));
    assert!(page.starts_with("HTTP/1.1 200") && page.ends_with(DONE_PAGE), "{page}");
}

/// Sends `start` and nothing more; gives whether the listener ended the connection.
async fn ended_by_the_listener(port: u16, start: &str) -> bool {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    stream.write_all(start.as_bytes()).await.unwrap();
    let mut read = Vec::new();
    tokio::time::timeout(Duration::from_secs(20), stream.read_to_end(&mut read))
        .await
        .is_ok()
}

#[tokio::test]
async fn a_connection_that_sends_no_whole_request_is_ended() {
    assert_eq!(HEADERS_LIMIT, Duration::from_secs(60), "as the server of Node has it");
    let listener = listen_for_answer_within(0, Duration::from_millis(300)).await.unwrap();
    let port: u16 = listener
        .redirect_uri()
        .split(':')
        .nth(2)
        .unwrap()
        .split('/')
        .next()
        .unwrap()
        .parse()
        .unwrap();
    for start in ["", "GET /callback", "GET /callback HTTP/1.1\r\nHost: 127.0.0.1\r\n"] {
        assert!(ended_by_the_listener(port, start).await, "{start:?}");
    }
}

#[tokio::test]
async fn the_opener_is_not_in_our_process_group() {
    use std::os::unix::fs::PermissionsExt;
    let (folder, mut env) = programs();
    let out = format!("{}/group", folder.0);
    let file = format!("{}/open", folder.0);
    // The process group of the script and its own pid.
    let script = "#!/bin/sh\necho $(/bin/ps -o pgid= -p $$) $$ > \"$OUT.new\" && /bin/mv \"$OUT.new\" \"$OUT\"\n";
    std::fs::write(&file, script).unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
    env.insert("OUT".to_owned(), out.clone());
    assert!(open_browser("https://auth.example.com/x", &env, "darwin"));
    wait_until("the program", || std::path::Path::new(&out).exists()).await;
    let written = std::fs::read_to_string(&out).unwrap();
    let (group, pid) = ksp_base::js::trim(&written).split_once(' ').unwrap();
    assert_eq!(group, pid, "a group of its own");
}

/// How long `start` took while another program was being started for half a second.
fn beside_a_slow_start(start: impl FnOnce()) -> std::time::Duration {
    let (begun, wait) = std::sync::mpsc::channel();
    std::thread::scope(|threads| {
        threads.spawn(move || {
            ksp_base::started::spawn_alone(|| {
                begun.send(()).expect("the test waits");
                std::thread::sleep(std::time::Duration::from_millis(500));
            });
        });
        wait.recv().expect("the slow start");
        let from = std::time::Instant::now();
        start();
        from.elapsed()
    })
}

#[tokio::test]
async fn the_browser_is_not_started_while_another_program_is() {
    let (_folder, env) = programs();
    let took = beside_a_slow_start(|| assert!(open_browser("https://auth.example.com/x", &env, "darwin")));
    assert!(took >= Duration::from_millis(400), "{took:?}");
}

// The question is written though the answer is there at the first look, as in Node, where `wait` asks before it can
// read any request.
#[tokio::test]
async fn the_question_is_asked_though_the_answer_is_already_there() {
    let mut listener = listen_for_answer(0).await.unwrap();
    let url = format!("{}?code=c1&state=s1", listener.redirect_uri());
    let wait = expected("s1");
    // A wait that is left after its first look: the answer that follows lies in the listener for the next one.
    {
        let first = listener.wait(&wait, None);
        tokio::pin!(first);
        tokio::select! {
            biased;
            answered = &mut first => panic!("{answered:?}"),
            () = std::future::ready(()) => {}
        }
    }
    assert_eq!(get(&url).await.0, 200);
    // The connection tells the wait once the page is written.
    tokio::time::sleep(Duration::from_millis(100)).await;
    let mut turn = Written::default();
    assert_eq!(listener.wait(&wait, Some(&mut turn)).await, Ok("c1".to_owned()));
    assert_eq!(turn.0, 1);
}

/// The prompts that a terminal writes: it writes none of a question whose stop has come.
#[derive(Default)]
struct Written(usize);

impl Turn for Written {
    fn ask<'a>(&'a mut self, _prompt: &'a str, stop: Option<Stop>) -> Boxed<'a, Typed> {
        Box::pin(async move {
            let stop = stop.expect("the stop of the question");
            if !*stop.borrow() {
                self.0 += 1;
                stopped(stop).await;
            }
            Typed::Cancelled
        })
    }

    fn note(&mut self, _text: &str) {}

    fn ended(&self) -> bool {
        false
    }
}
