//! The kind `mcp` (src/kinds/mcp/index.js): an MCP server that ksproxy start runs (command, over stdio) or reaches
//! (url, over HTTP) with the credential it holds. open starts it, lists its tools and keeps the live client in the opened
//! entry; perform calls one tool through it. The server's stderr never reaches the audit log: its last lines go to the
//! terminal through `say`, every secret of the target hidden first.

use crate::activity::activity_of;
use crate::answer::{AnswerCtx, answer_of};
use crate::client::{
    CallOptions, Client, ConnectError, End, Headers, Hidden, HttpError, HttpOptions, MAX_LIST_BYTES, MAX_MESSAGE_BYTES,
    MAX_TOOLS, OnUnauthorized, Outcome, STOPPED, StdioOptions, WaitOptions, connect_http, connect_stdio, end_text,
};
use crate::export::{
    Exported, Index, Listed, TOOLS_FILE, ToolsEntry, export_tools, fit_tools, index_tools, tools_file_text,
};
use crate::index;
use crate::login::{Line, Login, LoginLimits, LoginTarget, NOT_LOGGED_IN, OpenLogin, open_login};
use crate::rules::{allowing_rule, blocked_call, read_call};
use ksp_base::checks::{Checked, address_hidden};
use ksp_base::command::{resolve_program, work_root};
use ksp_base::http::auth::{Auth, auth_header, extra_headers};
use ksp_base::http::hide::hide_secrets;
use ksp_base::http::{Fetch, NodeFetch};
use ksp_base::mcp_names::{LOGIN_ENDED, TOKEN_REFUSED, refused_text};
use ksp_base::session::process_start_time;
use ksp_base::text::clip;
use ksp_base::traits::{
    Boxed, CallCtx, CheckCtx, Checkup, CloseLimit, Decided, Detail, Hook, Kind, LoginCtx, Names, OpenCtx, OpenFailed,
    Opened, Performed, RecordCtx, Say, Secrets, SessionFile, Stop, Tool, ValidateCtx,
};
use ksp_base::{Env, Object, js, time};
use serde_json::{Value, json};
use std::ffi::{CString, OsString};
use std::os::unix::ffi::OsStringExt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock};
use std::time::Duration;
use tokio::time::Instant;

const FAILED: &str = "the MCP server failed; its last lines are in the start terminal";
const UNREACHED: &str = "the MCP server could not be reached; the reason is in the start terminal";
const NO_FOLDER: &str = "could not make the private folder of the MCP server";
const FOLDER_PREFIX: &str = "mcp-";
const TAIL_LINES: usize = 20;

/// The time limits, the line limit and the limit of all the pages of tools/list. Tests may lower them.
#[derive(Debug, Clone)]
pub struct Limits {
    pub start: Duration,
    pub connect: Duration,
    pub probe: Duration,
    pub ping_every: Duration,
    pub max_message_bytes: usize,
    pub max_list_bytes: usize,
    /// The limits of a browser login.
    pub login: LoginLimits,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            start: Duration::from_secs(120),
            connect: Duration::from_secs(30),
            probe: Duration::from_secs(10),
            ping_every: Duration::from_secs(300),
            max_message_bytes: MAX_MESSAGE_BYTES,
            max_list_bytes: MAX_LIST_BYTES,
            login: LoginLimits::default(),
        }
    }
}

