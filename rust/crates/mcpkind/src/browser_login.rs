//! src/kinds/mcp/browser-login.js. Steps 3 to 7 of the browser login: the client id, PKCE and state, the listener on
//! 127.0.0.1 for the answer of the browser, the address shown to the owner and given to the opener, the wait for the
//! callback or a pasted address, and the trade of the code for the tokens. The code, the PKCE verifier and the tokens
//! are never shown, written or put in an error text; the state and the PKCE challenge appear only in the address shown
//! to the owner and given to the opener.

use crate::client::STOPPED;
use crate::discover::{Found, MAX_SCOPES, scopes_for};
use crate::oauth_client::{ClientError, ClientOptions, ClientRequest, client_id_for};
use crate::oauth_http::{
    AskError, AskOptions, MIN_HIDDEN, UNUSABLE, ask_json, holds_hidden, is_scope_name, login_url_problem,
};
use crate::params::search_params;
use http_body_util::Full;
use hyper::body::{Bytes, Incoming};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Method, Request, Response};
use hyper_util::rt::{TokioIo, TokioTimer};
use ksp_base::http::Fetch;
use ksp_base::http::hide::hide_secrets;
use ksp_base::traits::{Hook, OwnerTerminal, ShowAddress, Stop, Turn, Typed, stopped};
use ksp_base::{Env, Object, exec, js, paths, started, time};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::convert::Infallible;
use std::process::Stdio;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use subtle::ConstantTimeEq;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, watch};
use tokio::task::{JoinHandle, JoinSet};

/// A connection that has not sent the head of its request after this long is ended, as the server of Node does.
pub const HEADERS_LIMIT: Duration = Duration::from_secs(60);
/// The wait for the answer of the browser.
pub const WAIT_MS: Duration = Duration::from_millis(300_000);

const ANSWER_PATH: &str = "/callback";
const NO_ANSWER: &str = "no answer from the browser within 5 minutes";
const OTHER_ISSUER: &str = "the answer of the browser names another issuer";
const NOT_THE_ANSWER: &str = "that address is not the answer of this login";
const DONE_PAGE: &str = "ksproxy: the browser's part of the login is done; you can close this tab.";
const FAILED_PAGE: &str = "ksproxy: the login did not succeed; see the terminal.";
const WRONG_PAGE: &str = "ksproxy: this is not the answer this login waits for.";
const AN_ERROR: &str = "the browser answered with an error";
const NOT_GIVEN: &str = "the login address could not be given to ksproxy reconnect";
const NO_RANDOM: &str = "no random numbers from the system for the login";
/// The requests held before the wait; a further one gets 400 at once.
const MAX_HELD: usize = 16;
const MAX_ERROR: usize = 64;
/// The largest time that a `Date` of JavaScript holds.
const MAX_DATE_MS: f64 = 8.64e15;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn base64url(bytes: &[u8]) -> String {
    let text = js::base64_encode(bytes);
    let text = text.trim_end_matches('=');
    text.replace('+', "-").replace('/', "_")
}

/// The PKCE challenge of a verifier (RFC 7636, S256): base64url of its SHA-256.
pub fn challenge_of(verifier: &str) -> String {
    base64url(&Sha256::digest(verifier.as_bytes()))
}

fn random_text() -> std::io::Result<String> {
    Ok(base64url(&paths::random_bytes(32)?))
}

/// A PKCE pair. The verifier is a secret: no `Debug`.
pub struct Pkce {
    pub verifier: String,
    pub challenge: String,
}

/// A new PKCE pair: a verifier of 32 random bytes in base64url, 43 characters, and its challenge.
pub fn pkce_pair() -> std::io::Result<Pkce> {
    let verifier = random_text()?;
    let challenge = challenge_of(&verifier);
    Ok(Pkce { verifier, challenge })
}

/// A new state: 32 random bytes in base64url, 43 characters.
pub fn new_state() -> std::io::Result<String> {
    random_text()
}

