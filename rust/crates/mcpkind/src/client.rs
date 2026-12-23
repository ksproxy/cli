//! src/kinds/engines/mcp-client.js: the MCP client engine. ksproxy start talks to one MCP server through it. The
//! protocol (`Client`: the era, paging, answers, limits) knows nothing of the transport. Everything the server sends is
//! hostile: no answer may break a call, grow memory without bound, or go unhandled.

pub mod outcome;
pub mod report;
mod session;
mod stderr;
mod stdio;
pub mod text;

pub use outcome::{End, HttpError, Outcome};
pub use report::{Again, Report, ReportKind};
pub use text::{clean_line, end_text, shown_text};

use crate::activity::OnActivity;
use crate::answer::cut_bytes;
use ksp_base::traits::Stop;
use ksp_base::{Env, Object, js};
use serde_json::{Value, json};
use session::RequestOptions;
use std::sync::{Arc, PoisonError, RwLock};
use std::time::Duration;
use tokio::time::Instant;

pub const MODERN_VERSION: &str = "2026-07-28";
pub const LEGACY_VERSION: &str = "2025-11-25";
pub const MAX_TOOLS: usize = 2000;
pub const MAX_MESSAGE_BYTES: usize = 16 * 1024 * 1024;
/// All the pages of tools/list together, as received: as much as one message may hold.
pub const MAX_LIST_BYTES: usize = MAX_MESSAGE_BYTES;
const START_LIMIT: Duration = Duration::from_millis(120_000);
const INFO_CHARS: usize = 64;
const ERROR_CHARS: usize = 300;
const NOT_SUPPORTED: &str = "ksproxy does not support requests from an MCP server";
const NOT_JSON: &str = "the MCP server sent a line that is not JSON";
const NO_RESULT: &str = "the MCP server sent an answer without a result";
const CANCEL_REASON: &str = "ksproxy stopped waiting for the answer";
/// Also the text of a login that a stop ended.
pub const STOPPED: &str = "the start of the MCP server was stopped";

/// The texts that the caller hides: the secrets of the target and their forms. A login adds each token it gets.
pub type Hidden = Arc<RwLock<Vec<String>>>;

pub(crate) fn hidden_now(hidden: &Hidden) -> Vec<String> {
    hidden.read().unwrap_or_else(PoisonError::into_inner).clone()
}

fn client_info() -> Value {
    json!({ "name": "ksproxy", "version": env!("CARGO_PKG_VERSION") })
}

/// `_meta` of a 2026-07-28 request.
pub(crate) fn modern_meta() -> Value {
    json!({
        "io.modelcontextprotocol/protocolVersion": MODERN_VERSION,
        "io.modelcontextprotocol/clientInfo": client_info(),
        "io.modelcontextprotocol/clientCapabilities": {},
    })
}

/// A connect or a list that failed, as a plain sentence.
pub struct ConnectError {
    pub message: String,
    /// The limit of the start ran out.
    pub timed_out: bool,
    /// The HTTP status of the refusal, when it was one.
    pub status: Option<f64>,
    tail: Option<stdio::Tail>,
}

impl ConnectError {
    fn new(message: impl Into<String>) -> ConnectError {
        ConnectError {
            message: message.into(),
            timed_out: false,
            status: None,
            tail: None,
        }
    }

    /// The last lines that the program wrote to stderr, for the owner's terminal; none where no program ran.
    pub fn stderr_tail(&self, count: usize) -> Vec<String> {
        self.tail.as_ref().map_or_else(Vec::new, |tail| tail.lines(count))
    }
}

// The message can repeat a text of the server.
impl std::fmt::Debug for ConnectError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "ConnectError {{ timed_out: {}, status: {:?} }}",
            self.timed_out, self.status
        )
    }
}

/// Every tool of the list, and whether there were more than `MAX_TOOLS`.
pub struct Listed {
    pub tools: Vec<Value>,
    pub capped: bool,
}

/// How one tools/call is made.
pub struct CallOptions {
    pub timeout: Option<Duration>,
    /// The most bytes of the texts of the result.
    pub max_bytes: usize,
    pub stop: Option<Stop>,
}

impl Default for CallOptions {
    fn default() -> Self {
        CallOptions {
            timeout: None,
            max_bytes: usize::MAX,
            stop: None,
        }
    }
}

/// How a request that is no call is waited for.
#[derive(Default, Clone)]
pub struct WaitOptions {
    pub stop: Option<Stop>,
    pub limit: Option<Duration>,
}

