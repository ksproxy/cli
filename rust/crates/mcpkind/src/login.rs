//! src/kinds/mcp/login.js. The login object of a browser login: it finds the servers at every open, uses a remembered
//! login, renews it or logs in through the browser, keeps it in the encrypted store, and renews the short token, one
//! renewal at a time, also between two processes (a lock file next to the item). The access token goes only to the MCP
//! server of the target's url, the refresh token only to the token address of this open's discovery, and nothing of a
//! remembered login that is not used goes anywhere. No token is shown, written in the clear or put in an error text.

mod lock;

pub use lock::{Held, LockFailed, LockOptions, with_login_lock};

use crate::browser_login::{
    Login as BrowserLogin, LoginTarget as BrowserTarget, browser_login, is_token_text, read_tokens,
};
use crate::client::{Hidden, STOPPED};
use crate::discover::{DiscoverOptions, Found, discover};
use crate::oauth_client::{ClientError, is_client_id};
use crate::oauth_http::{AskOptions, ask_json, plain_login_hosts};
use ksp_base::checks::LOCAL_HOSTS;
use ksp_base::http::Fetch;
use ksp_base::shared::json_body_forms;
use ksp_base::traits::{Hook, OwnerTerminal, ShowAddress, Stop, Store, StoreRead};
use ksp_base::{Env, time};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use tokio::sync::watch;

pub const NOT_LOGGED_IN: &str =
    "not logged in: run ksproxy start in a terminal once, or ksproxy reconnect for this target while start runs";

const LOCK_NOT_TAKEN: &str = "the lock of the login cannot be taken";
const RENEWAL_FAILED: &str = "the renewal failed";
/// The answers of the token address that refuse the long token: the login ended.
const REFUSALS: [&str; 3] = ["invalid_grant", "invalid_client", "unauthorized_client"];
/// The names of the addresses of a login, in the order of the list that `plain_login_warning` takes.
const LOGIN_ADDRESSES: [&str; 5] = [
    "issuer",
    "authorization address",
    "token address",
    "registration address",
    "revocation address",
];

/// The limits of a login: renew so long before the short token ends, wait so long for the lock of a renewal, take over
/// a lock so old, and wait so long for the answer of the browser.
#[derive(Debug, Clone, Copy)]
pub struct LoginLimits {
    pub renew_before: Duration,
    pub lock_wait: Duration,
    pub lock_stale: Duration,
    pub login_wait: Duration,
}

impl Default for LoginLimits {
    fn default() -> LoginLimits {
        LoginLimits {
            renew_before: Duration::from_secs(60),
            lock_wait: Duration::from_secs(30),
            lock_stale: Duration::from_secs(120),
            login_wait: Duration::from_secs(300),
        }
    }
}

/// The one warning of a login whose addresses are on plain http to a host that is not this machine, naming those
/// addresses, never their host; None when there is none.
pub fn plain_login_warning(addresses: &[Value], local_hosts: &[String]) -> Option<String> {
    let plain: Vec<&str> = LOGIN_ADDRESSES
        .into_iter()
        .zip(addresses)
        .filter(|(_, address)| !plain_login_hosts(std::slice::from_ref(address), local_hosts).is_empty())
        .map(|(name, _)| name)
        .collect();
    let (last, before) = plain.split_last()?;
    let named = if before.is_empty() {
        (*last).to_owned()
    } else {
        format!("{} and {last}", before.join(", "))
    };
    Some(format!(
        "the browser login: plain http at its {named}: its tokens travel without TLS, and anyone on the way to the login server can read them; use https when the server has it"
    ))
}

/// The name of a login in the store: the project, default for none, and the target's name.
pub fn login_name(project: Option<&str>, target: &str) -> String {
    format!("{}/{target}", project.unwrap_or("default"))
}

/// The time now, in milliseconds since 1970.
pub type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;
/// A line for the terminal of the owner.
pub type Line = Arc<dyn Fn(&str) + Send + Sync>;