/// The kind `mcp`.
pub struct McpKind {
    pub limits: Limits,
    /// Every request of a remote target.
    fetch: Arc<dyn Fetch>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The private working folder of a local server, removed when it is dropped. One that cannot be removed is left.
struct Folder(String);

impl Folder {
    fn new(env: &Env) -> std::io::Result<Folder> {
        let root = work_root(env)?;
        let template = CString::new(format!("{root}/{FOLDER_PREFIX}XXXXXX")).map_err(std::io::Error::other)?;
        let mut name = template.into_bytes_with_nul();
        // SAFETY: the template is a NUL-terminated string that ends in six X, which mkdtemp writes over.
        if unsafe { libc::mkdtemp(name.as_mut_ptr().cast()) }.is_null() {
            return Err(std::io::Error::last_os_error());
        }
        name.pop();
        // Removed also when its mode cannot be set. The mode of mkdtemp is what the umask leaves of 0700.
        let folder = Folder(OsString::from_vec(name).to_string_lossy().into_owned());
        std::fs::set_permissions(&folder.0, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
        Ok(folder)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

/// The refusal of a target, once: set, and the `on_refused` of the open is told the reason.
#[derive(Default)]
struct Refusal {
    reason: Mutex<Option<&'static str>>,
    told: Option<Hook>,
}

impl Refusal {
    fn get(&self) -> Option<&'static str> {
        *lock(&self.reason)
    }

    fn refuse(&self, reason: &'static str) {
        {
            let mut known = lock(&self.reason);
            if known.is_some() {
                return;
            }
            *known = Some(reason);
        }
        if let Some(told) = &self.told {
            told(reason);
        }
    }
}

/// The last health check of a remote target.
struct Ping {
    at: Instant,
    state: &'static str,
    /// The step sent and the HTTP status of its answer, read for the reason of a down target.
    step: &'static str,
    status: Option<f64>,
}

/// What an opened target holds. `client` is dropped before `folder`: the server is killed, then its folder goes.
struct Live {
    client: Client,
    folder: Mutex<Option<Folder>>,
    say: Say,
    hidden: Hidden,
    listed: Index,
    listed_count: usize,
    exported: Vec<Exported>,
    tool_names: Mutex<Vec<String>>,
    /// A tools file holds its list already: it keeps the tools it has.
    written: AtomicBool,
    ended: Mutex<Option<End>>,
    closing: AtomicBool,
    ping: Mutex<Ping>,
    refusal: Arc<Refusal>,
    /// The browser login of an oauth target.
    login: Option<Login>,
    /// The stop of the open.
    stop: Stop,
}

fn live_of(opened: &Opened) -> Option<&Live> {
    opened.held.as_ref()?.downcast_ref()
}

fn name_of(target: &Object) -> &str {
    target.get("name").and_then(Value::as_str).unwrap_or_default()
}

fn text<'a>(target: &'a Object, key: &str) -> &'a str {
    target.get(key).and_then(Value::as_str).unwrap_or_default()
}

fn seconds_of(target: &Object) -> f64 {
    target.get("timeoutSeconds").and_then(Value::as_f64).unwrap_or(60.0)
}

fn auth_of(target: &Object) -> Option<Auth> {
    match text(target, "login") {
        "token" => Auth::of(&json!({ "bearerEnv": text(target, "tokenEnv") })),
        "basic" => {
            Auth::of(&json!({ "basicUserEnv": text(target, "userEnv"), "basicPasswordEnv": text(target, "tokenEnv") }))
        }
        _ => None,
    }
}

/// The values of the variables the target names, in its order.
fn pairs(target: &Object, secrets: &Env) -> Vec<(String, String)> {
    let named = index::secrets(target).env.into_iter();
    named
        .filter_map(|name| {
            let value = secrets.get(&name)?.clone();
            Some((name, value))
        })
        .collect()
}

/// Every text to hide for a target while it opens and in its answers: the secrets, their forms, and for a remote server
/// what of its address looks like a secret.
fn hidden_of(target: &Object, secrets: &Env) -> Vec<String> {
    let pairs = pairs(target, secrets);
    let mut hidden: Vec<String> = pairs.iter().map(|(_, value)| value.clone()).collect();
    hidden.extend(index::hidden_forms(target, &pairs));
    if let Some(url) = target.get("url").and_then(Value::as_str) {
        hidden.extend(address_hidden(url));
    }
    hidden
}

/// The target's own headers: `headers`, then `secretHeaders` with the values of their variables.
fn own_headers(target: &Object, secrets: &Env) -> Vec<(String, String)> {
    let pairs = pairs(target, secrets);
    let of = |key: &str| -> Vec<(String, String)> {
        let fields = target.get(key).and_then(Value::as_object).into_iter().flatten();
        fields
            .filter_map(|(name, value)| Some((name.clone(), value.as_str()?.to_owned())))
            .collect()
    };
    fn refs(list: &[(String, String)]) -> Vec<(&str, &str)> {
        list.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect()
    }
    extra_headers(&refs(&of("headers")), &refs(&of("secretHeaders")), &refs(&pairs))
}

fn set_header(headers: &mut Vec<(String, String)>, name: String, value: String) {
    headers.retain(|(known, _)| !known.eq_ignore_ascii_case(&name));
    headers.push((name, value));
}

/// The headers of one request of a remote target; none once it is refused, so that nothing more leaves the process.
fn headers_of(target: &Object, secrets: &Env, refusal: Arc<Refusal>) -> Headers {
    let pairs = pairs(target, secrets);
    let refs: Vec<(&str, &str)> = pairs.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
    let mut headers = own_headers(target, secrets);
    for (name, value) in auth_header(auth_of(target).as_ref(), &refs) {
        set_header(&mut headers, name, value);
    }
    Arc::new(move || {
        let answer = if refusal.get().is_some() {
            Err(())
        } else {
            Ok(headers.clone())
        };
        Box::pin(async move { answer })
    })
}

/// The headers of one request of an oauth target: its own, and over them the header of the login, which may renew
/// first. None once the login ended or the target is refused, also when that happened during the renewal.
fn login_headers(own: Vec<(String, String)>, login: Login, refusal: Arc<Refusal>) -> Headers {
    Arc::new(move || {
        let (mut headers, login, refusal) = (own.clone(), login.clone(), refusal.clone());
        Box::pin(async move {
            if refusal.get().is_some() {
                return Err(());
            }
            let authorization = login.header().await;
            if login.ended() || refusal.get().is_some() {
                return Err(());
            }
            set_header(&mut headers, "Authorization".to_owned(), authorization);
            Ok(headers)
        })
    })
}

/// One renewal on a 401 to a request that carried `sent`; none once the target is refused.
fn on_unauthorized(login: Login, refusal: Arc<Refusal>) -> OnUnauthorized {
    Arc::new(move |sent: Option<String>| {
        let (login, refused) = (login.clone(), refusal.get().is_some());
        Box::pin(async move { !refused && login.renew(&sent.unwrap_or_default()).await })
    })
}

/// A failed start: a fixed text for the SKIPPED line, which goes to the log; the reason and the last lines of stderr,
/// hidden, go to the terminal only. A stop asked meanwhile says nothing more.
struct Failure<'a> {
    stop: &'a Stop,
    say: &'a Say,
    hidden: &'a [String],
    local: bool,
    /// A target with secretHeaders: an open answered 401 or 403 is refused, not out of reach.
    secret: bool,
}