/// The parameters of this login for the authorization address.
pub struct Authorize<'a> {
    pub authorization: &'a str,
    pub client_id: &'a str,
    pub redirect_uri: &'a str,
    pub challenge: &'a str,
    pub state: &'a str,
    pub resource: &'a str,
    pub scopes: &'a [String],
}

/// `application/x-www-form-urlencoded` of one name or value, as `URLSearchParams` writes it.
fn form_text(text: &str, out: &mut String) {
    for byte in text.bytes() {
        match byte {
            b' ' => out.push('+'),
            b'*' | b'-' | b'.' | b'_' => out.push(char::from(byte)),
            _ if byte.is_ascii_alphanumeric() => out.push(char::from(byte)),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
}

/// The address the owner opens: the authorization address of the server with the parameters of this login set as
/// `searchParams.set` sets them; scope only when there is one. None for an address that is none.
pub fn authorize_address(with: &Authorize<'_>) -> Option<String> {
    let href = js::url::parse(with.authorization)?.href();
    let (before, hash) = href.split_at(href.find('#').unwrap_or(href.len()));
    let (head, query) = before.split_at(before.find('?').unwrap_or(before.len()));
    // With its "?": `search_params` takes one away, and a query may itself begin with one.
    let mut params = search_params(query);
    let mut set = |name: &str, value: &str| match params.iter().position(|(known, _)| known == name) {
        Some(at) => {
            value.clone_into(&mut params[at].1);
            let mut i = 0;
            params.retain(|(known, _)| {
                i += 1;
                i - 1 <= at || known != name
            });
        }
        None => params.push((name.to_owned(), value.to_owned())),
    };
    set("response_type", "code");
    set("client_id", with.client_id);
    set("redirect_uri", with.redirect_uri);
    set("code_challenge", with.challenge);
    set("code_challenge_method", "S256");
    set("state", with.state);
    set("resource", with.resource);
    if !with.scopes.is_empty() {
        set("scope", &with.scopes.join(" "));
    }
    let mut address = format!("{head}?");
    for (i, (name, value)) in params.iter().enumerate() {
        if i > 0 {
            address.push('&');
        }
        form_text(name, &mut address);
        address.push('=');
        form_text(value, &mut address);
    }
    address.push_str(hash);
    Some(address)
}

/// Opens the address in the browser of this machine, when that is possible: `open` on macOS, `xdg-open` on a Linux
/// desktop (DISPLAY or WAYLAND_DISPLAY set and not empty); else nothing. The address is the only argument, no shell; the
/// program gets `env` as its whole environment, runs on its own and is never waited for. True when it was started.
pub fn open_browser(address: &str, env: &Env, platform: &str) -> bool {
    if login_url_problem(&Value::from(address)).is_some() {
        return false;
    }
    let set = |name: &str| env.get(name).is_some_and(|value| !value.is_empty());
    let program = match platform {
        "darwin" => "open",
        "linux" if set("DISPLAY") || set("WAYLAND_DISPLAY") => "xdg-open",
        _ => return false,
    };
    let mut command = tokio::process::Command::from(exec::command(program, env));
    command
        .arg(address)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // As `detached: true` of Node: a session of its own, so that it is not ended with ksproxy nor has its terminal.
    // SAFETY: the closure runs in the child before exec and only calls setsid, which is safe there.
    unsafe {
        command.pre_exec(|| match libc::setsid() {
            -1 => Err(std::io::Error::last_os_error()),
            _ => Ok(()),
        });
    }
    let Some(starting) = started::starting() else {
        return false;
    };
    let Ok(mut child) = started::spawn_alone(|| command.spawn()) else {
        return false;
    };
    let noted = started::Program {
        program,
        group: true,
        started_at: None,
        socket: None,
    };
    // The browser stays: ksproxy does not end it when it ends.
    starting.noted(child.id(), &noted).forget();
    // Taken when it ends, so that no dead entry stays.
    tokio::spawn(async move {
        child.wait().await.ok();
    });
    true
}

/// Two texts compared in a time that does not depend on where they differ.
fn same_text(a: &str, b: &str) -> bool {
    Sha256::digest(a.as_bytes()).ct_eq(&Sha256::digest(b.as_bytes())).into()
}

/// What this login expects of an answer.
#[derive(Clone)]
struct Expected {
    state: String,
    issuer: String,
    iss_required: bool,
}

/// The code of the answer, or why the login fails.
type Answered = Result<String, String>;

/// What an address that came back from the browser says for this login: None when it is not its answer (another origin
/// or path than the redirect address, another state, or neither a code nor an error). Nothing else of the address is
/// read before its state is the one of this login.
fn outcome_of(address: Option<js::url::Url>, redirect_uri: &str, expected: &Expected) -> Option<Answered> {
    let ours = js::url::parse(redirect_uri)?;
    let url = address.filter(|url| url.origin() == ours.origin() && url.pathname() == ours.pathname())?;
    let params = search_params(&url.search());
    let get = |name: &str| {
        params
            .iter()
            .find(|(known, _)| known == name)
            .map(|(_, value)| value.as_str())
    };
    if !same_text(get("state")?, &expected.state) {
        return None;
    }
    let other_issuer = match get("iss") {
        None => expected.iss_required,
        Some(iss) => iss != expected.issuer,
    };
    if other_issuer {
        return Some(Err(OTHER_ISSUER.to_owned()));
    }
    if let Some(error) = get("error") {
        let allowed = |c: &char| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-');
        let name: String = error.chars().filter(allowed).take(MAX_ERROR).collect();
        return Some(Err(if name.is_empty() {
            AN_ERROR.to_owned()
        } else {
            format!("the browser answered with the error {name}")
        }));
    }
    let code = get("code").filter(|code| !code.is_empty())?;
    Some(Ok(code.to_owned()))
}

enum Phase {
    /// The wait has not begun: so many requests are held.
    Held(usize),
    /// The wait is on, and nothing has answered it.
    Open(Expected),
    Over,
}

/// What the connections of the listener share with the wait.
struct Shared {
    redirect_uri: String,
    phase: Mutex<Phase>,
    /// Said once the wait began.
    begun: watch::Sender<bool>,
    answers: mpsc::UnboundedSender<Answered>,
}

impl Shared {
    /// The page for a request, and the answer of the login when this request is it.
    async fn page(&self, method: &Method, target: &str) -> (u16, &'static str, Option<Answered>) {
        let wrong = (400, WRONG_PAGE, None);
        let mut begun = self.begun.subscribe();
        {
            let mut phase = lock(&self.phase);
            if let Phase::Held(count) = &mut *phase {
                if *count >= MAX_HELD {
                    return wrong;
                }
                *count += 1;
            }
        }
        if begun.wait_for(|begun| *begun).await.is_err() {
            return wrong;
        }
        let mut phase = lock(&self.phase);
        let Phase::Open(expected) = &*phase else {
            return wrong;
        };
        if method != Method::GET {
            return wrong;
        }
        let Some(origin) = js::url::parse(&self.redirect_uri).map(|url| url.origin()) else {
            return wrong;
        };
        // The target of the request against the redirect address, as `new URL(req.url, redirectUri)` reads it.
        let address = if target.starts_with("//") || target.starts_with("/\\") {
            js::url::parse(&format!("http:{target}"))
        } else if target.starts_with('/') {
            js::url::parse(&format!("{origin}{target}"))
        } else {
            js::url::parse(target)
        };
        let Some(answered) = outcome_of(address, &self.redirect_uri, expected) else {
            return wrong;
        };
        *phase = Phase::Over;
        // The page says only what the browser's part gave: the code is not traded yet.
        let page = if answered.is_ok() { DONE_PAGE } else { FAILED_PAGE };
        (200, page, Some(answered))
    }
}

/// One connection, one request. The wait is told after the page is written, so that closing the listener then does not
/// cut the page off.
async fn serve(stream: TcpStream, shared: Arc<Shared>, headers_limit: Duration) {
    let slot = Arc::new(Mutex::new(None));
    let (held, kept) = (shared.clone(), slot.clone());
    let service = service_fn(move |request: Request<Incoming>| {
        let (shared, slot) = (held.clone(), kept.clone());
        async move {
            let target = request.uri().to_string();
            let (status, page, answered) = shared.page(request.method(), &target).await;
            *lock(&slot) = answered;
            let mut response = Response::new(Full::new(Bytes::from_static(page.as_bytes())));
            *response.status_mut() = hyper::StatusCode::from_u16(status).unwrap_or_default();
            let headers = response.headers_mut();
            headers.insert(
                "content-type",
                hyper::header::HeaderValue::from_static("text/plain; charset=utf-8"),
            );
            headers.insert("cache-control", hyper::header::HeaderValue::from_static("no-store"));
            Ok::<_, Infallible>(response)
        }
    });
    let mut server = http1::Builder::new();
    server
        .keep_alive(false)
        .timer(TokioTimer::new())
        .header_read_timeout(headers_limit);
    server.serve_connection(TokioIo::new(stream), service).await.ok();
    let answered = lock(&slot).take();
    if let Some(answered) = answered {
        shared.answers.send(answered).ok();
    }
}

/// The listener of one login, on 127.0.0.1. Dropping it ends it and every connection to it.
pub struct Listener {
    shared: Arc<Shared>,
    answers: mpsc::UnboundedReceiver<Answered>,
    accepting: JoinHandle<()>,
}

impl Drop for Listener {
    fn drop(&mut self) {
        // The set of the connections goes with the task, which ends them.
        self.accepting.abort();
    }
}

/// Listens on 127.0.0.1 only, at `port` (0 for a free one), for the answer of the browser at /callback.
pub async fn listen_for_answer(port: u16) -> Result<Listener, String> {
    listen_for_answer_within(port, HEADERS_LIMIT).await
}

/// `listen_for_answer` with its own limit for the head of a request.
pub async fn listen_for_answer_within(port: u16, headers_limit: Duration) -> Result<Listener, String> {
    let unusable = || format!("the port {port} for the answer of the browser cannot be used");
    let listener = TcpListener::bind(("127.0.0.1", port)).await.map_err(|_| unusable())?;
    let port = listener.local_addr().map_err(|_| unusable())?.port();
    let (answered, answers) = mpsc::unbounded_channel();
    let shared = Arc::new(Shared {
        redirect_uri: format!("http://127.0.0.1:{port}{ANSWER_PATH}"),
        phase: Mutex::new(Phase::Held(0)),
        begun: watch::Sender::new(false),
        answers: answered,
    });
    let served = shared.clone();
    let accepting = tokio::spawn(async move {
        let mut connections = JoinSet::new();
        loop {
            match listener.accept().await {
                Ok((stream, _)) => {
                    connections.spawn(serve(stream, served.clone(), headers_limit));
                }
                // A failed accept ends nothing: the wait goes on until its time limit.
                Err(_) => tokio::time::sleep(Duration::from_millis(50)).await,
            }
            while connections.try_join_next().is_some() {}
        }
    });
    Ok(Listener {
        shared,
        answers,
        accepting,
    })
}

/// How one wait for the answer is made.
pub struct AnswerWait<'a> {
    pub state: &'a str,
    pub issuer: &'a str,
    pub iss_required: bool,
    pub label: &'a str,
    pub stop: Option<Stop>,
    pub wait: Duration,
    /// What a note of the wait hides.
    pub hidden: &'a [String],
}

/// Asks for the pasted address until it is the answer or the question ends (a stop, Ctrl-C, the end of input). A wrong
/// address, or one too long, is said and asked again.
async fn ask_for(
    turn: &mut dyn Turn,
    prompt: &str,
    stop: Stop,
    redirect_uri: &str,
    expected: &Expected,
    hidden: &[String],
) -> Option<Answered> {
    loop {
        let typed = turn.ask(prompt, Some(stop.clone())).await;
        let text = match typed {
            Typed::Cancelled => return None,
            _ if *stop.borrow() => return None,
            Typed::Text(text) => Some(text),
            Typed::TooLong => None,
        };
        let answered = text.and_then(|text| outcome_of(js::url::parse(js::trim(&text)), redirect_uri, expected));
        if answered.is_some() {
            return answered;
        }
        turn.note(&hide_secrets(NOT_THE_ANSWER, hidden, true));
    }
}

async fn said_stop(stop: Option<Stop>) {
    match stop {
        Some(stop) => stopped(stop).await,
        None => std::future::pending().await,
    }
}

impl Listener {
    pub fn redirect_uri(&self) -> &str {
        &self.shared.redirect_uri
    }

    /// The requests held for the wait.
    pub fn held(&self) -> usize {
        match *lock(&self.shared.phase) {
            Phase::Held(count) => count,
            _ => 0,
        }
    }

    /// The code from the first GET of /callback that is the answer, or from an address pasted at `turn`; else why the
    /// login fails: what the answer said, the time limit or the stop.
    pub async fn wait(&mut self, with: &AnswerWait<'_>, turn: Option<&mut (dyn Turn + '_)>) -> Answered {
        let expected = Expected {
            state: with.state.to_owned(),
            issuer: with.issuer.to_owned(),
            iss_required: with.iss_required,
        };
        if with.stop.as_ref().is_some_and(|stop| *stop.borrow()) {
            return Err(STOPPED.to_owned());
        }
        *lock(&self.shared.phase) = Phase::Open(expected.clone());
        self.shared.begun.send_replace(true);
        let (end_question, question_stop) = watch::channel(false);
        let prompt = format!(
            "{}or paste here the address the browser ended on (hidden): ",
            with.label
        );
        let redirect_uri = self.shared.redirect_uri.clone();
        let can_ask = turn.is_some();
        let asking = async {
            match turn {
                Some(turn) => ask_for(turn, &prompt, question_stop, &redirect_uri, &expected, with.hidden).await,
                None => None,
            }
        };
        tokio::pin!(asking);
        let mut asked = !can_ask;
        let limit = tokio::time::sleep(with.wait);
        tokio::pin!(limit);
        let answered = loop {
            tokio::select! {
                biased;
                () = said_stop(with.stop.clone()) => break Err(STOPPED.to_owned()),
                // Before the answers, so that the prompt is written though one is there at the first look, as in Node,
                // where the question is asked before any request is read.
                pasted = &mut asking, if !asked => {
                    asked = true;
                    if let Some(answered) = pasted {
                        break answered;
                    }
                }
                Some(answered) = self.answers.recv() => break answered,
                () = &mut limit => break Err(NO_ANSWER.to_owned()),
            }
        };
        *lock(&self.shared.phase) = Phase::Over;
        // The question under way is ended, and its end waited for, so that the terminal is as it was.
        if !asked {
            end_question.send_replace(true);
            asking.await;
        }
        answered
    }

    /// Ends every connection and frees the port.
    pub async fn close(mut self) {
        self.accepting.abort();
        (&mut self.accepting).await.ok();
    }
}