/// What one login holds now. The tokens are secrets: no `Debug`.
#[derive(Clone)]
struct Tokens {
    client_id: String,
    scopes: Vec<String>,
    access: String,
    refresh: Option<String>,
    expires_at: Option<String>,
}

fn time_of(text: &str) -> Option<i64> {
    time::date_ms(&Value::from(text))
}

/// The tokens of a remembered value of the shape of a login, with its url and issuer: version 1, a url and an issuer as
/// texts, a client id of the rule, a list of scope texts, two tokens as they may go in a header (no refresh token:
/// null), and expiresAt null or the text of a date.
fn well_shaped(value: &Value) -> Option<(&str, &str, Tokens)> {
    let fields = value.as_object()?;
    if fields.get("version")?.as_f64() != Some(1.0) {
        return None;
    }
    let text = |key: &str| fields.get(key).and_then(Value::as_str);
    let token = |value: &Value| value.as_str().filter(|text| is_token_text(text)).map(str::to_owned);
    let scopes = fields.get("scopes")?.as_array()?;
    let scopes = scopes
        .iter()
        .map(|name| name.as_str().map(str::to_owned))
        .collect::<Option<Vec<_>>>()?;
    let refresh = match fields.get("refreshToken")? {
        Value::Null => None,
        value => Some(token(value)?),
    };
    let expires_at = match fields.get("expiresAt")? {
        Value::Null => None,
        value => {
            let text = value.as_str()?;
            time_of(text)?;
            Some(text.to_owned())
        }
    };
    let tokens = Tokens {
        client_id: text("clientId").filter(|id| is_client_id(id))?.to_owned(),
        scopes,
        access: token(fields.get("accessToken")?)?,
        refresh,
        expires_at,
    };
    Some((text("url")?, text("issuer")?, tokens))
}

/// The target of a browser login.
pub struct LoginTarget<'a> {
    pub name: &'a str,
    pub url: &'a str,
    pub scopes: Option<&'a [Value]>,
    pub callback_port: Option<u16>,
}

/// What a login keeps of its target and of what `discover` found.
struct Place {
    url: String,
    /// The scopes the target names: a login of this target holds every one of them.
    wanted: Option<Vec<Value>>,
    found: Found,
}

impl Place {
    /// The tokens of a remembered value that is a login of this target with the server found now: the same url and
    /// issuer, compared as texts, and every scope the target names among its scopes.
    fn own(&self, value: &Value) -> Option<Tokens> {
        let (url, issuer, tokens) = well_shaped(value)?;
        let held = |name: &Value| {
            name.as_str()
                .is_some_and(|name| tokens.scopes.iter().any(|s| s == name))
        };
        let scoped = self.wanted.as_ref().is_none_or(|wanted| wanted.iter().all(held));
        (url == self.url && issuer == self.found.issuer && scoped).then_some(tokens)
    }

    /// The value kept in the store for a login.
    fn stored(&self, tokens: &Tokens) -> Value {
        json!({
            "version": 1,
            "url": self.url,
            "issuer": self.found.issuer,
            "clientId": tokens.client_id,
            "scopes": tokens.scopes,
            "accessToken": tokens.access,
            "refreshToken": tokens.refresh,
            "expiresAt": tokens.expires_at,
            "revocationAddress": self.found.revocation,
        })
    }
}

struct State {
    current: Tokens,
    /// When this login got the tokens of `current` from a token answer; None for tokens read from the store, whose
    /// lifetime is not known.
    got: Option<i64>,
    /// The login came from the store or was written there: a renewal is written under the lock.
    remembered: bool,
    /// The login is no longer the remembered one: its item is gone, or is another login. Nothing is written from then.
    detached: bool,
    /// The access token last read from the store or written to it.
    stored_access: Option<String>,
    ended: bool,
    /// Why the last renewal gave false without ending the login.
    renewal_error: Option<String>,
    /// The entry of this login is closed: no renewal starts, and the answer of one under way goes to `closed_answer`.
    closed: bool,
    /// Set while a renewal is under way; its result once it is over.
    running: Option<watch::Receiver<Option<bool>>>,
    /// Set from the start of a `remember`; true once it is over.
    remembering: Option<watch::Receiver<bool>>,
    on_ended: Vec<Hook>,
}