impl WaitOptions {
    fn request(&self, unqueued: bool) -> RequestOptions {
        RequestOptions {
            deadline: self.limit.map(|limit| Instant::now() + limit),
            limit_ms: self.limit.map(millis),
            stop: self.stop.clone(),
            call: false,
            unqueued,
        }
    }
}

fn millis(limit: Duration) -> u64 {
    u64::try_from(limit.as_millis()).unwrap_or(u64::MAX)
}

/// The answer to the health check. `state`: "up" for any answer, "refused" for a 401, "forbidden" for a 403, else
/// "down". `step` is the method sent; `status` that of a response that was not 2xx.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Health {
    pub state: &'static str,
    pub step: &'static str,
    pub status: Option<f64>,
}

/// What a local server is started with.
pub struct StdioOptions {
    pub argv: Vec<String>,
    /// The whole environment the program gets.
    pub env: Env,
    pub cwd: String,
    pub stop: Option<Stop>,
    /// The limit of the start.
    pub limit: Duration,
    pub max_message_bytes: usize,
    pub max_list_bytes: usize,
    pub hidden: Hidden,
    pub on_activity: Option<OnActivity>,
}

impl StdioOptions {
    pub fn new(argv: Vec<String>, env: Env, cwd: String) -> StdioOptions {
        StdioOptions {
            argv,
            env,
            cwd,
            stop: None,
            limit: START_LIMIT,
            max_message_bytes: MAX_MESSAGE_BYTES,
            max_list_bytes: MAX_LIST_BYTES,
            hidden: Hidden::default(),
            on_activity: None,
        }
    }
}

/// A server that is connected.
pub struct Client {
    server: stdio::Server,
    era: String,
    name: String,
    version: String,
    max_message_bytes: usize,
    max_list_bytes: usize,
    hidden: Hidden,
}

/// The HTTP status of an outcome, as a sentence: a redirect is never followed.
fn http_text(what: &str, error: &HttpError) -> String {
    let status = error.status.unwrap_or_default();
    let shown = js::number_text(status);
    if status < 400.0 {
        return format!("the MCP server answered {what} with a redirect (HTTP {shown}), which is not followed");
    }
    let wait = error
        .retry_after
        .map_or_else(String::new, |s| format!(", retry after {} seconds", js::number_text(s)));
    format!("the MCP server answered {what} with HTTP {shown}{wait}")
}

impl Client {
    /// Why a request other than a call got no usable answer, as a plain sentence.
    fn failure(&self, what: &str, outcome: &Outcome) -> ConnectError {
        let message = match outcome {
            Outcome::Ended(end) => end_text(end),
            Outcome::TimedOut => format!("the wait for {what} was stopped"),
            Outcome::TooLarge => {
                format!(
                    "the answer of the MCP server to {what} is larger than {} bytes",
                    self.max_message_bytes
                )
            }
            Outcome::NotJson => format!("{NOT_JSON} in answer to {what}"),
            Outcome::Http(error) => http_text(what, error),
            Outcome::Unreachable { reason } => {
                let reason = reason.as_ref().map_or_else(String::new, |reason| format!(": {reason}"));
                format!("the MCP server could not be reached for {what}{reason}")
            }
            Outcome::CutOff => format!("the answer of the MCP server to {what} ended early"),
            Outcome::Rpc { message, .. } => {
                let shown = shown_text(message, &hidden_now(&self.hidden), ERROR_CHARS, clean_line);
                format!("the MCP server refused {what}: {shown}")
            }
            Outcome::Result { .. } | Outcome::InputRequired => format!("the MCP server refused {what}"),
        };
        let status = match outcome {
            Outcome::Http(error) => error.status,
            _ => None,
        };
        ConnectError {
            status,
            ..ConnectError::new(message)
        }
    }

    pub fn era(&self) -> &str {
        &self.era
    }

    pub fn modern(&self) -> bool {
        self.era == MODERN_VERSION
    }

    pub fn server_name(&self) -> &str {
        &self.name
    }

    pub fn server_version(&self) -> &str {
        &self.version
    }

    /// The params of a request: `_meta` in the 2026-07-28 form.
    fn params(&self, mut params: Object) -> Value {
        if self.modern() {
            params.insert("_meta".to_owned(), modern_meta());
        }
        params.into()
    }