/// The tokens of an answer of the token address. No `Debug` shows them.
pub struct Tokens {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_at: Option<String>,
    pub scope: Option<Vec<String>>,
}

impl std::fmt::Debug for Tokens {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Tokens {{ expires_at: {:?} }}", self.expires_at)
    }
}

/// `^[\x21-\x7e]+$`: a token as it may go in a header.
pub fn is_token_text(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_graphic())
}

/// The scope names of a token answer, each once, at most `MAX_SCOPES`; None when it gives no scope as a text.
fn scope_words(scope: Option<&Value>) -> Option<Vec<String>> {
    let scope = scope?.as_str()?;
    let mut names: Vec<String> = Vec::new();
    for name in scope.split(' ') {
        if names.len() == MAX_SCOPES {
            break;
        }
        if is_scope_name(name) && !names.iter().any(|known| known == name) {
            names.push(name.to_owned());
        }
    }
    Some(names)
}

/// `expires_in`: a positive safe whole number of seconds, or a text of 1 to 10 digits that does not begin with 0.
fn seconds_of(given: &Value) -> Option<f64> {
    let seconds = match given {
        Value::String(text) => {
            let digits = (1..=10).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_digit());
            text.parse::<f64>().ok().filter(|_| digits && !text.starts_with('0'))?
        }
        given => given.as_f64()?,
    };
    (seconds > 0.0 && seconds.fract() == 0.0 && seconds <= 9_007_199_254_740_991.0).then_some(seconds)
}