struct Inner {
    place: Place,
    name: String,
    store: Arc<dyn Store>,
    fetch: Arc<dyn Fetch>,
    stop: Option<Stop>,
    say: Line,
    clock: Clock,
    limits: LoginLimits,
    /// The values of the secret headers of the target and their forms: no token that holds one is used.
    header_hidden: Vec<String>,
    fresh: bool,
    hidden: Hidden,
    state: Mutex<State>,
}

/// The login of one open target. Its clones are the same login.
#[derive(Clone)]
pub struct Login(Arc<Inner>);

impl std::fmt::Debug for Login {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Login {{ fresh: {}, ended: {} }}", self.0.fresh, self.ended())
    }
}

impl Inner {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn hide(&self, tokens: &Tokens) {
        let mut hidden = self.hidden.write().unwrap_or_else(PoisonError::into_inner);
        for token in [Some(&tokens.access), tokens.refresh.as_ref()].into_iter().flatten() {
            for form in std::iter::once(token.clone()).chain(json_body_forms(&[token])) {
                if !hidden.contains(&form) {
                    hidden.push(form);
                }
            }
        }
    }

    fn take(&self, next: Tokens, got: Option<i64>) {
        self.hide(&next);
        let mut state = self.state();
        state.current = next;
        state.got = got;
    }

    fn stopped(&self) -> bool {
        self.stop.as_ref().is_some_and(|stop| *stop.borrow())
    }

    /// Whether a short token that ends at `expires_at` ends within `within`; never for one without an end.
    fn ends_within(&self, expires_at: Option<&str>, within: i64) -> bool {
        expires_at
            .and_then(time_of)
            .is_some_and(|end| end - (self.clock)() < within)
    }

    fn renew_before(&self) -> i64 {
        i64::try_from(self.limits.renew_before.as_millis()).unwrap_or(i64::MAX)
    }

    /// A renewal that failed without a refusal: the login is kept, and `renewal_error` tells why.
    fn fail(&self, reason: impl Into<String>) -> bool {
        self.state().renewal_error = Some(reason.into());
        false
    }

    /// The end of the login: each `on_ended` function is called once.
    fn end(&self) -> bool {
        let watchers = {
            let mut state = self.state();
            state.ended = true;
            std::mem::take(&mut state.on_ended)
        };
        for watcher in watchers {
            watcher(ksp_base::mcp_names::LOGIN_ENDED);
        }
        false
    }

    /// The answer of a renewal whose entry was closed while its token request was out, such as at a reconnect. The
    /// server may have taken the long token of `base` and given new ones. When a write is due and the answer gives new
    /// tokens, they are written only when the item still holds exactly the long token this renewal sent. Nothing of
    /// the answer goes into the login, nothing is said, and it gives false.
    async fn closed_answer(&self, base: &Tokens, answer: Result<crate::oauth_http::Answer, ()>, write: bool) -> bool {
        let Ok(answer) = answer else { return false };
        if !write || !(200..=299).contains(&answer.status) {
            return false;
        }
        let Ok(tokens) = read_tokens(answer.body.as_ref(), (self.clock)(), &self.header_hidden) else {
            return false;
        };
        let StoreRead::Value { value, .. } = self.store.read("login", &self.name).await else {
            return false;
        };
        if well_shaped(&value).is_some_and(|(.., item)| item.refresh == base.refresh) {
            let next = Tokens {
                access: tokens.access_token,
                refresh: tokens.refresh_token.or_else(|| base.refresh.clone()),
                expires_at: tokens.expires_at,
                ..base.clone()
            };
            // A write that fails is not said: the login is closed.
            self.store
                .write("login", &self.name, &self.place.stored(&next))
                .await
                .ok();
        }
        false
    }