impl Failure<'_> {
    fn of(&self, message: &str, status: Option<f64>, tail: &[String]) -> OpenFailed {
        if *self.stop.borrow() {
            return STOPPED.to_owned().into();
        }
        let said = hide_secrets(message, self.hidden, true);
        (self.say)(&format!("the MCP server failed: {said}"), false);
        for line in index::tail_lines(tail, self.hidden) {
            (self.say)(&format!("stderr: {line}"), true);
        }
        if self.secret && matches!(status, Some(401.0 | 403.0)) {
            let status = js::number_text(status.unwrap_or_default());
            return format!("the server refused the credential (HTTP {status})").into();
        }
        (if self.local { FAILED } else { UNREACHED }).to_owned().into()
    }

    fn error(&self, error: &ConnectError) -> OpenFailed {
        self.of(&error.message, error.status, &error.stderr_tail(TAIL_LINES))
    }
}

/// What `perform` makes of an outcome. The call that meets a refusal gets the fixed text: a 401 that is a refusal
/// refuses the target, and a request that was not sent once the target is refused had no header made. Every other
/// outcome keeps its answer, also when another call refused the target meanwhile.
fn after_call(
    target: &Object,
    refusal: &Refusal,
    live: Option<&Live>,
    outcome: &Outcome,
    with: &AnswerCtx<'_>,
) -> Performed {
    let refused = || answer_refused(name_of(target));
    let unauthorized = matches!(outcome, Outcome::Http(HttpError { status: Some(status), .. }) if *status == 401.0);
    if let Some(reason) = unauthorized.then(|| refusal_of(target, live)).flatten() {
        refusal.refuse(reason);
        return refused();
    }
    if matches!(outcome, Outcome::Unreachable { not_sent: true, .. }) && refusal.get().is_some() {
        return refused();
    }
    answer_of(outcome, with)
}

/// The reason of a 401 that a call or a ping got after the open, or None when it is not a refusal. A token or basic
/// login is refused. A browser login is refused once it ended, or when no renewal failed and no stop was asked: the
/// server refuses a login that could not be better.
fn refusal_of(target: &Object, live: Option<&Live>) -> Option<&'static str> {
    if matches!(text(target, "login"), "token" | "basic") {
        return Some(TOKEN_REFUSED);
    }
    let live = live?;
    let login = live.login.as_ref()?;
    let refused = login.ended() || (login.renewal_error().is_none() && !*live.stop.borrow());
    refused.then_some(LOGIN_ENDED)
}

/// The reason of an answer of the health check, or None. With secretHeaders the server may refuse the header itself.
fn ping_refusal(target: &Object, state: &str, live: Option<&Live>) -> Option<&'static str> {
    let status = match state {
        "refused" => 401,
        "forbidden" => 403,
        _ => return None,
    };
    if status == 401 && text(target, "login") != "none" {
        return refusal_of(target, live);
    }
    target.contains_key("secretHeaders").then_some(TOKEN_REFUSED)
}

fn failed_call(stderr: String) -> Performed {
    Performed {
        exit_code: Some(1),
        stderr,
        ..Performed::default()
    }
}

fn answer_refused(target: &str) -> Performed {
    failed_call(refused_text(target))
}

fn not_sent(why: impl std::fmt::Display) -> Performed {
    failed_call(format!("{why}; the call was not sent"))
}

/// The entries of a tools file, with the live object of each.
fn entries_of<'a>(opened: &[&'a Opened]) -> Vec<(&'a Live, &'a Opened, Value, Vec<String>)> {
    let entries = opened.iter().filter_map(|one| {
        let live = live_of(one)?;
        let seconds = one.target.get("timeoutSeconds").cloned().unwrap_or_default();
        Some((live, *one, seconds, lock(&live.tool_names).clone()))
    });
    entries.collect()
}