/// The tokens of an answer of the token address, read at `now` (milliseconds): or the text of an answer that cannot be
/// used. A token that holds a hidden text is not taken: the store would keep it.
pub fn read_tokens(body: Option<&Object>, now: i64, hidden: &[String]) -> Result<Tokens, &'static str> {
    let body = body.ok_or(UNUSABLE)?;
    let token = |value: &Value| {
        let text = value
            .as_str()
            .filter(|text| is_token_text(text) && !holds_hidden(text, hidden));
        text.map(str::to_owned).ok_or(UNUSABLE)
    };
    let access_token = token(body.get("access_token").unwrap_or(&Value::Null))?;
    let kind = body.get("token_type").and_then(Value::as_str);
    if kind.is_none_or(|kind| js::lower(kind) != "bearer") {
        return Err(UNUSABLE);
    }
    let given = |key: &str| body.get(key).filter(|value| !value.is_null());
    let refresh_token = given("refresh_token").map(token).transpose()?;
    let expires_at = given("expires_in")
        .map(|given| {
            let end = now as f64 + seconds_of(given).ok_or(UNUSABLE)? * 1000.0;
            (end.abs() <= MAX_DATE_MS)
                .then(|| time::iso_string(end as i64))
                .ok_or(UNUSABLE)
        })
        .transpose()?;
    Ok(Tokens {
        access_token,
        refresh_token,
        expires_at,
        scope: scope_words(body.get("scope")),
    })
}

