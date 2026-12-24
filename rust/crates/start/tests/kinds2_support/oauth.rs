//! What the cases of the browser login share: the MCP server and its authorization server on 127.0.0.1, the folders,
//! the store of the keychain stand-ins, the browser, and a start of them.

#![allow(dead_code)]

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use ksp_base::http::{Fetch, FetchError, FetchRequest, Reply};
use ksp_base::traits::{Boxed, Kinds, StoreRead};
use ksp_base::{Env, js, paths};
use ksp_mcpkind::kind::McpKind;
use ksp_secrets::vault_access::{Numbers, Settings, VaultAccess};
use ksp_start::start::{Host, StartOptions};
use serde_json::{Value, json};

use crate::auth::AuthServer;
use crate::http::Loopback;
use crate::mcp_http::McpHttp;
use crate::said_support::call;
use crate::session::{self, Running, World};
use crate::tty::Tty;

pub const SAY_OPEN: &str = "open this address in a browser to log in:";
pub const SAY_WAIT: &str = "waiting for the login in the browser";
pub const PASTE: &str = "or paste here the address the browser ended on (hidden): ";
pub const REFUSED: &str = "the target cloudflare is not available: its login must be renewed by the owner";
pub const NOT_LOGGED_IN: &str =
    "not logged in: run ksproxy start in a terminal once, or ksproxy reconnect for this target while start runs";
pub const NOT_RENEWED: &str = "the login could not be renewed:";
pub const ENDED: &str = "the login ended: log in again";
pub const TWO_HOURS: Duration = Duration::from_secs(2 * 3600);

pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn tools() -> Value {
    json!([{"name": "get_issue", "description": "Get one issue", "inputSchema": {"type": "object",
        "properties": {"issue_key": {"type": "string"}, "standIn": {"type": "object"}}}}])
}

/// `loopbackFetch`, which may be told that one address is out of reach.
#[derive(Default)]
pub struct Rigged {
    pub inner: Loopback,
    pub out_of_reach: Mutex<Option<String>>,
    /// While set, no request goes out until it is true.
    pub held: Mutex<Option<Arc<AtomicBool>>>,
}

impl Fetch for Rigged {
    fn fetch<'a>(&'a self, request: FetchRequest<'a>) -> Boxed<'a, Result<Reply, FetchError>> {
        if lock(&self.out_of_reach).as_deref() == Some(request.url) {
            return Box::pin(async { Err(FetchError::default()) });
        }
        let held = lock(&self.held).clone();
        Box::pin(async move {
            while held.as_ref().is_some_and(|go| !go.load(Ordering::SeqCst)) {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            self.inner.fetch(request).await
        })
    }
}

pub struct Oauth {
    pub world: World,
    pub auth: AuthServer,
    pub mcp: McpHttp,
    pub refused: Arc<Mutex<HashSet<String>>>,
    /// While set, the MCP server takes no token until it is true.
    pub accepting: Arc<Mutex<Option<Arc<AtomicBool>>>>,
    pub fetch: Arc<Rigged>,
    /// Each address that a browser was given.
    pub opened: Arc<Mutex<Vec<String>>>,
}

/// How a start of the cases differs from the usual one.
pub struct How {
    pub terminal: bool,
    /// The browser of the case does nothing.
    pub plays: bool,
    pub options: StartOptions,
    pub renew_before: Option<Duration>,
    pub adjust: fn(&mut McpKind),
}

impl Default for How {
    fn default() -> How {
        How {
            terminal: true,
            plays: true,
            options: StartOptions {
                all: true,
                ..StartOptions::default()
            },
            renew_before: None,
            adjust: |_| {},
        }
    }
}

/// The MCP server, which takes a token that the authorization server gave.
pub async fn server_of(auth: &AuthServer, refused: &Arc<Mutex<HashSet<String>>>, more: Value) -> McpHttp {
    let mut options = json!({"tools": tools(), "oauth": {"authServer": auth.issuer}});
    for (key, value) in more.as_object().cloned().unwrap_or_default() {
        options[&key] = value;
    }
    let server = McpHttp::new(options).await;
    let (given, not) = (auth.giver(), refused.clone());
    lock(&server.tokens).accept = Some(Box::new(move |token: &str| {
        given().iter().any(|one| one == token) && !lock(&not).contains(token)
    }));
    server
}

pub async fn oauth(targets: &[&str]) -> Oauth {
    let auth = AuthServer::new(json!({})).await;
    let refused = Arc::default();
    let mcp = server_of(&auth, &refused, json!({})).await;
    let mut world = crate::said_support::world(json!({"ssh": []}));
    let stand = |name: &str| format!("{}/../secrets/tests/cases/{name}", env!("CARGO_MANIFEST_DIR"));
    for (name, value) in [
        ("KSPROXY_SECRET_TOOL", stand("fake-secret-tool.sh")),
        ("KSPROXY_SECURITY", stand("fake-security.sh")),
        ("FAKE_KEYCHAIN", world.folder.at("keychain")),
        ("DBUS_SESSION_BUS_ADDRESS", "unix:path=/run/user/1000/bus".to_owned()),
    ] {
        world.env.insert(name.into(), value);
    }
    std::fs::create_dir_all(world.folder.at("keychain")).expect("the folder");
    let oauth = Oauth {
        world,
        auth,
        mcp,
        refused,
        accepting: Arc::default(),
        fetch: Arc::default(),
        opened: Arc::default(),
    };
    let list: Vec<Value> = targets.iter().map(|name| oauth.target(name, json!({}))).collect();
    oauth.inventory(None, &json!({"mcp": list}));
    oauth
}

/// The browser: it follows the redirect of the authorization server back to ksproxy.
pub fn play(address: &str) {
    tokio::spawn(crate::owner::follow(address.to_owned()));
}

impl Oauth {
    pub fn env(&self) -> &Env {
        &self.world.env
    }