fn tools_entries<'a>(entries: &'a [(&Live, &'a Opened, Value, Vec<String>)]) -> Vec<ToolsEntry<'a>> {
    let entries = entries.iter().map(|(live, opened, seconds, names)| ToolsEntry {
        name: name_of(&opened.target),
        timeout_seconds: seconds,
        exported: &live.exported,
        tool_names: names,
    });
    entries.collect()
}

/// The kind as the program has it: every request of a remote target is `fetch` of Node.
impl Default for McpKind {
    fn default() -> McpKind {
        McpKind::new(Arc::new(NodeFetch))
    }
}

impl McpKind {
    pub fn new(fetch: Arc<dyn Fetch>) -> McpKind {
        McpKind {
            limits: Limits::default(),
            fetch,
        }
    }

    async fn open_local(&self, target: &Object, ctx: &OpenCtx<'_>, hidden: &Hidden) -> Result<Connected, OpenFailed> {
        let command: Vec<String> = target
            .get("command")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(js::to_text)
            .collect();
        let Some((program, words)) = command.split_first() else {
            return Err(FAILED.to_owned().into());
        };
        let program = resolve_program(program, ctx.env)?;
        let folder = Folder::new(ctx.env).map_err(|_| NO_FOLDER.to_owned())?;
        let deadline = Instant::now() + self.limits.start;
        let argv = std::iter::once(program).chain(words.iter().cloned()).collect();
        let env = index::server_env(target, ctx.env, ctx.secrets);
        let shown = hidden.clone();
        let options = StdioOptions {
            stop: Some(ctx.stop.clone()),
            limit: self.limits.start,
            max_message_bytes: self.limits.max_message_bytes,
            max_list_bytes: self.limits.max_list_bytes,
            hidden: hidden.clone(),
            on_activity: activity_of(ctx.verbose, ctx.say.clone(), Arc::new(move || read(&shown))),
            ..StdioOptions::new(argv, env, folder.0.clone())
        };
        match connect_stdio(options).await {
            Ok(client) => Ok((client, Some(folder), deadline)),
            Err(error) => {
                drop(folder);
                Err(failure(&ctx.stop, &ctx.say, &read(hidden), true, false).error(&error))
            }
        }
    }

    async fn open_remote(
        &self,
        target: &Object,
        ctx: &OpenCtx<'_>,
        hidden: &Hidden,
        refusal: &Arc<Refusal>,
    ) -> Result<Connected, OpenFailed> {
        if let Some(problem) = index::value_problem(target, &pairs(target, ctx.secrets)) {
            return Err(problem.into());
        }
        let deadline = Instant::now() + self.limits.connect;
        let shown = hidden.clone();
        let options = HttpOptions {
            headers: headers_of(target, ctx.secrets, refusal.clone()),
            stop: Some(ctx.stop.clone()),
            limit: self.limits.connect,
            max_message_bytes: self.limits.max_message_bytes,
            max_list_bytes: self.limits.max_list_bytes,
            hidden: hidden.clone(),
            on_activity: activity_of(ctx.verbose, ctx.say.clone(), Arc::new(move || read(&shown))),
            ..HttpOptions::new(text(target, "url").to_owned(), self.fetch.clone())
        };
        match connect_http(options).await {
            Ok(client) => Ok((client, None, deadline)),
            Err(error) => {
                let secret = target.contains_key("secretHeaders");
                Err(failure(&ctx.stop, &ctx.say, &read(hidden), false, secret).error(&error))
            }
        }
    }

    /// One login of an oauth target (openLogin with `ctx.login`); a reason of its failure goes to the terminal only.
    async fn login_of(
        &self,
        target: &Object,
        ctx: &OpenCtx<'_>,
        with: &LoginCtx,
        hidden: &Hidden,
        say: &Say,
        ignore_remembered: bool,
    ) -> Result<Login, OpenFailed> {
        let server_headers = own_headers(target, ctx.secrets);
        let header_hidden = index::header_hidden(target, &pairs(target, ctx.secrets));
        let scopes = target.get("scopes").and_then(Value::as_array);
        let port = target.get("callbackPort").and_then(Value::as_f64);
        let asked = LoginTarget {
            name: name_of(target),
            url: text(target, "url"),
            scopes: scopes.map(Vec::as_slice),
            callback_port: port.map(|port| port as u16),
        };
        let line: Line = {
            let say = say.clone();
            Arc::new(move |text: &str| say(text, false))
        };
        let options = OpenLogin {
            env: ctx.env,
            store: with.store.clone(),
            terminal: with.terminal.as_ref(),
            label: with.label.as_deref().unwrap_or_default(),
            project: with.project.as_deref(),
            browser: with.browser,
            open_browser: with.open_browser.as_ref(),
            show_address: with.show_address.as_ref(),
            fetch: self.fetch.clone(),
            stop: Some(ctx.stop.clone()),
            say: line,
            clock: Arc::new(time::now_ms),
            limits: self.limits.login,
            ignore_remembered,
            server_headers: &server_headers,
            hidden: &header_hidden,
            shown: hidden.clone(),
        };
        open_login(&asked, &options).await.map_err(|failed| {
            if let Some(reason) = failed.reason {
                say(&format!("{}: {reason}", failed.error), false);
            }
            failed.error.into()
        })
    }

    /// The connect of an oauth target with its login: the header of the login before each request to the server's
    /// address, one renewal on a 401, and the texts of the login hidden.
    async fn connect_login(
        &self,
        target: &Object,
        ctx: &OpenCtx<'_>,
        login: &Login,
        hidden: &Hidden,
        say: &Say,
        refusal: &Arc<Refusal>,
    ) -> Result<Connected, ConnectError> {
        let deadline = Instant::now() + self.limits.connect;
        let shown = hidden.clone();
        let options = HttpOptions {
            headers: login_headers(own_headers(target, ctx.secrets), login.clone(), refusal.clone()),
            on_unauthorized: Some(on_unauthorized(login.clone(), refusal.clone())),
            stop: Some(ctx.stop.clone()),
            limit: self.limits.connect,
            max_message_bytes: self.limits.max_message_bytes,
            max_list_bytes: self.limits.max_list_bytes,
            hidden: hidden.clone(),
            on_activity: activity_of(ctx.verbose, say.clone(), Arc::new(move || read(&shown))),
            ..HttpOptions::new(text(target, "url").to_owned(), self.fetch.clone())
        };
        let client = connect_http(options).await?;
        Ok((client, None, deadline))
    }

    /// The open of an oauth target: the login, then the connect with it. A remembered login that the server refuses at
    /// the connect (a 401 that a renewal did not heal, or a renewal refused) is a login that is not there: one more
    /// login without the remembered one, and one more connect. A 401, or a connect out of time, after a renewal that
    /// failed without a refusal is not: the target is skipped, and the remembered login stays. The login is remembered
    /// once the target is open. Every line said hides the texts of the login. The end of the login the target keeps
    /// refuses the target.
    async fn open_oauth(&self, target: &Object, ctx: OpenCtx<'_>) -> Result<Opened, OpenFailed> {
        if let Some(problem) = index::value_problem(target, &pairs(target, ctx.secrets)) {
            return Err(problem.into());
        }
        let Some(with) = &ctx.login else {
            return Err(NOT_LOGGED_IN.to_owned().into());
        };
        let hidden: Hidden = Arc::new(RwLock::new(hidden_of(target, ctx.secrets)));
        let say: Say = {
            let (say, hidden) = (ctx.say.clone(), hidden.clone());
            Arc::new(move |text: &str, output: bool| say(&hide_secrets(text, &read(&hidden), true), output))
        };
        let refusal = Arc::new(Refusal {
            reason: Mutex::new(None),
            told: ctx.on_refused.clone(),
        });
        let secret = target.contains_key("secretHeaders");
        let failed = |error: &ConnectError| failure(&ctx.stop, &say, &read(&hidden), false, secret).error(error);
        let mut login = self.login_of(target, &ctx, with, &hidden, &say, false).await?;
        let first = self.connect_login(target, &ctx, &login, &hidden, &say, &refusal).await;
        let connected = match first {
            Ok(connected) => connected,
            Err(error) => {
                let unauthorized = error.status == Some(401.0);
                // A renewal that failed without a refusal, then a 401 or a connect out of time (its header may never
                // have been ready, as it waited for the renewal): the login is still good.
                let renewal = login.renewal_error().filter(|_| !login.fresh() && !login.ended());
                if let Some(renewal) = renewal.filter(|_| unauthorized || error.timed_out) {
                    if *ctx.stop.borrow() {
                        return Err(STOPPED.to_owned().into());
                    }
                    return Err(format!("the login could not be renewed: {renewal}").into());
                }
                if login.fresh() || (!login.ended() && !unauthorized) {
                    return Err(failed(&error));
                }
                login = self.login_of(target, &ctx, with, &hidden, &say, true).await?;
                let again = self.connect_login(target, &ctx, &login, &hidden, &say, &refusal).await;
                again.map_err(|error| failed(&error))?
            }
        };
        let told = Told {
            stop: &ctx.stop,
            say: &say,
        };
        let held = Some(login.clone());
        let opened = self
            .finish_open(target, connected, told, hidden.clone(), refusal.clone(), held)
            .await?;
        login.on_ended(Arc::new(move |_: &str| refusal.refuse(LOGIN_ENDED)));
        login.remember().await;
        Ok(opened)
    }

    /// After the connect: every page of tools/list within what is left of the limit, what is exported, and the live
    /// object the opened entry keeps. A server that stops makes the target down and says its last lines.
    async fn finish_open(
        &self,
        target: &Object,
        (client, folder, deadline): Connected,
        Told { stop, say }: Told<'_>,
        hidden: Hidden,
        refusal: Arc<Refusal>,
        login: Option<Login>,
    ) -> Result<Opened, OpenFailed> {
        let local = !target.contains_key("url");
        let left = deadline.saturating_duration_since(Instant::now());
        let wait = WaitOptions {
            stop: Some(stop.clone()),
            limit: Some(left.max(Duration::from_millis(1))),
        };
        let listed = match client.list_tools(wait).await {
            Ok(listed) => listed,
            Err(error) => {
                client.close().await;
                drop(folder);
                let secret = target.contains_key("secretHeaders");
                let tail = client.stderr_tail(TAIL_LINES);
                return Err(failure(stop, say, &read(&hidden), local, secret).of(&error.message, error.status, &tail));
            }
        };
        let by_name = index_tools(&listed.tools);
        let export = export_tools(target, &by_name, &read(&hidden)).map_err(|_| FAILED.to_owned())?;
        let mut notes = export.notes;
        if listed.capped {
            let note =
                format!("the MCP server lists more than {MAX_TOOLS} tools; only the first {MAX_TOOLS} were read");
            notes.insert(0, note);
        }
        let step = if client.modern() { "server/discover" } else { "ping" };
        let tool_names = export.exported.iter().map(|item| item.tool.clone()).collect();
        let live = Arc::new(Live {
            client,
            folder: Mutex::new(folder),
            say: say.clone(),
            hidden,
            listed: by_name,
            listed_count: listed.tools.len(),
            exported: export.exported,
            tool_names: Mutex::new(tool_names),
            written: AtomicBool::new(false),
            ended: Mutex::new(None),
            closing: AtomicBool::new(false),
            ping: Mutex::new(Ping {
                at: Instant::now(),
                state: "up",
                step,
                status: None,
            }),
            refusal,
            login,
            stop: stop.clone(),
        });
        let watched = Arc::downgrade(&live);
        live.client.on_end(Box::new(move |end: &End| {
            let Some(live) = watched.upgrade() else { return };
            *lock(&live.ended) = Some(end.clone());
            if live.closing.load(Ordering::SeqCst) {
                return;
            }
            (live.say)(&format!("{}; the target is down", end_text(end)), false);
            for line in index::tail_lines(&live.client.stderr_tail(TAIL_LINES), &read(&live.hidden)) {
                (live.say)(&format!("stderr: {line}"), true);
            }
        }));
        Ok(Opened {
            target: target.clone(),
            held: Some(live),
            notes,
            ..Opened::default()
        })
    }
}

/// A connected client, the folder of a local server, and when the limit of the open runs out.
type Connected = (Client, Option<Folder>, Instant);

/// The stop of an open and where its lines go.
struct Told<'a> {
    stop: &'a Stop,
    say: &'a Say,
}

fn read(hidden: &Hidden) -> Vec<String> {
    hidden.read().unwrap_or_else(PoisonError::into_inner).clone()
}

fn failure<'a>(stop: &'a Stop, say: &'a Say, hidden: &'a [String], local: bool, secret: bool) -> Failure<'a> {
    Failure {
        stop,
        say,
        hidden,
        local,
        secret,
    }
}