/// The target of a browser login, as far as these steps read it.
pub struct LoginTarget<'a> {
    pub callback_port: Option<u16>,
    pub scopes: Option<&'a Value>,
}

/// What a browser login is made with.
pub struct Login<'a> {
    pub env: &'a Env,
    pub terminal: &'a dyn OwnerTerminal,
    pub label: &'a str,
    /// Called with the address, only when the terminal can ask.
    pub open_browser: Option<&'a Hook>,
    /// At a reconnect: gives the address to `ksproxy reconnect`, in place of the opener.
    pub show_address: Option<&'a ShowAddress>,
    pub fetch: &'a dyn Fetch,
    pub stop: Option<Stop>,
    pub say: &'a (dyn Fn(&str) + Send + Sync),
    pub wait: Duration,
    /// The values of the secret headers of the target and their forms.
    pub hidden: &'a [String],
}

/// A login that worked. No `Debug` shows the tokens.
#[derive(Debug)]
pub struct LoggedIn {
    pub tokens: Tokens,
    pub client_id: String,
    pub scopes: Vec<String>,
}

fn fail(error: impl Into<String>) -> ClientError {
    ClientError {
        error: error.into(),
        reason: None,
    }
}

fn now_ms() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
}

/// What the part with the listener gives to the trade.
struct Code {
    code: String,
    verifier: String,
    redirect_uri: String,
    client_id: String,
    scopes: Vec<String>,
}