    /// `initialize` first, asking 2025-11-25; only a JSON-RPC error to it leads to server/discover in the 2026-07-28
    /// form. Older servers may stop on a method they do not know before initialize, so nothing else is tried first.
    async fn negotiate(&mut self, wait: &WaitOptions, deadline: Instant) -> Result<(), ConnectError> {
        let options = || RequestOptions {
            deadline: Some(deadline),
            ..wait.request(false)
        };
        let params = json!({ "protocolVersion": LEGACY_VERSION, "capabilities": {}, "clientInfo": client_info() });
        let init = self.server.session.request("initialize", params, options()).await;
        let info = match &init {
            Outcome::Result { result, .. } => {
                let version = result
                    .get("protocolVersion")
                    .and_then(Value::as_str)
                    .filter(|v| is_version(v));
                let Some(version) = version else {
                    return Err(ConnectError::new(
                        "the MCP server answered initialize without a protocol version",
                    ));
                };
                self.era = version.to_owned();
                self.server.session.notify("notifications/initialized");
                result.get("serverInfo").cloned()
            }
            Outcome::Rpc { .. } => {
                let params = json!({ "_meta": modern_meta() });
                let found = self.server.session.request("server/discover", params, options()).await;
                let Outcome::Result { result, .. } = &found else {
                    return Err(self.failure("server/discover", &found));
                };
                self.era = MODERN_VERSION.to_owned();
                result.get("serverInfo").cloned()
            }
            other => return Err(self.failure("initialize", other)),
        };
        let hidden = hidden_now(&self.hidden);
        let text = |key: &str| {
            let value = info.as_ref().and_then(|info| info.get(key)).and_then(Value::as_str);
            value.map_or_else(String::new, |value| shown_text(value, &hidden, INFO_CHARS, clean_line))
        };
        (self.name, self.version) = (text("name"), text("version"));
        Ok(())
    }

    /// Every page of tools/list, at most `MAX_TOOLS` tools and `max_list_bytes` of pages in all. A page without tools,
    /// or without a text cursor, is the last.
    pub async fn list_tools(&self, wait: WaitOptions) -> Result<Listed, ConnectError> {
        let options = wait.request(false);
        let deadline = options.deadline;
        let mut tools = Vec::new();
        let mut bytes = 0;
        let mut cursor: Option<String> = None;
        loop {
            let mut params = Object::new();
            if let Some(cursor) = cursor.take() {
                params.insert("cursor".to_owned(), cursor.into());
            }
            let options = RequestOptions {
                deadline,
                ..wait.request(false)
            };
            let outcome = self
                .server
                .session
                .request("tools/list", self.params(params), options)
                .await;
            let Outcome::Result {
                mut result,
                bytes: size,
                ..
            } = outcome
            else {
                return Err(self.failure("tools/list", &outcome));
            };
            bytes += size;
            if bytes > self.max_list_bytes {
                return Err(ConnectError::new(format!(
                    "the list of tools of the MCP server takes more than {} bytes over all its pages",
                    self.max_list_bytes
                )));
            }
            let Some(Value::Array(page)) = result.get_mut("tools").map(Value::take) else {
                return Err(ConnectError::new(
                    "the MCP server answered tools/list without a list of tools",
                ));
            };
            let empty = page.is_empty();
            for tool in page {
                if tools.len() == MAX_TOOLS {
                    return Ok(Listed { tools, capped: true });
                }
                tools.push(tool);
            }
            cursor = result.get("nextCursor").and_then(Value::as_str).map(str::to_owned);
            if cursor.is_none() || empty {
                return Ok(Listed { tools, capped: false });
            }
        }
    }

    pub async fn call_tool(&self, name: &str, arguments: &Object, with: CallOptions) -> Outcome {
        let mut params = Object::new();
        params.insert("name".to_owned(), name.into());
        params.insert("arguments".to_owned(), arguments.clone().into());
        let options = RequestOptions {
            deadline: with.timeout.map(|timeout| Instant::now() + timeout),
            limit_ms: with.timeout.map(millis),
            stop: with.stop,
            call: true,
            unqueued: false,
        };
        match self
            .server
            .session
            .request("tools/call", self.params(params), options)
            .await
        {
            Outcome::NotJson => Outcome::Rpc {
                code: Some(-32700.0),
                message: NOT_JSON.to_owned(),
            },
            Outcome::Result { result, bytes, .. } => {
                if self.modern() && result.get("resultType").is_some_and(|kind| kind == "input_required") {
                    return Outcome::InputRequired;
                }
                let (result, truncated) = cut_text(result, with.max_bytes);
                Outcome::Result {
                    result,
                    truncated,
                    bytes,
                }
            }
            other => other,
        }
    }