    /// One renewal of the login `base` with its long token and its client id at the token address of this open.
    /// `write`: the new login is written to the store before it is used. `held`: under the lock, whether the lock is
    /// still this process's, asked just before the long token is sent; when it is not, nothing is sent.
    async fn refresh(&self, base: Tokens, write: bool, held: Option<&Held>) -> bool {
        let Some(refresh) = base.refresh.clone() else {
            return self.end();
        };
        if held.is_some_and(|held| !held.held()) {
            return self.fail(LOCK_NOT_TAKEN);
        }
        let form = [
            ("grant_type", "refresh_token"),
            ("refresh_token", &refresh),
            ("client_id", &base.client_id),
            ("resource", &self.place.found.resource),
        ];
        let options = AskOptions {
            method: "POST",
            form: Some(form.iter().map(|(n, v)| ((*n).to_owned(), (*v).to_owned())).collect()),
            stop: self.stop.clone(),
            ..AskOptions::new(self.fetch.as_ref())
        };
        let answer = ask_json(&self.place.found.token, options).await;
        if self.state().closed {
            return self.closed_answer(&base, answer.map_err(|_| ()), write).await;
        }
        let answer = match answer {
            Ok(answer) => answer,
            Err(error) => return self.fail(error.error),
        };
        let refusal = answer
            .body
            .as_ref()
            .and_then(|body| body.get("error"))
            .and_then(Value::as_str);
        if matches!(answer.status, 400 | 401) && refusal.is_some_and(|refusal| REFUSALS.contains(&refusal)) {
            return self.end();
        }
        if !(200..=299).contains(&answer.status) {
            return self.fail(format!("the token address answered HTTP {}", answer.status));
        }
        let at = (self.clock)();
        let tokens = match read_tokens(answer.body.as_ref(), at, &self.header_hidden) {
            Ok(tokens) => tokens,
            Err(error) => return self.fail(error),
        };
        let next = Tokens {
            access: tokens.access_token,
            refresh: tokens.refresh_token.or(Some(refresh)),
            expires_at: tokens.expires_at,
            ..base.clone()
        };
        self.hide(&base);
        self.hide(&next);
        if write {
            match self.store.write("login", &self.name, &self.place.stored(&next)).await {
                Ok(()) => self.state().stored_access = Some(next.access.clone()),
                Err(error) => (self.say)(&format!(
                    "the renewed login was not remembered: {error}; the next start logs in again"
                )),
            }
        }
        self.take(next, Some(at));
        true
    }

    /// From now on the login is not the remembered one: no lock, no store, and `remember` writes nothing.
    fn detach(&self) -> Tokens {
        let mut state = self.state();
        state.remembered = false;
        state.detached = true;
        state.current.clone()
    }

    /// What the renewal does with the item read again under the lock: an error of the store fails with its text; a
    /// damaged item or one of a wrong shape is replaced; one that is gone, or of another url, issuer or scopes, is no
    /// longer this login and is not written over; this login's own is renewed; one written by another process is taken,
    /// or renewed with its long token when it is about to end.
    async fn under_lock(&self, held: Held) -> bool {
        let current = self.state().current.clone();
        let item = match self.store.read("login", &self.name).await {
            StoreRead::Failed { error, damaged: false } => return self.fail(error),
            StoreRead::Failed { .. } => return self.refresh(current, true, Some(&held)).await,
            StoreRead::Missing => None,
            StoreRead::Value { value, .. } if well_shaped(&value).is_none() => {
                return self.refresh(current, true, Some(&held)).await;
            }
            StoreRead::Value { value, .. } => self.place.own(&value),
        };
        let Some(item) = item else {
            let current = self.detach();
            return self.refresh(current, false, Some(&held)).await;
        };
        let known = self.state().stored_access.clone();
        if item.access == current.access || Some(&item.access) == known.as_ref() {
            return self.refresh(current, true, Some(&held)).await;
        }
        if !self.ends_within(item.expires_at.as_deref(), self.renew_before()) {
            let access = item.access.clone();
            self.take(item, None);
            self.state().stored_access = Some(access);
            return true;
        }
        self.refresh(item, true, Some(&held)).await
    }