    pub fn target(&self, name: &str, more: Value) -> Value {
        let mut target = json!({"name": name, "url": self.mcp.url, "login": "oauth", "allow": ["get_issue"]});
        for (key, value) in more.as_object().cloned().unwrap_or_default() {
            target[&key] = value;
        }
        target
    }

    pub fn inventory(&self, project: Option<&str>, value: &Value) {
        let file = match project {
            None => self.world.folder.at("c/inventory.json"),
            Some(project) => {
                let folder = self.world.folder.at("c/projects");
                paths::ensure_dir(&folder).expect("the folder");
                format!("{folder}/{project}.json")
            }
        };
        std::fs::write(file, js::stringify(value)).expect("written");
    }

    /// The kinds, with this mcp kind: every request of it goes to 127.0.0.1.
    pub fn kinds(&self, renew_before: Option<Duration>, adjust: fn(&mut McpKind)) -> Arc<Kinds> {
        let mut kinds = ksp_kinds::all();
        kinds.0.retain(|kind| kind.names().key != "mcp");
        let mut mcp = McpKind::new(self.fetch.clone());
        if let Some(time) = renew_before {
            mcp.limits.login.renew_before = time;
        }
        adjust(&mut mcp);
        kinds.0.push(Arc::new(mcp));
        Arc::new(kinds)
    }

    /// The hook of the browser of a start.
    pub fn browser(&self, plays: bool) -> ksp_base::traits::Hook {
        let opened = self.opened.clone();
        Arc::new(move |address: &str| {
            lock(&opened).push(address.to_owned());
            if plays {
                play(address);
            }
        })
    }

    pub fn start(&self, how: How) -> Running {
        self.start_with(how, |_| {})
    }

    pub fn start_with(&self, how: How, more: impl FnOnce(&mut Host)) -> Running {
        let kinds = self.kinds(how.renew_before, how.adjust);
        let browser = self.browser(how.plays);
        session::run(self.env(), how.options, move |host| {
            host.kinds = kinds;
            host.limits.follow = Duration::from_millis(50);
            host.limits.opening_ms = 600_000;
            host.hooks.open_browser = Some(browser);
            if how.terminal {
                let tty = Tty::new(true);
                host.terminal = Some(tty.terminal(host.io.stderr.clone(), host.signals.clone()));
            }
            more(host);
        })
    }

    pub fn opened(&self) -> Vec<String> {
        lock(&self.opened).clone()
    }

    /// The store of the run, as another command of the owner sees it.
    pub fn vault(&self) -> VaultAccess {
        let tty = Tty::new(false);
        let err: Arc<crate::support::Kept> = Arc::default();
        let signals = ksp_start::signals::ProcessSignals::listen().expect("listen");
        let settings = Settings {
            platform: if cfg!(target_os = "macos") { "darwin" } else { "linux" },
            scrypt: Numbers { n: 1024, r: 8, p: 1 },
            ..Settings::default()
        };
        VaultAccess::with(self.env().clone(), tty.terminal(err, signals), settings).expect("a store")
    }

    pub async fn item(&self, name: &str) -> Option<Value> {
        match self.vault().read("login", name).await {
            StoreRead::Value { value, .. } => Some(value),
            StoreRead::Missing => None,
            StoreRead::Failed { error, .. } => panic!("{error}"),
        }
    }

    /// Every token and secret given out.
    pub fn issued(&self) -> Vec<String> {
        self.auth.given()
    }

    /// The grants of the requests at the token address.
    pub fn grants(&self) -> Vec<String> {
        let got = self.auth.server.got().into_iter().filter(|got| got.path == "/token");
        got.map(|got| {
            let mut fields = got.body.split('&').filter_map(|pair| pair.split_once('='));
            let grant = fields.find(|(name, _)| *name == "grant_type");
            grant.map(|(_, value)| value.to_owned()).unwrap_or_default()
        })
        .collect()
    }

    /// The Authorization header of each call of a tool.
    pub fn sent(&self) -> Vec<String> {
        let calls = self.mcp.calls().into_iter();
        calls
            .map(|(headers, _)| headers.get("authorization").cloned().unwrap_or_default())
            .collect()
    }

    /// The refresh token is taken back at the authorization server.
    pub async fn revoke(&self, token: &str) {
        let url = format!("{}/revoke", self.auth.base);
        let body = format!("token={}", js::encode_form(token));
        let headers = [(
            "content-type".to_owned(),
            "application/x-www-form-urlencoded".to_owned(),
        )];
        let reply = Loopback::default()
            .fetch(FetchRequest {
                method: "POST",
                url: &url,
                headers: &headers,
                body: Some(body.as_bytes()),
            })
            .await;
        assert!(reply.is_ok(), "revoked");
    }

    pub fn refuse(&self, token: &str) {
        lock(&self.refused).insert(token.to_owned());
    }

    pub async fn call(&self, arguments: Value) -> (bool, String) {
        let kinds = self.kinds(None, |_| {});
        let args = json!({"target": "cloudflare", "tool": "get_issue", "arguments": arguments});
        call(self.env(), &kinds, "mcp_call", args).await
    }

    /// A first start that logs in, then stops: the login is remembered.
    pub async fn logged_in(&self) {
        let run = self.start(How::default());
        run.ready().await;
        let (code, _, err) = run.stop().await;
        assert_eq!(code, Ok(0), "{err}");
        assert!(self.item("default/cloudflare").await.is_some());
    }
}