const NAMES: Names = Names {
    key: "mcp",
    flag: None,
    label: "mcp",
    word: "mcp",
    noun: "MCP server",
    count_noun: "MCP server(s)",
};

const TOOL: Tool = Tool {
    name: "mcp_call",
    name_key: "target",
    detail_key: "request",
    detail: Detail::Object,
};

impl Kind for McpKind {
    fn names(&self) -> &'static Names {
        &NAMES
    }

    fn tool(&self) -> &'static Tool {
        &TOOL
    }

    fn definition(&self) -> Value {
        json!({
            "name": "mcp_call",
            "description": "Call one tool of an MCP server the user opened. Each call is checked against the target's allowlist and logged.",
            "inputSchema": {
                "type": "object",
                "required": ["target", "tool"],
                "additionalProperties": false,
                "properties": {
                    "target": { "type": "string", "description": "Target name from list_targets" },
                    "tool": { "type": "string", "description": "The name of the tool on the MCP server" },
                    "arguments": { "type": "object", "description": "The arguments of the tool" },
                    "timeout_seconds": { "type": "integer", "minimum": 1, "maximum": 600, "default": 60 },
                },
            },
        })
    }

    /// The agent sees each allowed tool as TARGET__TOOL instead.
    fn listed(&self) -> bool {
        false
    }

    fn tool_bullet(&self) -> &'static str {
        "- `TARGET__TOOL` - the allowed tools of each MCP server the user opened, in your tool list under the target name; `mcp_call { target, tool, arguments }` reaches the same tools."
    }

    fn cut_hint(&self) -> Option<&'static str> {
        Some("the tool's own filter or paging arguments")
    }

    fn audited_detail(&self, call: &Value) -> Option<Value> {
        Some(index::audited_detail(call))
    }

    fn detail_text(&self, recorded: &Object) -> Option<String> {
        Some(index::detail_text(recorded))
    }

    fn sample(&self) -> Vec<Object> {
        let sample = json!({
            "name": "jira",
            "command": ["uvx", "mcp-atlassian@0.24.8"],
            "env": {
                "JIRA_URL": "https://jira.example.com",
                "JIRA_USERNAME": "someone@example.com",
                "JIRA_API_TOKEN": { "fromEnv": "JIRA_TOKEN" },
            },
            "description": "Jira of jira.example.com",
            "allow": ["jira_get_issue", "jira_search", { "tool": "jira_add_comment", "arguments": { "issue_key": "regex(SHOP-[0-9]+)" } }],
        });
        sample.as_object().cloned().into_iter().collect()
    }

    fn validate(&self, entry: &Object, place: &str, _: &mut ValidateCtx<'_>) -> Checked<Object> {
        index::validate(entry, place)
    }

    fn opening_message(&self, target: &Object, _: Option<&str>) -> String {
        index::opening_message(target)
    }

    fn open<'a>(&'a self, target: &'a Object, ctx: OpenCtx<'a>) -> Boxed<'a, Result<Opened, OpenFailed>> {
        Box::pin(async move {
            if text(target, "login") == "oauth" {
                return self.open_oauth(target, ctx).await;
            }
            let hidden: Hidden = Arc::new(RwLock::new(hidden_of(target, ctx.secrets)));
            let refusal = Arc::new(Refusal {
                reason: Mutex::new(None),
                told: ctx.on_refused.clone(),
            });
            let connected = if target.contains_key("url") {
                self.open_remote(target, &ctx, &hidden, &refusal).await?
            } else {
                self.open_local(target, &ctx, &hidden).await?
            };
            let told = Told {
                stop: &ctx.stop,
                say: &ctx.say,
            };
            self.finish_open(target, connected, told, hidden, refusal, None).await
        })
    }

    fn close_limit(&self) -> Option<CloseLimit> {
        Some(CloseLimit {
            name: "mcpCloseMs",
            limit: Duration::from_secs(10),
        })
    }

    fn close<'a>(&'a self, opened: &'a Opened, _: &'a Env) -> Boxed<'a, ()> {
        Box::pin(async move {
            let Some(live) = live_of(opened) else { return };
            live.closing.store(true, Ordering::SeqCst);
            if let Some(login) = &live.login {
                login.close();
            }
            live.client.close().await;
            lock(&live.folder).take();
        })
    }

    /// The UP line counts the tools that the agent gets of the tools that the server listed: the exported ones, less
    /// those that the cut at 1 MiB of the session takes from this entry.
    fn count(&self, _: &Object, opened: &Opened, entries: Option<&[&Opened]>) -> Option<String> {
        let live = live_of(opened)?;
        let alone = [opened];
        let entries = entries_of(entries.unwrap_or(&alone));
        let keeps = |i: usize| {
            entries
                .get(i)
                .is_some_and(|(live, ..)| live.written.load(Ordering::SeqCst))
        };
        let (_, cuts) = fit_tools(&tools_entries(&entries), &keeps);
        let at = entries.iter().position(|(other, ..)| std::ptr::eq(*other, live));
        let cut = cuts.iter().find(|(i, _)| Some(*i) == at).map_or(0, |(_, count)| *count);
        let listed = live.listed_count;
        let tools = if listed == 1 { "tool" } else { "tools" };
        Some(format!(
            "{} of {listed} {tools}",
            live.exported.len().saturating_sub(cut)
        ))
    }

    fn record(&self, opened: &Opened, _: &RecordCtx<'_>) -> Object {
        let names = live_of(opened).map_or_else(Vec::new, |live| lock(&live.tool_names).clone());
        index::record_of(&opened.target, &names)
    }

    /// mcp-tools.json, only when an mcp target is open: what `ksproxy mcp` lists, with this process's pid and start
    /// time. An entry that a tools file holds already keeps the tools it has and is never cut.
    fn session_files(&self, opened: &[&Opened], _: &Env) -> Vec<SessionFile> {
        let entries = entries_of(opened);
        // As Node: without a server no start time is asked for, which would run ps.
        if entries.is_empty() {
            return Vec::new();
        }
        let keeps = |i: usize| {
            entries
                .get(i)
                .is_some_and(|(live, ..)| live.written.load(Ordering::SeqCst))
        };
        let pid = std::process::id();
        let started = i32::try_from(pid).ok().and_then(process_start_time);
        let file = tools_file_text(&tools_entries(&entries), &pid.into(), &started.into(), &keeps);
        let Some((text, cuts)) = file else {
            return Vec::new();
        };
        for (i, count) in cuts {
            if let Some((live, ..)) = entries.get(i) {
                let mut names = lock(&live.tool_names);
                let kept = names.len().saturating_sub(count);
                names.truncate(kept);
                drop(names);
                let line = format!("{count} more tools are not exported: the tools of a session take at most 1 MiB");
                (live.say)(&line, false);
            }
        }
        for (live, ..) in &entries {
            live.written.store(true, Ordering::SeqCst);
        }
        vec![SessionFile {
            name: TOOLS_FILE.to_owned(),
            text,
        }]
    }

    fn down_message(&self, _: &Object, _: &str, opened: &Opened) -> String {
        let Some(live) = live_of(opened) else {
            return String::new();
        };
        if let Some(reason) = live.refusal.get() {
            return reason.to_owned();
        }
        if let Some(end) = lock(&live.ended).as_ref() {
            return end_text(end);
        }
        let ping = lock(&live.ping);
        let step = if ping.step == "ping" { "the ping" } else { ping.step };
        match ping.status {
            Some(status) => format!("the MCP server answered {step} with HTTP {}", js::number_text(status)),
            None if ping.step == "ping" => "the MCP server did not answer a ping".to_owned(),
            None => format!("the MCP server did not answer {step}"),
        }
    }

    fn back_message(&self) -> &'static str {
        "the MCP server answers again"
    }

    /// The check of `ksproxy doctor`: what open listed.
    fn doctor<'a>(&'a self, ctx: CheckCtx<'a>) -> Boxed<'a, Checkup> {
        Box::pin(async move {
            let Some(live) = live_of(ctx.opened) else {
                return Checkup {
                    ok: true,
                    detail: "opened".to_owned(),
                    way_out: None,
                };
            };
            let counts = format!(
                "{} tools listed, {} exported",
                live.listed_count,
                lock(&live.tool_names).len()
            );
            let detail = if ctx.opened.target.contains_key("url") {
                counts
            } else {
                format!("{counts}; the credential is checked only by a call")
            };
            Checkup {
                ok: true,
                detail,
                way_out: None,
            }
        })
    }

    fn decide(&self, target: &Object, input: &Value, _: &Env) -> Decided {
        index::decide(target, input)
    }

    fn brokered(&self) -> bool {
        true
    }

    /// The call through the live client: nothing is sent for a refused target; the pinned arguments the tool declares
    /// are added, the block list checked again on what is sent, an argument its schema does not declare refused; when a
    /// pinned argument is left out, the rules matched again on what is sent; then tools/call within the limits.
    fn perform<'a>(
        &'a self,
        target: &'a Object,
        _: &'a Decided,
        ctx: CallCtx<'a>,
    ) -> Boxed<'a, Result<Performed, String>> {
        Box::pin(async move {
            let own = &ctx.opened.target;
            let live = live_of(ctx.opened).ok_or("the target is not open")?;
            let call = read_call(ctx.input).map_err(|refused| refused.reason)?;
            if live.refusal.get().is_some() {
                return Ok(answer_refused(name_of(own)));
            }
            let tool = call.tool.as_str();
            let properties = match live.listed.get(tool) {
                None => {
                    let why = format!("the MCP server did not list the tool {tool} when the target opened");
                    return Ok(not_sent(why));
                }
                Some(Listed::Duplicate) => {
                    return Ok(not_sent(format!("the MCP server lists the tool {tool} more than once")));
                }
                Some(Listed::Tool { properties, .. }) => properties,
            };
            let declared = |name: &str| properties.as_ref().is_none_or(|known| known.iter().any(|p| p == name));
            let pinned = own.get("arguments").and_then(Value::as_object);
            let mut arguments = call.arguments.clone();
            for (name, value) in pinned.into_iter().flatten().filter(|(name, _)| declared(name)) {
                arguments.insert(name.clone(), value.clone());
            }
            if let Some(blocked) = blocked_call(target.get("block"), tool, &arguments)? {
                return Ok(not_sent(blocked.reason));
            }
            if let Some(name) = arguments.keys().find(|name| !declared(name)) {
                let shown = js::stringify(&clip(name, 64).into());
                return Ok(not_sent(format!("the tool {tool} declares no argument {shown}")));
            }
            let names = pinned.into_iter().flatten().map(|(name, _)| name.as_str());
            let left: Vec<&str> = names.filter(|name| !arguments.contains_key(*name)).collect();
            if !left.is_empty()
                && allowing_rule(target.get("allow").unwrap_or(&Value::Null), tool, &arguments)?.is_none()
            {
                let why = format!(
                    "no rule allows {tool} without the pinned arguments it does not declare ({}), which ksproxy does not send",
                    left.join(", ")
                );
                return Ok(not_sent(why));
            }
            let limit = ctx
                .time_limit
                .min(Duration::from_secs_f64(seconds_of(own).clamp(1.0, 600.0)));
            let with = CallOptions {
                timeout: Some(limit),
                max_bytes: ctx.max_bytes,
                stop: Some(ctx.stop.clone()),
            };
            let outcome = live.client.call_tool(tool, &arguments, with).await;
            let hidden = read(&live.hidden);
            let with = AnswerCtx {
                max_bytes: ctx.max_bytes,
                seconds: limit.as_millis() as f64 / 1000.0,
                hidden: &hidden,
                oauth: live.login.is_some(),
            };
            Ok(after_call(own, &live.refusal, Some(live), &outcome, &with))
        })
    }

    fn secrets(&self, target: &Object) -> Secrets {
        index::secrets(target)
    }

    /// A refused target is down without any request; a local server is down once its program ended; a remote one is
    /// pinged at most every `ping_every`, and a ping answered 401 or 403 that is a refusal refuses the target.
    fn probe<'a>(&'a self, _: &'a Object, ctx: CheckCtx<'a>) -> Boxed<'a, Option<String>> {
        Box::pin(async move {
            let live = live_of(ctx.opened)?;
            let target = &ctx.opened.target;
            let answer = |state: &str| Some(state.to_owned());
            if live.refusal.get().is_some() || lock(&live.ended).is_some() {
                return answer("down");
            }
            if !target.contains_key("url") {
                return answer("up");
            }
            {
                let mut ping = lock(&live.ping);
                if ping.at.elapsed() < self.limits.ping_every {
                    return answer(ping.state);
                }
                ping.at = Instant::now();
            }
            let own = target.get("pingTimeoutSeconds").and_then(Value::as_f64);
            let limit = own.map_or(self.limits.probe, |seconds| {
                Duration::from_secs_f64(seconds.clamp(1.0, 60.0))
            });
            let wait = WaitOptions {
                stop: None,
                limit: Some(limit),
            };
            let health = live.client.health(wait).await;
            if let Some(reason) = ping_refusal(target, health.state, Some(live)) {
                live.refusal.refuse(reason);
            }
            let state = if health.state == "up" { "up" } else { "down" };
            let mut ping = lock(&live.ping);
            (ping.state, ping.step, ping.status) = (state, health.step, health.status);
            answer(state)
        })
    }

    fn refused_reason(&self, opened: &Opened) -> Option<&'static str> {
        live_of(opened)?.refusal.get()
    }

    fn hidden_now(&self, opened: &Opened) -> Vec<String> {
        live_of(opened).map_or_else(Vec::new, |live| read(&live.hidden))
    }

    fn hidden_forms(&self, target: &Object, secrets: &Env) -> Vec<String> {
        // Every value that is given, as Node takes them: during a call the target is the session record, which names the
        // headers but not the variables that hold their values.
        let all: Vec<(String, String)> = secrets
            .iter()
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect();
        index::hidden_forms(target, &all)
    }

    fn value_problem(&self, target: &Object, secrets: &Env, _: bool) -> Option<String> {
        index::value_problem(target, &pairs(target, secrets))
    }

    fn rule_warnings(&self, target: &Object) -> Option<Vec<String>> {
        Some(index::rule_warnings(target))
    }

    fn check_input(&self, words: &[String]) -> Value {
        index::check_input(words)
    }

    fn agent_section(&self, session_target: &Object) -> String {
        index::agent_section(session_target)
    }

    fn list_fields(&self, session_target: &Object) -> Object {
        index::list_fields(session_target)
    }
}

#[cfg(test)]
mod tests;