    /// A renewal of a remembered login, under the lock next to its item. A lock whose folder is gone is an item that is
    /// gone: the login is detached and renewed in memory with its own long token.
    async fn renew_remembered(self: &Arc<Self>) -> bool {
        let path = match self.store.item_path("login", &self.name).await {
            Ok(path) => path,
            Err(error) => return self.fail(error),
        };
        let options = LockOptions {
            wait: self.limits.lock_wait,
            stale: self.limits.lock_stale,
            stop: self.stop.clone(),
        };
        let inner = self.clone();
        let under = |held| async move { inner.under_lock(held).await };
        match with_login_lock(&format!("{path}.lock"), &options, under).await {
            Ok(done) => done,
            Err(LockFailed { gone: true, .. }) => {
                let current = self.detach();
                self.refresh(current, false, None).await
            }
            Err(failed) => self.fail(failed.error),
        }
    }

    /// A renewal waits for a `remember` that is under way, so that it renews the login as remembered.
    async fn renewal(self: Arc<Self>, remembering: Option<watch::Receiver<bool>>) -> bool {
        if let Some(mut remembering) = remembering {
            remembering.wait_for(|over| *over).await.ok();
        }
        let (remembered, current) = {
            let state = self.state();
            (state.remembered, state.current.clone())
        };
        let done = if remembered {
            self.renew_remembered().await
        } else {
            self.refresh(current, false, None).await
        };
        if done {
            self.state().renewal_error = None;
        }
        done
    }

    async fn write(&self) {
        let current = {
            let state = self.state();
            if state.remembered || state.detached || state.ended {
                return;
            }
            state.current.clone()
        };
        match self
            .store
            .write("login", &self.name, &self.place.stored(&current))
            .await
        {
            Ok(()) => {
                let mut state = self.state();
                state.stored_access = Some(current.access);
                state.remembered = true;
            }
            Err(error) => (self.say)(&format!("the login was not remembered: {error}")),
        }
    }
}

impl Login {
    fn authorization(&self) -> String {
        format!("Bearer {}", self.0.state().current.access)
    }

    /// The `Authorization` header of a request: renewed first when the current token ends within its margin.
    pub async fn header(&self) -> String {
        let (expires_at, got, refreshable) = {
            let state = self.0.state();
            let current = &state.current;
            (current.expires_at.clone(), state.got, current.refresh.is_some())
        };
        // How long before its end the token is renewed: for tokens this login got itself at most half of their
        // lifetime, so that a short-lived token is not renewed before every request.
        let lifetime = expires_at
            .as_deref()
            .and_then(time_of)
            .zip(got)
            .map(|(end, got)| (end - got) / 2);
        let margin = lifetime.map_or_else(|| self.0.renew_before(), |half| half.min(self.0.renew_before()));
        if refreshable && self.0.ends_within(expires_at.as_deref(), margin) {
            self.renew(&self.authorization()).await;
        }
        self.authorization()
    }

    /// A renewal after `sent`, the header a request carried. True when the login has a newer token now; false when the
    /// login ended, its entry was closed, a stop was asked, or the renewal failed. One at a time: a second caller gets
    /// the result of the first. A caller that gives up ends no renewal.
    pub async fn renew(&self, sent: &str) -> bool {
        let mut running = {
            let mut state = self.0.state();
            if state.ended || state.closed || self.0.stopped() {
                return false;
            }
            if sent != format!("Bearer {}", state.current.access) {
                return true;
            }
            match &state.running {
                Some(running) => running.clone(),
                None => {
                    let (over, running) = watch::channel(None);
                    state.running = Some(running.clone());
                    let inner = self.0.clone();
                    let remembering = state.remembering.clone();
                    tokio::spawn(async move {
                        // A task of its own, so that a mistake of the store is caught.
                        let renewal = tokio::spawn(inner.clone().renewal(remembering));
                        let done = renewal.await.unwrap_or_else(|_| inner.fail(RENEWAL_FAILED));
                        inner.state().running = None;
                        over.send_replace(Some(done));
                    });
                    running
                }
            }
        };
        let over = running.wait_for(Option::is_some).await;
        over.is_ok_and(|done| *done == Some(true))
    }

