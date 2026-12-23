//! The kind `mcp` with a browser login: the cases of test/mcp-oauth-start.test.js that the kind itself answers, against
//! the stand-ins of an authorization server and of an MCP server on loopback, with a store in memory. What `start` does
//! with these answers (the rows of the table, the session, `doctor`) is the core's.

mod common {
    pub mod auth;
    pub mod http;
    pub mod mcp;
    pub mod owner;
}

use common::auth::AuthServer;
use common::http::Loopback;
use common::mcp::McpHttp;
use common::owner::{Terminal, follow};
use ksp_base::allowlist::Decision;
use ksp_base::http::hide::hide_secrets;
use ksp_base::http::{Fetch, FetchError, FetchRequest, NodeFetch, Reply};
use ksp_base::mcp_names::{LOGIN_ENDED, TOKEN_REFUSED, refused_text};
use ksp_base::stand_ins::{StandInFiles, StandInSsh};
use ksp_base::traits::{
    Boxed, CallCtx, CheckCtx, Decided, Hook, Kind, LoginCtx, OpenCtx, Opened, Performed, RecordCtx, Store, StoreRead,
    ValidateCtx,
};
use ksp_base::{Env, Object, js};
use ksp_mcpkind::client::STOPPED;
use ksp_mcpkind::kind::McpKind;
use ksp_mcpkind::login::NOT_LOGGED_IN;
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::watch;

const ITEM: &str = "login default/cloudflare";
const SAY_OPEN: &str = "open this address in a browser to log in:";
const FAILED_REMOTE: &str = "the MCP server could not be reached; the reason is in the start terminal";
const NOT_RENEWED: &str = "the login could not be renewed:";
const UNANSWERED_401: &str = "the MCP server answered HTTP 401";
const TWO_HOURS: Duration = Duration::from_secs(2 * 3600);

/// The store of the run, in memory; the lock of a renewal is a file in `folder`.
struct Vault {
    folder: String,
    items: Mutex<HashMap<String, Value>>,
    write_error: Mutex<Option<String>>,
}

impl Store for Vault {
    fn read<'a>(&'a self, kind: &'a str, name: &'a str) -> Boxed<'a, StoreRead> {
        let found = self.items.lock().unwrap().get(&format!("{kind} {name}")).cloned();
        Box::pin(async move {
            found.map_or(StoreRead::Missing, |value| StoreRead::Value {
                value,
                written: "2026-12-05T10:00:00.000Z".to_owned(),
            })
        })
    }

    fn write<'a>(&'a self, kind: &'a str, name: &'a str, value: &'a Value) -> Boxed<'a, Result<(), String>> {
        let answer = match self.write_error.lock().unwrap().clone() {
            Some(error) => Err(error),
            None => {
                let key = format!("{kind} {name}");
                self.items.lock().unwrap().insert(key, value.clone());
                Ok(())
            }
        };
        Box::pin(async { answer })
    }

    fn item_path<'a>(&'a self, kind: &'a str, name: &'a str) -> Boxed<'a, Result<String, String>> {
        let path = format!("{}/{kind}-{}.json", self.folder, name.replace('/', "-"));
        Box::pin(async { Ok(path) })
    }
}

struct Folder(String);

impl Drop for Folder {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

type Accepting = Arc<Mutex<Box<dyn Fn(&str) -> bool + Send>>>;

/// The stand-ins and the store of one test. The MCP server takes a token that the authorization server gave out, unless
/// it is in `refused` or `accepting` says no.
struct World {
    folder: Folder,
    auth: AuthServer,
    mcp: McpHttp,
    vault: Arc<Vault>,
    env: Env,
    secrets: Env,
    refused: Arc<Mutex<HashSet<String>>>,
    accepting: Accepting,
    said: Arc<Mutex<Vec<String>>>,
    reasons: Arc<Mutex<Vec<String>>>,
    addresses: Arc<Mutex<Vec<String>>>,
    terminal: bool,
    /// The browser follows the address back.
    follows: bool,
    /// `start -v`.
    verbose: bool,
    /// `ctx.login.browser` and `.project`.
    browser: bool,
    project: Option<String>,
}

fn tools() -> Value {
    json!([{
        "name": "get_issue",
        "description": "Get one issue",
        "inputSchema": { "type": "object", "properties": { "issue_key": { "type": "string" }, "standIn": { "type": "object" } } },
    }])
}

fn object(value: Value) -> Object {
    value.as_object().cloned().expect("an object")
}

fn kind() -> McpKind {
    McpKind::default()
}

/// The kind with a remembered token that is due: renewed before the next request.
fn due() -> McpKind {
    let mut kind = kind();
    kind.limits.login.renew_before = TWO_HOURS;
    kind
}

impl World {
    async fn new() -> World {
        World::with(json!({})).await
    }