impl Login<'_> {
    fn stopped(&self) -> bool {
        self.stop.as_ref().is_some_and(|stop| *stop.borrow())
    }

    /// The client id, the address and the wait, while the listener is open.
    async fn code(
        &self,
        target: &LoginTarget<'_>,
        found: &Found,
        listener: &mut Listener,
        turn: &mut (dyn Turn + '_),
        shown: &[String],
    ) -> Result<Code, ClientError> {
        let redirect_uri = listener.redirect_uri().to_owned();
        let request = ClientRequest {
            issuer: &found.issuer,
            redirect_uri: &redirect_uri,
            registration: found.registration.as_deref(),
        };
        let with = ClientOptions {
            env: self.env,
            fetch: self.fetch,
            stop: self.stop.clone(),
            hidden: self.hidden,
        };
        let client = client_id_for(&request, &with).await;
        if self.stopped() {
            return Err(fail(STOPPED));
        }
        let client_id = client?;
        let scopes = scopes_for(target.scopes, found);
        let pair = pkce_pair().map_err(|_| fail(NO_RANDOM))?;
        let state = new_state().map_err(|_| fail(NO_RANDOM))?;
        let authorize = Authorize {
            authorization: &found.authorization,
            client_id: &client_id,
            redirect_uri: &redirect_uri,
            challenge: &pair.challenge,
            state: &state,
            resource: &found.resource,
            scopes: &scopes,
        };
        let address = authorize_address(&authorize).ok_or_else(|| fail(UNUSABLE))?;
        (self.say)("open this address in a browser to log in:");
        turn.note(&hide_secrets(&address, shown, true));
        if let Some(show) = self.show_address {
            if !show(&address) {
                return Err(fail(NOT_GIVEN));
            }
        } else if let Some(open) = self.open_browser.filter(|_| self.terminal.can_ask()) {
            open(&address);
        }
        (self.say)("waiting for the login in the browser");
        let wait = AnswerWait {
            state: &state,
            issuer: &found.issuer,
            iss_required: found.iss_in_answer,
            label: self.label,
            stop: self.stop.clone(),
            wait: self.wait,
            hidden: shown,
        };
        let asked = self.terminal.can_ask().then_some(turn);
        let code = listener.wait(&wait, asked).await.map_err(fail)?;
        Ok(Code {
            code,
            verifier: pair.verifier,
            redirect_uri,
            client_id,
            scopes,
        })
    }
}