    /// Writes a login made in the browser by this open, after the renewal that is under way, with its current tokens.
    pub async fn remember(&self) {
        let (over, before) = {
            let mut state = self.0.state();
            let (over, remembering) = watch::channel(false);
            state.remembering = Some(remembering);
            (over, state.running.clone())
        };
        let inner = self.0.clone();
        let written = tokio::spawn(async move {
            if let Some(mut before) = before {
                before.wait_for(Option::is_some).await.ok();
            }
            inner.write().await;
            over.send_replace(true);
        });
        written.await.ok();
    }

    /// `watcher` is told the reason once the login ends, at once when it has.
    pub fn on_ended(&self, watcher: Hook) {
        {
            let mut state = self.0.state();
            if !state.ended {
                state.on_ended.push(watcher);
                return;
            }
        }
        watcher(ksp_base::mcp_names::LOGIN_ENDED);
    }

    pub fn ended(&self) -> bool {
        self.0.state().ended
    }

    pub fn renewal_error(&self) -> Option<String> {
        self.0.state().renewal_error.clone()
    }

    /// Made in the browser by this open.
    pub fn fresh(&self) -> bool {
        self.0.fresh
    }

    /// The entry of this login is closed.
    pub fn close(&self) {
        self.0.state().closed = true;
    }

    /// Every token the login holds or held, with its forms; the list the caller hides, which grows.
    pub fn hidden(&self) -> Hidden {
        self.0.hidden.clone()
    }
}

/// What a login is opened with.
pub struct OpenLogin<'a> {
    pub env: &'a Env,
    pub store: Arc<dyn Store>,
    pub terminal: &'a dyn OwnerTerminal,
    pub label: &'a str,
    pub project: Option<&'a str>,
    /// A browser login may run.
    pub browser: bool,
    pub open_browser: Option<&'a Hook>,
    pub show_address: Option<&'a ShowAddress>,
    pub fetch: Arc<dyn Fetch>,
    pub stop: Option<Stop>,
    pub say: Line,
    pub clock: Clock,
    pub limits: LoginLimits,
    /// The hosts of this machine, to which plain http is not said.
    pub local_hosts: Vec<String>,
    pub ignore_remembered: bool,
    /// The target's own headers, which go with the first request of `discover` only.
    pub server_headers: &'a [(String, String)],
    /// The values of the secret headers of the target and their forms.
    pub hidden: &'a [String],
    /// The list of texts that the caller hides: the login adds each token it holds, with its forms.
    pub shown: Hidden,
}

impl OpenLogin<'_> {
    pub fn default_local_hosts() -> Vec<String> {
        LOCAL_HOSTS.map(str::to_owned).to_vec()
    }
}

fn fail(error: impl Into<String>) -> ClientError {
    ClientError {
        error: error.into(),
        reason: None,
    }
}

fn failed(error: &str, reason: Option<&'static str>) -> ClientError {
    ClientError {
        error: format!("the browser login failed: {error}"),
        reason,
    }
}