    async fn with(server: Value) -> World {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::SeqCst);
        let path = std::env::temp_dir().join(format!("ksp-kind-oauth-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        let folder = Folder(std::fs::canonicalize(path).unwrap().to_string_lossy().into_owned());
        let auth = AuthServer::new(json!({})).await;
        let mut options = object(server);
        options.insert("tools".to_owned(), tools());
        options.insert("oauth".to_owned(), json!({ "authServer": auth.issuer }));
        let mcp = McpHttp::new(options.into()).await;
        let refused: Arc<Mutex<HashSet<String>>> = Arc::default();
        let accepting: Accepting = Arc::new(Mutex::new(Box::new(|_| true)));
        let (given, not, also) = (auth.giver(), refused.clone(), accepting.clone());
        mcp.tokens.lock().unwrap().accept = Some(Box::new(move |token: &str| {
            given().iter().any(|one| one == token)
                && !not.lock().unwrap().contains(token)
                && also.lock().unwrap()(token)
        }));
        let env = Env::from([("KSPROXY_STATE_DIR".to_owned(), format!("{}/st", folder.0))]);
        let vault = Arc::new(Vault {
            folder: folder.0.clone(),
            items: Mutex::default(),
            write_error: Mutex::default(),
        });
        World {
            folder,
            auth,
            mcp,
            vault,
            env,
            secrets: Env::new(),
            refused,
            accepting,
            said: Arc::default(),
            reasons: Arc::default(),
            addresses: Arc::default(),
            terminal: true,
            follows: true,
            verbose: false,
            browser: true,
            project: None,
        }
    }

    fn accept(&self, accepting: impl Fn(&str) -> bool + Send + 'static) {
        *self.accepting.lock().unwrap() = Box::new(accepting);
    }

    fn refuse(&self, token: &str) {
        self.refused.lock().unwrap().insert(token.to_owned());
    }

    fn target(&self, more: Value) -> Object {
        let mut entry = object(json!({
            "name": "cloudflare", "url": self.mcp.url, "login": "oauth", "allow": ["get_issue"],
        }));
        entry.extend(object(more));
        let reviewers = Object::new();
        let mut seen_ports = BTreeSet::new();
        let mut ctx = ValidateCtx {
            reviewers: &reviewers,
            seen_ports: &mut seen_ports,
        };
        kind()
            .validate(&entry, "mcp \"cloudflare\"", &mut ctx)
            .unwrap_or_else(|e| panic!("{e:?}"))
    }

    fn said(&self) -> Vec<String> {
        self.said.lock().unwrap().clone()
    }

    fn times_said(&self, text: &str) -> usize {
        self.said().iter().filter(|line| *line == text).count()
    }

    fn reasons(&self) -> Vec<String> {
        self.reasons.lock().unwrap().clone()
    }

    fn opened_browser(&self) -> usize {
        self.addresses.lock().unwrap().len()
    }

    async fn open_as(&self, kind: &McpKind, target: &Object, stop: &watch::Sender<bool>) -> Result<Opened, String> {
        let (said, reasons, addresses) = (self.said.clone(), self.reasons.clone(), self.addresses.clone());
        let follows = self.follows;
        let player: Hook = Arc::new(move |address: &str| {
            addresses.lock().unwrap().push(address.to_owned());
            if follows {
                tokio::spawn(follow(address.to_owned()));
            }
        });
        let ctx = OpenCtx {
            env: &self.env,
            session_dir: "",
            secret_files: &[],
            secret_files_problem: None,
            prepared: None,
            secrets: &self.secrets,
            stop: stop.subscribe(),
            say: Arc::new(move |text: &str, _| said.lock().unwrap().push(text.to_owned())),
            ssh: Arc::new(StandInSsh::default()),
            files: Arc::new(StandInFiles::default()),
            tunnel: None,
            login: Some(LoginCtx {
                label: None,
                project: self.project.clone(),
                browser: self.browser,
                terminal: Arc::new(Terminal {
                    cannot_ask: !self.terminal,
                    ..Terminal::default()
                }),
                open_browser: Some(player),
                show_address: None,
                store: self.vault.clone(),
            }),
            on_refused: Some(Arc::new(move |reason: &str| {
                reasons.lock().unwrap().push(reason.to_owned());
            })),
            askpass: None,
            missing_secrets: None,
            reconnect: false,
            extra_ca_bundle: None,
            verbose: self.verbose,
            in_screen: false,
        };
        kind.open(target, ctx).await.map_err(|failed| failed.error)
    }

    async fn open(&self, kind: &McpKind) -> Result<Opened, String> {
        self.open_as(kind, &self.target(json!({})), &watch::channel(false).0)
            .await
    }

    async fn opened(&self, kind: &McpKind) -> Opened {
        self.open(kind)
            .await
            .unwrap_or_else(|error| panic!("{error}: {:?}", self.said()))
    }

    /// A first open that logs in, then closes: the login is remembered.
    async fn logged_in(&self) {
        let kind = kind();
        let opened = self.opened(&kind).await;
        kind.close(&opened, &self.env).await;
        assert!(self.item().is_object());
        self.said.lock().unwrap().clear();
        self.addresses.lock().unwrap().clear();
    }

    /// The refresh token is taken back at the authorization server, as an owner does in its settings.
    async fn revoke(&self, token: &str) {
        let url = format!("{}/revoke", self.auth.base);
        let body = format!("token={token}");
        let request = FetchRequest {
            method: "POST",
            url: &url,
            headers: &[],
            body: Some(body.as_bytes()),
        };
        Loopback::default().fetch(request).await.expect("an answer");
    }

    fn item(&self) -> Value {
        self.vault.items.lock().unwrap().get(ITEM).cloned().unwrap_or_default()
    }

    /// The access and refresh tokens given out, in order.
    fn issued(&self) -> Vec<String> {
        self.auth.given()
    }

    /// How many requests reached the token address.
    fn token_requests(&self) -> usize {
        self.auth.paths().iter().filter(|path| *path == "/token").count()
    }

    /// The `Authorization` header of each tools/call that arrived.
    fn calls(&self) -> Vec<String> {
        let calls = self.mcp.calls().into_iter();
        calls
            .map(|(headers, _)| headers.get("authorization").cloned().unwrap_or_default())
            .collect()
    }

    /// How many requests reached the two servers.
    fn requests(&self) -> (usize, usize) {
        (self.mcp.requests().len(), self.auth.paths().len())
    }

    async fn perform_as(&self, kind: &McpKind, opened: &Opened, args: Value, stop: &watch::Sender<bool>) -> Performed {
        let input = json!({ "tool": "get_issue", "arguments": args });
        let decided = Decided::from(Decision::Allowed {
            rule: String::new(),
            trace: None,
        });
        let record = kind.record(
            opened,
            &RecordCtx {
                env: &self.env,
                selected: &[],
                secret_files: &[],
                reviewed: false,
            },
        );
        let ctx = CallCtx {
            env: &self.env,
            secrets: &self.secrets,
            time_limit: Duration::from_secs(20),
            max_bytes: 4000,
            stop: stop.subscribe(),
            input: &input,
            opened,
        };
        kind.perform(&record, &decided, ctx).await.expect("an answer")
    }

    async fn perform(&self, kind: &McpKind, opened: &Opened) -> Performed {
        let args = json!({ "issue_key": "SHOP-1" });
        self.perform_as(kind, opened, args, &watch::channel(false).0).await
    }

    async fn probe(&self, kind: &McpKind, opened: &Opened) -> Option<String> {
        let ctx = CheckCtx {
            env: &self.env,
            secrets: &self.secrets,
            time_limit: Duration::from_secs(20),
            stop: watch::channel(false).0.subscribe(),
            opened,
            extra_ca_bundle: None,
        };
        kind.probe(&opened.target, ctx).await
    }
}

fn answer(performed: &Performed) -> (Option<i32>, &str, &str) {
    (performed.exit_code, &performed.stdout, &performed.stderr)
}

/// A text of a result as the core shows it (src/tools.js): the secrets, the kind's forms of them and what it hides now.
fn shown(w: &World, kind: &McpKind, opened: &Opened, text: &str) -> String {
    let mut hidden: Vec<String> = w.secrets.values().cloned().collect();
    hidden.extend(kind.hidden_forms(&opened.target, &w.secrets));
    hidden.extend(kind.hidden_now(opened));
    hide_secrets(text, &hidden, true)
}

fn called() -> (Option<i32>, &'static str, &'static str) {
    (Some(0), "called get_issue with {\"issue_key\":\"SHOP-1\"}", "")
}

fn failed_with(stderr: &str) -> (Option<i32>, &str, &str) {
    (Some(1), "", stderr)
}

fn refused() -> String {
    refused_text("cloudflare")
}

#[tokio::test]
async fn the_first_open_logs_in_through_the_browser_and_remembers_it_and_a_second_one_only_uses_it() {
    let w = World::new().await;
    let kind = kind();
    let opened = w.opened(&kind).await;
    assert_eq!(w.opened_browser(), 1);
    assert_eq!(w.times_said("logged in"), 1);
    let issued = w.issued();
    let item = w.item();
    assert_eq!(
        (&item["url"], &item["accessToken"], &item["refreshToken"]),
        (&json!(w.mcp.url), &json!(issued[0]), &json!(issued[1]))
    );
    assert_eq!(answer(&w.perform(&kind, &opened).await), called());
    assert_eq!(w.calls(), [format!("Bearer {}", issued[0])]);
    kind.close(&opened, &w.env).await;
    assert_eq!(
        kind.count(&opened.target, &opened, None).as_deref(),
        Some("1 of 1 tool")
    );

    let second = w.opened(&kind).await;
    assert_eq!((w.opened_browser(), w.token_requests()), (1, 1));
    assert_eq!(w.times_said(SAY_OPEN), 1);
    assert_eq!(answer(&w.perform(&kind, &second).await), called());
    kind.close(&second, &w.env).await;
}

#[tokio::test]
async fn a_secret_header_that_cannot_be_sent_skips_the_target_before_anything_is_asked() {
    let w = World::new().await;
    let target = w.target(json!({ "secretHeaders": { "X-Key": "EDGE_KEY" } }));
    let error = w.open_as(&kind(), &target, &watch::channel(false).0).await;
    let error = error.expect_err("skipped");
    assert!(error.contains("EDGE_KEY"), "{error}");
    assert_eq!(w.requests(), (0, 0));
}

#[tokio::test]
async fn an_oauth_target_without_the_login_of_the_run_is_not_logged_in() {
    let w = World::new().await;
    let stop = watch::channel(false).0;
    let kind = kind();
    let target = w.target(json!({}));
    let said = w.said.clone();
    let ctx = OpenCtx {
        env: &w.env,
        session_dir: "",
        secret_files: &[],
        secret_files_problem: None,
        prepared: None,
        secrets: &w.secrets,
        stop: stop.subscribe(),
        say: Arc::new(move |text: &str, _| said.lock().unwrap().push(text.to_owned())),
        ssh: Arc::new(StandInSsh::default()),
        files: Arc::new(StandInFiles::default()),
        tunnel: None,
        login: None,
        on_refused: None,
        askpass: None,
        missing_secrets: None,
        reconnect: false,
        extra_ca_bundle: None,
        verbose: false,
        in_screen: false,
    };
    let failed = kind.open(&target, ctx).await.map(|_| ()).expect_err("skipped");
    assert_eq!(failed.error, NOT_LOGGED_IN);
    assert_eq!(w.requests(), (0, 0));
}

#[tokio::test]
async fn without_a_terminal_there_is_no_browser_login() {
    let mut w = World::new().await;
    w.terminal = false;
    assert_eq!(w.open(&kind()).await.map(|_| ()), Err(NOT_LOGGED_IN.to_owned()));
    assert_eq!(w.opened_browser(), 0);
    assert_eq!(w.item(), Value::Null);
}

#[tokio::test]
async fn a_line_never_holds_a_text_of_the_login_a_server_that_names_an_old_token_as_a_host_is_not_named() {
    let w = World::new().await;
    w.logged_in().await;
    let old = w.issued()[0].clone();
    // Every token is refused; once the server is asked with one, the authorization server names a token address on a
    // plain http host that is the first access token.
    let metadata = json!({ "token_endpoint": format!("http://{old}/token") });
    let options = w.auth.options.clone();
    w.accept(move |_| {
        options.lock().unwrap()["metadata"] = metadata.clone();
        false
    });
    assert!(w.open(&kind()).await.is_err());
    let said = w.said();
    let warning: Vec<&String> = said
        .iter()
        .filter(|line| line.starts_with("the browser login: plain http"))
        .collect();
    assert_eq!(
        warning,
        [
            "the browser login: plain http at its token address: its tokens travel without TLS, and anyone on the way to the login server can read them; use https when the server has it"
        ]
    );
    assert!(said.iter().all(|line| !line.contains(&old)), "{said:?}");
}

#[tokio::test]
async fn a_line_hides_the_texts_of_the_login_a_store_that_names_the_old_token_gets_hidden() {
    let w = World::new().await;
    w.logged_in().await;
    let old = w.issued()[0].clone();
    w.refuse(&old);
    *w.vault.write_error.lock().unwrap() = Some(format!("the store near {old} is full"));
    let kind = kind();
    let opened = w.opened(&kind).await;
    let line = "the renewed login was not remembered: the store near [hidden] is full; the next start logs in again";
    assert_eq!(w.times_said(line), 1, "{:?}", w.said());
    assert!(w.said().iter().all(|line| !line.contains(&old)));
    kind.close(&opened, &w.env).await;
}

#[tokio::test]
async fn a_server_out_of_reach_a_refused_connect_and_a_second_refusal_skip_the_target() {
    let w = World::new().await;
    let closed = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    };
    let dead = format!("http://127.0.0.1:{closed}");
    w.mcp.set("oauth", json!({ "authServer": dead }));
    let error = "the browser login failed: a server of the login could not be reached";
    assert_eq!(w.open(&kind()).await.map(|_| ()), Err(error.to_owned()));
    assert_eq!(w.said(), [format!("{error}: the connection was refused")]);
    w.mcp.set("oauth", json!({ "authServer": w.auth.issuer }));