/// Steps 3 to 7 for a target and what `discover` found, all inside one turn of the terminal. The listener is closed
/// before the code is traded. A client id or a token that holds a hidden text is not used; every note hides the hidden
/// texts of `MIN_HIDDEN` characters or more.
pub async fn browser_login(
    target: &LoginTarget<'_>,
    found: &Found,
    login: &Login<'_>,
) -> Result<LoggedIn, ClientError> {
    let long = |text: &&String| text.chars().count() >= MIN_HIDDEN;
    let shown: Vec<String> = login.hidden.iter().filter(long).cloned().collect();
    let mut turn = login.terminal.exclusive(false).await;
    if login.stopped() {
        return Err(fail(STOPPED));
    }
    let mut listener = listen_for_answer(target.callback_port.unwrap_or(0))
        .await
        .map_err(fail)?;
    let got = login.code(target, found, &mut listener, turn.as_mut(), &shown).await;
    listener.close().await;
    let got = got?;
    let form = [
        ("grant_type", "authorization_code"),
        ("code", &got.code),
        ("redirect_uri", &got.redirect_uri),
        ("client_id", &got.client_id),
        ("code_verifier", &got.verifier),
        ("resource", &found.resource),
    ];
    let options = AskOptions {
        method: "POST",
        form: Some(form.iter().map(|(n, v)| ((*n).to_owned(), (*v).to_owned())).collect()),
        stop: login.stop.clone(),
        ..AskOptions::new(login.fetch)
    };
    let traded = ask_json(&found.token, options).await;
    if login.stopped() {
        return Err(fail(STOPPED));
    }
    let traded = traded.map_err(|AskError { error, reason }| ClientError {
        error: error.to_owned(),
        reason,
    })?;
    if !(200..=299).contains(&traded.status) {
        return Err(fail(format!(
            "the token address refused the code (HTTP {})",
            traded.status
        )));
    }
    let tokens = read_tokens(traded.body.as_ref(), now_ms(), login.hidden).map_err(fail)?;
    (login.say)("logged in");
    Ok(LoggedIn {
        tokens,
        client_id: got.client_id,
        scopes: got.scopes,
    })
}