/// Opens the login of an oauth target. Steps 1 and 2 run first, at every open, and the plain http addresses of the
/// login off this machine are said in a line. A remembered login of this url, issuer and scopes is used, renewed first
/// when its short token is about to end; one whose renewal is refused, one that is about to end without a refresh
/// token, a damaged one, or none needs a login in the browser.
pub async fn open_login(target: &LoginTarget<'_>, with: &OpenLogin<'_>) -> Result<Login, ClientError> {
    let options = DiscoverOptions {
        fetch: with.fetch.as_ref(),
        stop: with.stop.clone(),
        server_headers: with.server_headers,
        hidden: with.hidden,
    };
    let found = discover(target.url, &options).await;
    let stopped = || with.stop.as_ref().is_some_and(|stop| *stop.borrow());
    if stopped() {
        return Err(fail(STOPPED));
    }
    let found = found.map_err(|error| failed(error.error, error.reason))?;
    let optional = |address: &Option<String>| address.clone().map_or(Value::Null, Value::from);
    let addresses = [
        Value::from(found.issuer.clone()),
        found.authorization.clone().into(),
        found.token.clone().into(),
        optional(&found.registration),
        optional(&found.revocation),
    ];
    if let Some(warning) = plain_login_warning(&addresses, &with.local_hosts) {
        (with.say)(&warning);
    }
    let name = login_name(with.project, target.name);
    let make = |found: Found, current: Tokens, fresh: bool, got: Option<i64>| {
        let remembered = !fresh;
        let state = State {
            stored_access: remembered.then(|| current.access.clone()),
            current: current.clone(),
            got,
            remembered,
            detached: false,
            ended: false,
            renewal_error: None,
            closed: false,
            running: None,
            remembering: None,
            on_ended: Vec::new(),
        };
        let inner = Inner {
            place: Place {
                url: target.url.to_owned(),
                wanted: target.scopes.map(<[Value]>::to_vec),
                found,
            },
            name: name.clone(),
            store: with.store.clone(),
            fetch: with.fetch.clone(),
            stop: with.stop.clone(),
            say: with.say.clone(),
            clock: with.clock.clone(),
            limits: with.limits,
            header_hidden: with.hidden.to_vec(),
            fresh,
            hidden: with.shown.clone(),
            state: Mutex::new(state),
        };
        inner.hide(&current);
        Login(Arc::new(inner))
    };
    if !with.ignore_remembered {
        let value = match with.store.read("login", &name).await {
            StoreRead::Failed { error, damaged: false } => return Err(fail(error)),
            StoreRead::Value { value, .. } => Some(value),
            StoreRead::Missing | StoreRead::Failed { .. } => None,
        };
        let place = Place {
            url: target.url.to_owned(),
            wanted: target.scopes.map(<[Value]>::to_vec),
            found: found.clone(),
        };
        if let Some(tokens) = value.and_then(|value| place.own(&value)) {
            let login = make(found.clone(), tokens.clone(), false, None);
            let lone = tokens.refresh.is_none();
            let due = login
                .0
                .ends_within(tokens.expires_at.as_deref(), login.0.renew_before());
            if !(lone && due) {
                login.header().await;
                if !login.ended() {
                    return Ok(login);
                }
            }
        }
    }
    if !with.browser || (with.show_address.is_none() && !with.terminal.can_ask()) {
        return Err(fail(NOT_LOGGED_IN));
    }
    let scopes = target.scopes.map(|scopes| Value::Array(scopes.to_vec()));
    let browser_target = BrowserTarget {
        callback_port: target.callback_port,
        scopes: scopes.as_ref(),
    };
    let say = |text: &str| (with.say)(text);
    let browser = BrowserLogin {
        env: with.env,
        terminal: with.terminal,
        label: with.label,
        open_browser: with.open_browser,
        show_address: with.show_address,
        fetch: with.fetch.as_ref(),
        stop: with.stop.clone(),
        say: &say,
        wait: with.limits.login_wait,
        hidden: with.hidden,
    };
    let done = browser_login(&browser_target, &found, &browser)
        .await
        .map_err(|error| {
            if error.error == STOPPED {
                error
            } else {
                failed(&error.error, error.reason)
            }
        })?;
    let tokens = Tokens {
        client_id: done.client_id,
        scopes: done.scopes,
        access: done.tokens.access_token,
        refresh: done.tokens.refresh_token,
        expires_at: done.tokens.expires_at,
    };
    let got = (with.clock)();
    Ok(make(found, tokens, true, Some(got)))
}