    // A fresh login that the server refuses: no second login.
    w.accept(|_| false);
    w.said.lock().unwrap().clear();
    assert_eq!(w.open(&kind()).await.map(|_| ()), Err(FAILED_REMOTE.to_owned()));
    assert_eq!(
        w.said().last().map(String::as_str),
        Some("the MCP server failed: the MCP server answered initialize with HTTP 401")
    );
    assert_eq!(w.times_said(SAY_OPEN), 1);
    assert_eq!(w.item(), Value::Null);

    // A remembered login, then a server that fails otherwise: no new login either.
    w.accept(|_| true);
    w.logged_in().await;
    w.mcp.set("status", json!(500));
    assert_eq!(w.open(&kind()).await.map(|_| ()), Err(FAILED_REMOTE.to_owned()));
    assert_eq!(w.times_said(SAY_OPEN), 0);
    w.mcp.set("status", Value::Null);

    // A remembered login refused, and the new one refused too.
    w.accept(|_| false);
    w.said.lock().unwrap().clear();
    assert_eq!(w.open(&kind()).await.map(|_| ()), Err(FAILED_REMOTE.to_owned()));
    assert_eq!(w.times_said(SAY_OPEN), 1);
}

#[tokio::test]
async fn a_list_of_tools_that_fails_skips_the_target_and_the_login_is_not_remembered() {
    let w = World::new().await;
    w.mcp.set("hang", json!(["tools/list"]));
    let mut kind = kind();
    kind.limits.connect = Duration::from_secs(2);
    assert_eq!(w.open(&kind).await.map(|_| ()), Err(FAILED_REMOTE.to_owned()));
    assert_eq!(w.opened_browser(), 1);
    assert_eq!(w.item(), Value::Null);
}

#[tokio::test]
async fn a_renewal_that_fails_without_a_refusal_skips_the_target_with_its_reason_no_browser_the_login_kept() {
    let mut w = World::new().await;
    w.logged_in().await;
    let before = w.item();
    w.auth.set("tokenStatus", json!(503));
    w.refuse(&w.issued()[0]);
    let text = format!("{NOT_RENEWED} the token address answered HTTP 503");
    for terminal in [false, true] {
        w.terminal = terminal;
        assert_eq!(w.open(&due()).await.map(|_| ()), Err(text.clone()));
        assert_eq!((w.opened_browser(), w.times_said(SAY_OPEN)), (0, 0));
        assert_eq!(w.item(), before);
    }
    // The token address works again: the next start renews, and no browser opens.
    w.auth.set("tokenStatus", Value::Null);
    let kind = due();
    let opened = w.opened(&kind).await;
    assert_eq!(w.opened_browser(), 0);
    kind.close(&opened, &w.env).await;
}

#[tokio::test]
async fn a_renewal_that_works_and_a_401_that_stays_without_a_terminal_is_not_logged_in() {
    let mut w = World::new().await;
    w.logged_in().await;
    w.accept(|_| false);
    w.terminal = false;
    assert_eq!(w.open(&due()).await.map(|_| ()), Err(NOT_LOGGED_IN.to_owned()));
    assert!(w.token_requests() >= 2);
    assert_eq!(w.opened_browser(), 0);
}

#[tokio::test]
async fn a_401_after_a_failed_renewal_while_the_start_is_stopped_says_the_stop() {
    let w = World::new().await;
    w.logged_in().await;
    w.auth.set("tokenStatus", json!(503));
    let stop = Arc::new(watch::channel(false).0);
    // The server refuses the old token, and the start is stopped as it does.
    let stopping = stop.clone();
    w.accept(move |_| {
        stopping.send_replace(true);
        false
    });
    let got = w.open_as(&due(), &w.target(json!({})), &stop).await;
    assert_eq!(got.map(|_| ()), Err(STOPPED.to_owned()));
    assert_eq!(w.times_said(SAY_OPEN), 0);
}

#[tokio::test]
async fn any_other_failure_of_the_connect_keeps_its_own_text_also_after_a_failed_renewal() {
    let w = World::new().await;
    w.logged_in().await;
    w.auth.set("tokenStatus", json!(503));
    w.mcp.set("status", json!(500));
    assert_eq!(w.open(&due()).await.map(|_| ()), Err(FAILED_REMOTE.to_owned()));
    assert_eq!(
        w.said().last().map(String::as_str),
        Some("the MCP server failed: the MCP server answered initialize with HTTP 500")
    );
    assert_eq!(w.opened_browser(), 0);
}

#[tokio::test]
async fn a_lock_of_another_live_process_runs_the_connect_out_of_time_and_the_reason_is_the_renewal() {
    let mut w = World::new().await;
    w.logged_in().await;
    let lock = format!("{}/login-default-cloudflare.json.lock", w.folder.0);
    let now = ksp_base::time::iso_string(ksp_base::time::now_ms());
    let held = format!("{} {now}\n", std::process::id());
    std::fs::write(&lock, &held).unwrap();
    let mut kind = due();
    kind.limits.login.lock_wait = Duration::from_millis(1500);
    kind.limits.connect = Duration::from_millis(500);
    w.terminal = false;
    let requests = w.mcp.requests().len();
    let text = format!("{NOT_RENEWED} the lock of the login cannot be taken");
    assert_eq!(w.open(&kind).await.map(|_| ()), Err(text));
    // The renewal still waiting ends too; nothing with a login reaches the MCP server.
    tokio::time::sleep(Duration::from_secs(2)).await;
    let after = w.mcp.requests().split_off(requests);
    assert!(after.iter().all(|request| request.header("authorization").is_none()));
    assert_eq!(std::fs::read_to_string(&lock).unwrap(), held);
}

#[tokio::test]
async fn a_remembered_login_that_the_server_refuses_leads_to_a_new_one_and_the_old_texts_stay_hidden() {
    let mut w = World::new().await;
    w.logged_in().await;
    let [access, refresh] = <[String; 2]>::try_from(w.issued()).unwrap();
    // The long token was taken back, and the short one is refused.
    w.revoke(&refresh).await;
    w.refuse(&access);
    w.terminal = false;
    assert_eq!(w.open(&kind()).await.map(|_| ()), Err(NOT_LOGGED_IN.to_owned()));
    assert_eq!(w.opened_browser(), 0);

    w.terminal = true;
    let kind = kind();
    let opened = w.opened(&kind).await;
    assert_eq!(w.opened_browser(), 1);
    let args = json!({ "issue_key": format!("{access} {refresh}") });
    let performed = w.perform_as(&kind, &opened, args, &watch::channel(false).0).await;
    assert_eq!(
        shown(&w, &kind, &opened, &performed.stdout),
        "called get_issue with {\"issue_key\":\"[hidden] [hidden]\"}"
    );
    assert_eq!(w.item()["accessToken"], json!(w.issued()[2]));
    kind.close(&opened, &w.env).await;
}

#[tokio::test]
async fn a_renewal_that_works_but_whose_token_the_server_refuses_leads_to_a_new_login_too() {
    let w = World::new().await;
    w.logged_in().await;
    let addresses = w.addresses.clone();
    w.accept(move |_| !addresses.lock().unwrap().is_empty());
    let kind = kind();
    let opened = w.opened(&kind).await;
    assert_eq!(w.opened_browser(), 1);
    // One renewal for the 401 to server/discover and one for the 401 to initialize, then the new login.
    assert_eq!(w.token_requests(), 4);
    // The end of the first login, which the open replaced, refuses nothing.
    assert_eq!(kind.refused_reason(&opened), None);
    assert_eq!(answer(&w.perform(&kind, &opened).await), called());
    assert_eq!(w.reasons(), Vec::<String>::new());
    kind.close(&opened, &w.env).await;
}

#[tokio::test]
async fn a_token_of_a_server_that_holds_a_secret_header_is_not_used() {
    let mut w = World::new().await;
    w.secrets.insert("EDGE_KEY".to_owned(), "edge-key-9f3c2a7b".to_owned());
    w.auth.set("token", json!({ "access_token": "edge-key-9f3c2a7b" }));
    let target = w.target(json!({ "secretHeaders": { "X-Key": "EDGE_KEY" } }));
    let got = w.open_as(&kind(), &target, &watch::channel(false).0).await;
    let error = got.map(|_| ()).expect_err("skipped");
    assert!(error.starts_with("the browser login failed: "), "{error}");
    assert!(!error.contains("edge-key"));
    assert!(w.said().iter().all(|line| !line.contains("edge-key")), "{:?}", w.said());
    assert!(w.mcp.requests().iter().all(|r| r.header("authorization").is_none()));
}

#[tokio::test]
async fn the_headers_of_the_target_go_with_each_request_under_the_header_of_the_login() {
    let mut w = World::new().await;
    w.secrets.insert("EDGE_KEY".to_owned(), "edge-key-9f3c2a7b".to_owned());
    let target = w.target(json!({
        "secretHeaders": { "X-Key": "EDGE_KEY" }, "headers": { "X-Team": "shop" },
    }));
    let kind = kind();
    let opened = w.open_as(&kind, &target, &watch::channel(false).0).await;
    let opened = opened.unwrap_or_else(|error| panic!("{error}: {:?}", w.said()));
    let args = json!({ "issue_key": "edge-key-9f3c2a7b" });
    let performed = w.perform_as(&kind, &opened, args, &watch::channel(false).0).await;
    assert_eq!(
        shown(&w, &kind, &opened, &performed.stdout),
        "called get_issue with {\"issue_key\":\"[hidden]\"}"
    );
    let sent = w.mcp.calls().remove(0).0;
    assert_eq!(
        (sent["x-team"].as_str(), sent["x-key"].as_str()),
        ("shop", "edge-key-9f3c2a7b")
    );
    assert_eq!(sent["authorization"], format!("Bearer {}", w.issued()[0]));
    // The first request of the discovery, which carries no login, has them too.
    let probe = w.mcp.requests().remove(0);
    assert_eq!(
        (
            probe.header("authorization"),
            probe.header("x-team"),
            probe.header("x-key")
        ),
        (None, Some("shop"), Some("edge-key-9f3c2a7b"))
    );
    kind.close(&opened, &w.env).await;
}

#[tokio::test]
async fn a_call_renews_first_when_due_a_401_renews_once_and_a_refused_renewal_ends_the_login() {
    let w = World::new().await;
    w.logged_in().await;
    let first = w.issued()[0].clone();
    let kind = due();
    let opened = w.opened(&kind).await;
    // The open renewed, as the token was due; so does the call, as a token of one hour is due within two.
    // A token that this login got itself is due at half of its life only.
    let before = w.token_requests();
    assert_eq!(answer(&w.perform(&kind, &opened).await), called());
    assert_eq!(w.token_requests(), before);
    let second = w.issued()[2].clone();
    assert_eq!(w.calls(), [format!("Bearer {second}")]);
    assert_eq!(w.item()["accessToken"], json!(second));
    assert!(!w.calls().contains(&format!("Bearer {first}")));

    // A 401 on a call: one renewal, and the call is sent once more with the new token.
    w.refuse(&second);
    assert_eq!(answer(&w.perform(&kind, &opened).await), called());
    let third = w.issued()[4].clone();
    assert_eq!(w.calls()[1..], [format!("Bearer {second}"), format!("Bearer {third}")]);

    // A refused renewal ends the login: the call gets the fixed text, and the next one sends nothing.
    w.refuse(&third);
    w.auth.set("refuse", json!(true));
    assert_eq!(answer(&w.perform(&kind, &opened).await), failed_with(&refused()));
    assert_eq!(kind.refused_reason(&opened), Some(LOGIN_ENDED));
    assert_eq!(w.reasons(), [LOGIN_ENDED]);
    assert_eq!(kind.down_message(&opened.target, "down", &opened), LOGIN_ENDED);
    let sent = w.requests();
    assert_eq!(answer(&w.perform(&kind, &opened).await), failed_with(&refused()));
    assert_eq!(w.probe(&kind, &opened).await.as_deref(), Some("down"));
    assert_eq!(w.requests(), sent);
    assert_eq!(w.reasons(), [LOGIN_ENDED]);
    assert_eq!(w.opened_browser(), 0);
    kind.close(&opened, &w.env).await;
    assert_eq!(w.requests(), sent);
}

#[tokio::test]
async fn a_renewal_refused_at_a_header_ends_the_login_and_the_request_is_not_sent() {
    let w = World::new().await;
    let kind = kind();
    w.auth.set("expiresIn", json!(2));
    let opened = w.opened(&kind).await;
    w.auth.set("refuse", json!(true));
    // A token of 2 seconds that this login got is due after 1.
    tokio::time::sleep(Duration::from_millis(1300)).await;
    let calls = w.calls().len();
    assert_eq!(answer(&w.perform(&kind, &opened).await), failed_with(&refused()));
    assert_eq!(w.reasons(), [LOGIN_ENDED]);
    assert_eq!(answer(&w.perform(&kind, &opened).await), failed_with(&refused()));
    assert_eq!(w.calls().len(), calls);
    kind.close(&opened, &w.env).await;
}

#[tokio::test]
async fn a_403_insufficient_scope_names_the_scopes_and_the_target_stays_up() {
    let w = World::new().await;
    let kind = kind();
    let opened = w.opened(&kind).await;
    let token = w.issued()[0].clone();
    w.mcp.tokens.lock().unwrap().short.insert(token);
    w.mcp.set(
        "oauth",
        json!({ "authServer": w.auth.issuer, "challenge": { "scope": "dns.read dns.write" } }),
    );
    let text =
        "the login does not allow this: the server asks for dns.read dns.write; add them to \"scopes\" and start again";
    assert_eq!(answer(&w.perform(&kind, &opened).await), failed_with(text));
    assert_eq!(kind.refused_reason(&opened), None);
    assert_eq!(w.probe(&kind, &opened).await.as_deref(), Some("up"));
    kind.close(&opened, &w.env).await;
}

/// The forms in which a result can show a token.
fn forms_of(token: &str) -> [String; 4] {
    let json = js::stringify(&token.into());
    let json = json[1..json.len() - 1].to_owned();
    let slashed = json.replace('/', "\\/");
    let signs = json
        .replace('<', "\\u003c")
        .replace('>', "\\u003e")
        .replace('&', "\\u0026");
    [token.to_owned(), json, slashed, signs]
}

#[tokio::test]
async fn a_token_renewed_for_a_call_is_hidden_in_the_result_of_that_call_in_every_form() {
    let w = World::new().await;
    w.auth.set("accessPrefix", json!("at\"\\/<&"));
    let kind = kind();
    w.auth.set("expiresIn", json!(2));
    let opened = w.opened(&kind).await;
    let echo = json!({ "issue_key": "SHOP-1", "standIn": { "echoAuthResult": true } });
    let hidden = "Bearer [hidden]\nBearer [hidden]\nBearer [hidden]\nBearer [hidden]";
    let stop = watch::channel(false).0;
    // Due: the call renews before its request.
    tokio::time::sleep(Duration::from_millis(1300)).await;
    w.auth.set("expiresIn", json!(3600));
    let first = w.perform_as(&kind, &opened, echo.clone(), &stop).await;
    assert_eq!(w.token_requests(), 2);
    // The server refuses the new token: the call renews on the 401 and sends again.
    w.refuse(&w.issued()[2]);
    let second = w.perform_as(&kind, &opened, echo, &stop).await;
    assert_eq!(w.token_requests(), 3);
    let first = shown(&w, &kind, &opened, &first.stdout);
    let second = shown(&w, &kind, &opened, &second.stdout);
    assert_eq!((first.as_str(), second.as_str()), (hidden, hidden));
    let places = w.said().join("\n") + &first + &second;
    for token in w.issued() {
        assert!(forms_of(&token).iter().all(|form| !places.contains(form)));
    }
    kind.close(&opened, &w.env).await;
}

#[tokio::test]
async fn an_error_of_the_server_that_names_the_credential_is_hidden() {
    let w = World::new().await;
    let kind = kind();
    let opened = w.opened(&kind).await;
    let args = json!({ "issue_key": "SHOP-1", "standIn": { "echoAuth": true } });
    let performed = w.perform_as(&kind, &opened, args, &watch::channel(false).0).await;
    let text = "the MCP server answered with an error: the credential [hidden] is refused";
    assert_eq!(answer(&performed), failed_with(text));
    assert!(!kind.hidden_now(&opened).is_empty());
    kind.close(&opened, &w.env).await;
}

#[tokio::test]
async fn a_401_on_the_call_sent_again_after_a_good_renewal_refuses_the_login_which_has_not_ended() {
    let w = World::new().await;
    let kind = kind();
    let opened = w.opened(&kind).await;
    w.accept(|_| false);
    assert_eq!(answer(&w.perform(&kind, &opened).await), failed_with(&refused()));
    assert_eq!(w.token_requests(), 2);
    assert_eq!(w.reasons(), [LOGIN_ENDED]);
    // The login could still renew, but nothing is sent: no call, no ping, no renewal.
    let sent = w.requests();
    let mut eager = due();
    eager.limits.ping_every = Duration::ZERO;
    assert_eq!(answer(&w.perform(&eager, &opened).await), failed_with(&refused()));
    assert_eq!(w.probe(&eager, &opened).await.as_deref(), Some("down"));
    assert_eq!(w.requests(), sent);
    kind.close(&opened, &w.env).await;
}

#[tokio::test]
async fn a_late_401_of_a_call_on_its_way_when_the_login_is_refused_sends_and_renews_nothing_more() {
    let w = World::new().await;
    let kind = Arc::new(kind());
    let opened = w.opened(&kind).await;
    w.accept(|_| false);
    // Both calls carry the first token; the answer to the first one comes after the second has refused the target.
    let stop = watch::channel(false).0;
    let slow = json!({ "issue_key": "SHOP-1", "standIn": { "delayMs": 1500 } });
    let late = w.perform_as(&kind, &opened, slow, &stop);
    let quick = async {
        while w.calls().is_empty() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        w.perform(&kind, &opened).await
    };
    let (late, quick) = tokio::join!(late, quick);
    assert_eq!(answer(&quick), failed_with(&refused()));
    assert_eq!(answer(&late), failed_with(&refused()));
    assert_eq!((w.calls().len(), w.token_requests()), (3, 2));
    kind.close(&opened, &w.env).await;
}

#[tokio::test]
async fn a_renewal_that_fails_refuses_nothing_the_401_keeps_its_answer_and_a_later_call_works() {
    let w = World::new().await;
    let mut kind = kind();
    kind.limits.ping_every = Duration::ZERO;
    let opened = w.opened(&kind).await;
    w.auth.set("tokenStatus", json!(503));
    w.refuse(&w.issued()[0]);
    assert_eq!(answer(&w.perform(&kind, &opened).await), failed_with(UNANSWERED_401));
    // A ping answered 401 is down, not refused.
    assert_eq!(w.probe(&kind, &opened).await.as_deref(), Some("down"));
    assert_eq!(
        kind.down_message(&opened.target, "down", &opened),
        "the MCP server answered server/discover with HTTP 401"
    );
    assert_eq!(kind.refused_reason(&opened), None);
    w.auth.set("tokenStatus", Value::Null);
    assert_eq!(answer(&w.perform(&kind, &opened).await), called());
    assert_eq!(w.probe(&kind, &opened).await.as_deref(), Some("up"));
    assert_eq!(w.reasons(), Vec::<String>::new());
    kind.close(&opened, &w.env).await;
}

#[tokio::test]
async fn a_stop_refuses_nothing_a_401_after_it_and_a_401_whose_renewal_it_ended() {
    let w = World::new().await;
    let kind = kind();
    // A stop before the call: the renewal on its 401 is not even tried.
    let stop = watch::channel(false).0;
    let opened = w.open_as(&kind, &w.target(json!({})), &stop).await.unwrap();
    w.refuse(&w.issued()[0]);
    stop.send_replace(true);
    assert_eq!(answer(&w.perform(&kind, &opened).await), failed_with(UNANSWERED_401));
    assert_eq!(w.token_requests(), 1);
    assert_eq!(kind.refused_reason(&opened), None);
    kind.close(&opened, &w.env).await;

    // A stop while the renewal waits for the token address.
    w.refused.lock().unwrap().clear();
    let stop = watch::channel(false).0;
    let opened = w.open_as(&kind, &w.target(json!({})), &stop).await.unwrap();
    let tokens = w.token_requests();
    w.refuse(w.item()["accessToken"].as_str().unwrap());
    w.auth.set("delayMs", json!(3000));
    let pending = w.perform(&kind, &opened);
    let stopping = async {
        while w.token_requests() == tokens {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        stop.send_replace(true);
    };
    let (performed, ()) = tokio::join!(pending, stopping);
    assert_eq!(answer(&performed), failed_with(UNANSWERED_401));
    assert_eq!(kind.refused_reason(&opened), None);
    assert_eq!(w.reasons(), Vec::<String>::new());
    kind.close(&opened, &w.env).await;
}

#[tokio::test]
async fn a_ping_answered_401_after_a_good_renewal_refuses_the_login() {
    let w = World::new().await;
    let mut kind = kind();
    kind.limits.ping_every = Duration::ZERO;
    let opened = w.opened(&kind).await;
    assert_eq!(w.probe(&kind, &opened).await.as_deref(), Some("up"));
    w.accept(|_| false);
    assert_eq!(w.probe(&kind, &opened).await.as_deref(), Some("down"));
    assert_eq!(kind.refused_reason(&opened), Some(LOGIN_ENDED));
    assert_eq!(w.reasons(), [LOGIN_ENDED]);
    let sent = w.requests();
    assert_eq!(w.probe(&kind, &opened).await.as_deref(), Some("down"));
    assert_eq!(w.requests(), sent);
    kind.close(&opened, &w.env).await;
}

#[tokio::test]
async fn a_refused_login_is_not_renewed_at_close_a_due_token_sends_nothing_not_even_the_delete() {
    // A legacy server keeps a session, so the close has a DELETE to make, whose header would renew a due login.
    let w = World::with(json!({ "era": "legacy" })).await;
    let kind = kind();
    let opened = w.opened(&kind).await;
    w.auth.set("expiresIn", json!(2));
    w.accept(|_| false);
    assert_eq!(answer(&w.perform(&kind, &opened).await), failed_with(&refused()));
    tokio::time::sleep(Duration::from_millis(1300)).await;
    let sent = w.requests();
    kind.close(&opened, &w.env).await;
    assert_eq!(w.requests(), sent);
}

#[tokio::test]
async fn a_legacy_server_gets_the_delete_of_a_login_that_is_good() {
    let w = World::with(json!({ "era": "legacy" })).await;
    let kind = kind();
    let opened = w.opened(&kind).await;
    kind.close(&opened, &w.env).await;
    let last = w.mcp.requests().pop().unwrap();
    assert_eq!(
        (last.method.as_str(), last.header("authorization")),
        ("DELETE", Some(format!("Bearer {}", w.issued()[0]).as_str()))
    );
}

/// A target with a secret header, whose ping answered 403 refuses it without any renewal.
fn with_edge_key(w: &mut World) -> Object {
    w.secrets.insert("EDGE_KEY".to_owned(), "edge-key-9f3c2a7b".to_owned());
    w.target(json!({ "secretHeaders": { "X-Key": "EDGE_KEY" } }))
}

async fn arrived(w: &World, calls: usize) {
    while w.calls().len() < calls {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

#[tokio::test]
async fn a_401_that_comes_once_the_target_is_refused_renews_nothing() {
    let mut w = World::new().await;
    let target = with_edge_key(&mut w);
    let mut kind = kind();
    kind.limits.ping_every = Duration::ZERO;
    let stop = watch::channel(false).0;
    let opened = w.open_as(&kind, &target, &stop).await.unwrap();
    // The call is refused as it arrives, and its answer comes late; meanwhile a ping refuses the target.
    w.accept(|_| false);
    let slow = json!({ "issue_key": "SHOP-1", "standIn": { "delayMs": 1500 } });
    let late = w.perform_as(&kind, &opened, slow, &stop);
    let pinged = async {
        arrived(&w, 1).await;
        w.accept(|_| true);
        w.mcp.set("status", json!(403));
        w.probe(&kind, &opened).await
    };
    let (late, pinged) = tokio::join!(late, pinged);
    assert_eq!(pinged.as_deref(), Some("down"));
    assert_eq!(kind.refused_reason(&opened), Some(TOKEN_REFUSED));
    assert_eq!(answer(&late), failed_with(&refused()));
    assert_eq!((w.calls().len(), w.token_requests()), (1, 1));
    kind.close(&opened, &w.env).await;
}

#[tokio::test]
async fn what_a_request_sends_after_the_refusal_renews_nothing_not_even_the_notice_of_a_stop() {
    // A legacy server is told of a call that was stopped, with a request of its own.
    let mut w = World::with(json!({ "era": "legacy" })).await;
    let target = with_edge_key(&mut w);
    let mut kind = kind();
    kind.limits.ping_every = Duration::ZERO;
    w.auth.set("expiresIn", json!(2));
    let opened = w.open_as(&kind, &target, &watch::channel(false).0).await.unwrap();
    let stop = watch::channel(false).0;
    let slow = json!({ "issue_key": "SHOP-1", "standIn": { "delayMs": 4000 } });
    let call = w.perform_as(&kind, &opened, slow, &stop);
    let refusing = async {
        arrived(&w, 1).await;
        w.mcp.set("status", json!(403));
        w.probe(&kind, &opened).await;
        // The token of 2 seconds is due after 1.
        tokio::time::sleep(Duration::from_millis(1300)).await;
        stop.send_replace(true);
    };
    tokio::join!(call, refusing);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(w.token_requests(), 1);
    kind.close(&opened, &w.env).await;
}

#[tokio::test]
async fn the_delete_of_a_closed_target_does_not_renew_a_due_token() {
    let w = World::with(json!({ "era": "legacy" })).await;
    let kind = kind();
    w.auth.set("expiresIn", json!(2));
    let opened = w.opened(&kind).await;
    tokio::time::sleep(Duration::from_millis(1300)).await;
    kind.close(&opened, &w.env).await;
    let last = w.mcp.requests().pop().unwrap();
    assert_eq!((last.method.as_str(), w.token_requests()), ("DELETE", 1));
}

#[tokio::test]
async fn a_stop_while_the_login_waits_for_the_browser_ends_the_open_and_nothing_is_remembered() {
    let mut w = World::new().await;
    w.follows = false;
    let stop = Arc::new(watch::channel(false).0);
    let (addresses, stopping) = (w.addresses.clone(), stop.clone());
    let stopper = tokio::spawn(async move {
        while addresses.lock().unwrap().is_empty() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        stopping.send_replace(true);
    });
    let got = tokio::time::timeout(Duration::from_secs(10), w.open_as(&kind(), &w.target(json!({})), &stop)).await;
    assert_eq!(got.expect("the open ended").map(|_| ()), Err(STOPPED.to_owned()));
    stopper.await.unwrap();
    assert_eq!((w.item(), w.token_requests()), (Value::Null, 0));
}

/// `fetch` of Node that keeps the method and the path of each request.
#[derive(Default)]
struct Asked(Mutex<Vec<String>>);

impl Fetch for Asked {
    fn fetch<'a>(&'a self, request: FetchRequest<'a>) -> Boxed<'a, Result<Reply, FetchError>> {
        let path = request.url.splitn(4, '/').nth(3).unwrap_or_default();
        self.0.lock().unwrap().push(format!("{} /{path}", request.method));
        Box::pin(async move { NodeFetch.fetch(request).await })
    }
}

#[tokio::test]
async fn every_request_of_the_login_and_of_its_server_goes_through_the_fetch_of_the_kind() {
    let w = World::new().await;
    let asked = Arc::new(Asked::default());
    let kind = McpKind::new(asked.clone());
    let opened = w.opened(&kind).await;
    kind.close(&opened, &w.env).await;
    let asked = asked.0.lock().unwrap().clone();
    for wanted in [
        "POST /mcp",
        "GET /.well-known/oauth-authorization-server",
        "POST /register",
        "POST /token",
    ] {
        assert!(asked.iter().any(|one| one == wanted), "{wanted}: {asked:?}");
    }
    assert_eq!(
        asked.iter().filter(|one| *one == "POST /mcp").count(),
        w.mcp.posts().len()
    );
}

#[tokio::test]
async fn the_lines_of_the_requests_of_start_v_hold_no_token_and_not_the_address() {
    let mut w = World::new().await;
    w.verbose = true;
    let kind = kind();
    let opened = w.opened(&kind).await;
    assert_eq!(answer(&w.perform(&kind, &opened).await), called());
    let lines: Vec<String> = w.said().into_iter().filter(|line| line.contains(" ms ")).collect();
    assert!(lines.iter().any(|line| line.contains("tools/call")), "{lines:?}");
    for line in &lines {
        assert!(!line.contains(&w.mcp.url) && !line.contains("Bearer"), "{line}");
        assert!(w.issued().iter().all(|token| !line.contains(token)), "{line}");
    }
    kind.close(&opened, &w.env).await;
}

#[tokio::test]
async fn the_project_the_scopes_and_the_port_of_the_target_go_to_the_login() {
    let mut w = World::new().await;
    w.project = Some("shop".to_owned());
    let port = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    };
    let target = w.target(json!({ "scopes": ["dns.read"], "callbackPort": port }));
    let kind = kind();
    let opened = w.open_as(&kind, &target, &watch::channel(false).0).await.unwrap();
    let address = w.addresses.lock().unwrap()[0].clone();
    assert!(address.contains("scope=dns.read"), "{address}");
    assert!(address.contains(&format!("127.0.0.1%3A{port}%2Fcallback")), "{address}");
    let items = w.vault.items.lock().unwrap().keys().cloned().collect::<Vec<_>>();
    assert_eq!(items, ["login shop/cloudflare"]);
    kind.close(&opened, &w.env).await;
}

#[tokio::test]
async fn a_run_that_may_not_use_the_browser_is_not_logged_in() {
    let mut w = World::new().await;
    w.browser = false;
    assert_eq!(w.open(&kind()).await.map(|_| ()), Err(NOT_LOGGED_IN.to_owned()));
    assert_eq!(w.opened_browser(), 0);
}

#[tokio::test]
async fn a_stop_during_the_connect_ends_it() {
    let w = World::new().await;
    // The discovery, which has no token, is answered; the connect, which has one, is not.
    w.mcp.set("hang", json!(["server/discover"]));
    let stop = Arc::new(watch::channel(false).0);
    let stopping = stop.clone();
    w.accept(move |_| {
        stopping.send_replace(true);
        true
    });
    let got = tokio::time::timeout(Duration::from_secs(10), w.open_as(&kind(), &w.target(json!({})), &stop)).await;
    assert_eq!(
        got.expect("the stop ends the connect").map(|_| ()),
        Err(STOPPED.to_owned())
    );
}