    /// The health check: ping, or server/discover in the 2026-07-28 era, which removed ping.
    pub async fn health(&self, wait: WaitOptions) -> Health {
        let step = if self.modern() { "server/discover" } else { "ping" };
        let outcome = self
            .server
            .session
            .request(step, self.params(Object::new()), wait.request(true))
            .await;
        let status = match &outcome {
            Outcome::Http(error) => error.status,
            _ => None,
        };
        let state = match (status, &outcome) {
            (Some(401.0), _) => "refused",
            (Some(403.0), _) => "forbidden",
            (Some(429.0), _) | (_, Outcome::Result { .. } | Outcome::Rpc { .. }) => "up",
            _ => "down",
        };
        Health { state, step, status }
    }

    /// Tells `watcher` once when the server is gone, also one that comes after.
    pub fn on_end(&self, watcher: Box<dyn FnOnce(&End) + Send>) {
        self.server.session.on_end(watcher);
    }

    /// The last lines that the program wrote to stderr, for the owner's terminal only.
    pub fn stderr_tail(&self, count: usize) -> Vec<String> {
        self.server.tail.lines(count)
    }

    /// Ends the server; gives how it ended once it is gone.
    pub async fn close(&self) -> End {
        self.server.close().await
    }
}

/// `^\d{4}-\d{2}-\d{2}$`.
fn is_version(text: &str) -> bool {
    text.len() == 10
        && text.bytes().enumerate().all(|(i, b)| {
            if i == 4 || i == 7 {
                b == b'-'
            } else {
                b.is_ascii_digit()
            }
        })
}

/// The text of a content part that carries text.
fn text_of(part: &mut Value) -> Option<&mut Value> {
    let kind = part.get("type").and_then(Value::as_str).map(str::to_owned);
    let text = match kind.as_deref() {
        Some("text") => part.get_mut("text"),
        Some("resource") => part.get_mut("resource").and_then(|resource| resource.get_mut("text")),
        _ => None,
    };
    text.filter(|text| text.is_string())
}

/// The texts of a result share `max_bytes`, in order: the text that passes it is cut and every later part is left out,
/// so the cut is always the end of the answer. Gives whether it was cut.
fn cut_text(mut result: Value, max_bytes: usize) -> (Value, bool) {
    let Some(content) = result.get_mut("content").and_then(Value::as_array_mut) else {
        return (result, false);
    };
    let mut left = max_bytes;
    let mut cut = None;
    for (i, part) in content.iter_mut().enumerate() {
        let Some(text) = text_of(part) else { continue };
        let value = text.as_str().unwrap_or_default();
        if value.len() <= left {
            left -= value.len();
            continue;
        }
        let kept = cut_bytes(value, left).0.to_owned();
        *text = kept.into();
        cut = Some(i + usize::from(left > 0));
        break;
    }
    let truncated = cut.is_some();
    if let Some(end) = cut {
        content.truncate(end);
    }
    (result, truncated)
}

/// Starts a local MCP server and finds its era. The limit and the stop end the wait: the program is killed.
pub async fn connect_stdio(options: StdioOptions) -> Result<Client, ConnectError> {
    if options.stop.as_ref().is_some_and(|stop| *stop.borrow()) {
        return Err(ConnectError::new(STOPPED));
    }
    let StdioOptions {
        argv,
        env,
        cwd,
        stop,
        limit,
        max_message_bytes,
        max_list_bytes,
        hidden,
        on_activity,
    } = options;
    let server = stdio::Server::start(&argv, &env, &cwd, max_message_bytes, hidden.clone(), on_activity)
        .map_err(ConnectError::new)?;
    let mut client = Client {
        server,
        era: String::new(),
        name: String::new(),
        version: String::new(),
        max_message_bytes,
        max_list_bytes,
        hidden,
    };
    let deadline = Instant::now() + limit;
    let wait = WaitOptions {
        stop: stop.clone(),
        limit: Some(limit),
    };
    if let Err(mut error) = client.negotiate(&wait, deadline).await {
        client.server.kill().await;
        if stop.is_some_and(|stop| *stop.borrow()) {
            error = ConnectError::new(STOPPED);
        } else if Instant::now() >= deadline {
            let seconds = js::number_text(millis(limit) as f64 / 1000.0);
            let message = format!("the MCP server was not ready within {seconds} seconds");
            error = ConnectError {
                timed_out: true,
                ..ConnectError::new(message)
            };
        }
        error.tail = Some(client.server.tail.clone());
        return Err(error);
    }
    Ok(client)
}

#[cfg(test)]
mod tests;
