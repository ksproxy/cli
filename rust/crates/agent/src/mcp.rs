//! src/mcp.js: the MCP protocol, one message at a time, and `ksproxy mcp` over stdin and stdout.

use crate::expose::Only;
use crate::session_tools::SessionStamp;
use crate::stdio::{Lines, Output, Signals, StopSwitch, next_signal};
use crate::tools::{self, CallContext, KeyFile, Stderr};
use ksp_base::broker::Answer;
use ksp_base::checks::InventoryError;
use ksp_base::traits::{Boxed, Kinds, SessionLink, Stop};
use ksp_base::trust::{MAX_FILE_BYTES, read_limited_file};
use ksp_base::{Env, Object, js, own, paths, session};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite};

/// The version that `initialize` names.
pub const SERVER_VERSION: &str = env!("CARGO_PKG_VERSION");

// What an internal error says in place of the text of a panic of a kind.
const UNLISTED: &str = "the tool list could not be made";

const PROTOCOL_VERSIONS: [&str; 3] = ["2024-11-05", "2025-03-26", "2025-06-18"];
const LATEST: &str = "2025-06-18";

/// How often, once its client is initialized, a server checks whether the tool list changed.
pub const LIST_POLL: Duration = Duration::from_millis(2000);
const LIST_CHANGED: &str = "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/tools/list_changed\"}\n";
// How many lines are read ahead while a call runs, as `readline` of Node holds them.
const READ_AHEAD: usize = 1024;
// How long after the output got something to write it is waited for to be taken before the next message is looked at:
// a client that is gone says so within it, and then its call never starts.
const WRITE_WAIT: Duration = Duration::from_millis(100);

// Asked after an answer was pushed. The time counts from the first line that is not yet taken: an answer pushed a moment
// before is still waited for, and a client that reads late holds up no call, as its time has passed.
pub(crate) fn write_wait<W: AsyncWrite + Unpin>(out: &Output<W>) -> Duration {
    WRITE_WAIT.saturating_sub(out.unflushed_for())
}

/// `loadInventory(file)` of the part inventory, which the program hands over.
pub type LoadInventory = dyn Fn(&str) -> Result<Object, InventoryError> + Send + Sync;

/// The instructions of `initialize`.
pub fn instructions_for(env: &Env) -> Result<String, String> {
    let start = paths::start_command(env)?;
    Ok(format!(
        "Run commands on the ssh servers, Kubernetes clusters, local folders and service targets (databases, queues and HTTP APIs) the user has opened. Call list_targets first. Every call is checked against a per-target allowlist and logged. If there is no active session, ask the user to run \"{start}\"."
    ))
}

/// The inventory as the tool listing needs it. No file holds no target; a file that cannot be read or is not a valid
/// inventory gives None, and then every tool is listed.
pub fn inventory_for_tools(env: &Env, load: &LoadInventory) -> Result<Option<Object>, String> {
    let file = paths::inventory_path(env)?;
    if !std::path::Path::new(&file).exists() {
        return Ok(Some(Object::new()));
    }
    // The load asks the kinds about every target: a panic there is an inventory that cannot be read, as a throw in Node.
    Ok(tools::contain(|| load(&file).ok()).flatten())
}

/// The kinds of what `inventory_for_tools` gave: `kinds`, those of ksproxy, then the own ones of the inventory, or of
/// the session that runs when the inventory could not be read. They are for names and texts only. A loaded inventory
/// gives its targets alone, so the names and texts of its own kinds are read from the file, which was just checked.
pub(crate) fn tool_kinds(kinds: &Kinds, env: &Env, inventory: Option<&Object>) -> Result<Kinds, String> {
    let kinds = match inventory {
        Some(_) => {
            let file = paths::inventory_path(env)?;
            let bytes = read_limited_file(&file, false, MAX_FILE_BYTES).ok();
            let raw = bytes.and_then(|bytes| js::parse(&String::from_utf8_lossy(&bytes)).ok());
            own::raw_kinds(kinds, &raw.unwrap_or_default())
        }
        None => {
            let dir = paths::session_dir(env)?;
            let session = session::live_session(&dir, session::is_live);
            tools::kinds_of_session(kinds, &session.unwrap_or_default())
        }
    };
    Ok(kinds)
}

/// Whether the inventory may give the agent tools of a live session.
pub fn may_have_mcp(inventory: Option<&Object>) -> bool {
    inventory.is_none_or(|i| i.get("mcp").and_then(Value::as_array).is_some_and(|m| !m.is_empty()))
}

/// The tool list of `tools/list`: the fixed tools for the inventory, then the tools of the live session.
/// `only`: the targets that the caller sees.
pub fn listed_tools(kinds: &Kinds, env: &Env, load: &LoadInventory, only: Option<&Only>) -> Result<Vec<Value>, String> {
    let inventory = inventory_for_tools(env, load)?;
    let direct = if may_have_mcp(inventory.as_ref()) {
        tools::direct_tools(kinds, env, only)
    } else {
        Vec::new()
    };
    let kinds = tool_kinds(kinds, env, inventory.as_ref())?;
    let inventory = inventory.map(Value::Object);
    Ok(tools::tool_definitions(&kinds, inventory.as_ref(), &direct, only))
}

/// What a `tools/call` is made with.
#[derive(Default, Clone)]
pub struct How {
    /// `{ from, client }` of a message that came over the network.
    pub origin: Option<Object>,
    /// Ends a program that a call runs here.
    pub signal: Option<Stop>,
    /// The call of a server on stdin and stdout: the signal also ends the waits for `ksproxy start`, and a program
    /// that runs here ends with its session.
    pub stdio: bool,
}

impl How {
    /// A message of the network listener. Its call runs as one of `ksproxy mcp` does, outside `start`: its waits for
    /// the session end at the close of the listener, and a program that runs here ends with its session.
    pub fn listener(origin: Object, stop: Stop) -> How {
        How {
            origin: Some(origin),
            signal: Some(stop),
            stdio: true,
        }
    }
}

/// What answers `initialize`, `tools/list` and `tools/call`: one project, or every project.
pub trait Backend: Send + Sync {
    fn instructions(&self) -> Result<String, String>;
    fn tools(&self) -> Result<Vec<Value>, String>;
    fn call<'a>(&'a self, name: &'a str, args: &'a Value, how: How) -> Boxed<'a, Answer>;
}

/// The backend of the project of `env`.
pub struct OneProject<'a> {
    pub kinds: &'a Kinds,
    pub link: &'a dyn SessionLink,
    pub env: &'a Env,
    pub load_inventory: &'a LoadInventory,
    pub stderr: &'a Stderr<'a>,
    /// The key file of a listener that runs.
    pub key_file: &'a KeyFile,
    /// What the caller sees, for one of `ksproxy expose`; None for everything.
    pub only: Option<Only>,
}

impl Backend for OneProject<'_> {
    fn instructions(&self) -> Result<String, String> {
        instructions_for(self.env)
    }

    fn tools(&self) -> Result<Vec<Value>, String> {
        listed_tools(self.kinds, self.env, self.load_inventory, self.only.as_ref())
    }

    fn call<'a>(&'a self, name: &'a str, args: &'a Value, how: How) -> Boxed<'a, Answer> {
        let mut context = CallContext::new(self.kinds, self.link, self.env, self.stderr, self.key_file);
        context.only.clone_from(&self.only);
        context.origin = how.origin;
        if how.stdio {
            context.leave.clone_from(&how.signal);
            context.watch_session = true;
        }
        context.signal = how.signal;
        Box::pin(async move { tools::call_tool(name, args, &context).await })
    }
}

fn failure(id: Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

fn success(id: Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

fn valid_id(id: &Value) -> bool {
    id.is_string() || id.is_number()
}

// What a message is before it is carried out.
enum Shape<'a> {
    // A response or a notification: nothing is answered.
    Silent,
    // A message that is no request.
    Invalid(Value),
    Request {
        id: &'a Value,
        method: &'a str,
        params: Option<&'a Value>,
    },
}

fn shape(message: &Value) -> Shape<'_> {
    let object = message.as_object();
    if let Some(object) = object
        && !object.contains_key("method")
        && (object.contains_key("result") || object.contains_key("error"))
    {
        return Shape::Silent;
    }
    let method = object
        .filter(|o| o.get("jsonrpc").is_some_and(|v| v == "2.0"))
        .and_then(|o| o.get("method"))
        .and_then(Value::as_str);
    let (Some(object), Some(method)) = (object, method) else {
        let id = object.and_then(|o| o.get("id")).filter(|id| valid_id(id));
        return Shape::Invalid(failure(id.cloned().unwrap_or_default(), -32600, "Invalid Request"));
    };
    match object.get("id") {
        None => Shape::Silent,
        Some(id) if !valid_id(id) => Shape::Invalid(failure(Value::Null, -32600, "Invalid Request")),
        Some(id) => Shape::Request {
            id,
            method,
            params: object.get("params"),
        },
    }
}

/// One message and its response, or None where nothing is answered. `list_changed` declares `tools.listChanged` at
/// `initialize`: only the servers on stdin and stdout can push that notification.
pub async fn handle_message(message: &Value, backend: &dyn Backend, how: How, list_changed: bool) -> Option<Value> {
    let (id, method, params) = match shape(message) {
        Shape::Silent => return None,
        Shape::Invalid(response) => return Some(response),
        Shape::Request { id, method, params } => (id.clone(), method, params),
    };
    let field = |key: &str| params.and_then(Value::as_object).and_then(|p| p.get(key));
    let internal = |id: Value, problem: String| failure(id, -32603, &format!("Internal error: {problem}"));
    Some(match method {
        "initialize" => {
            let asked = field("protocolVersion").and_then(Value::as_str);
            let version = asked.filter(|v| PROTOCOL_VERSIONS.contains(v)).unwrap_or(LATEST);
            let tools = if list_changed {
                json!({"listChanged": true})
            } else {
                json!({})
            };
            match backend.instructions() {
                Ok(instructions) => success(
                    id,
                    json!({
                        "protocolVersion": version,
                        "capabilities": {"tools": tools},
                        "serverInfo": {"name": "ksproxy", "version": SERVER_VERSION},
                        "instructions": instructions,
                    }),
                ),
                Err(problem) => internal(id, problem),
            }
        }
        "ping" => success(id, json!({})),
        "tools/list" => match tools::contain(|| backend.tools()).unwrap_or_else(|| Err(UNLISTED.to_owned())) {
            Ok(tools) => success(id, json!({"tools": tools})),
            Err(problem) => internal(id, problem),
        },
        "tools/call" => {
            let name = field("name").and_then(Value::as_str);
            let args = field("arguments");
            let Some(name) = name.filter(|_| args.is_none_or(Value::is_object)) else {
                return Some(failure(id, -32602, "Invalid params"));
            };
            let empty = json!({});
            let answer = backend.call(name, args.unwrap_or(&empty), how).await;
            success(
                id,
                json!({"content": [{"type": "text", "text": answer.text}], "isError": answer.is_error}),
            )
        }
        other => failure(id, -32601, &format!("Method not found: {other}")),
    })
}

/// A line that is read: the message, or the answer to a line that cannot be read as one.
pub enum Line {
    Message(Value),
    Answer(Option<Value>),
}

/// One line of the input, which is not blank.
pub fn read_line(line: &str) -> Line {
    if let Ok(message) = js::parse(line) {
        return Line::Message(message);
    }
    let parse_error = |id: Value| failure(id, -32700, "Parse error");
    // Node reads half of a surrogate pair, Rust does not: nothing is carried out, but the client gets the answer of
    // its request (DIFFERENCES.md).
    Line::Answer(match js::parse_lossy(line) {
        Ok(message) => match shape(&message) {
            Shape::Silent => None,
            Shape::Invalid(response) => Some(response),
            Shape::Request { id, .. } => Some(parse_error(id.clone())),
        },
        Err(_) => Some(parse_error(Value::Null)),
    })
}

/// The line of a response.
pub fn response_line(response: &Value) -> String {
    format!("{}\n", js::stringify(response))
}

/// What a `ListWatch` asks about a tool list.
pub trait ListSource {
    /// Whether the list is watched at all.
    fn watches(&mut self) -> bool;
    /// A text that changes whenever the list may have changed, at the cost of no `ps` and no inventory.
    fn stamp(&mut self) -> Result<String, String>;
    fn tools(&mut self) -> Result<Vec<Value>, String>;
}

/// The list of the one project of `env`.
pub struct OneList<'a> {
    pub kinds: &'a Kinds,
    pub env: &'a Env,
    pub load_inventory: &'a LoadInventory,
    pub session: SessionStamp,
}

impl ListSource for OneList<'_> {
    fn watches(&mut self) -> bool {
        inventory_for_tools(self.env, self.load_inventory).is_ok_and(|i| may_have_mcp(i.as_ref()))
    }

    fn stamp(&mut self) -> Result<String, String> {
        let dir = paths::session_dir(self.env)?;
        self.session.stamp(&dir).map_err(|error| error.to_string())
    }

    fn tools(&mut self) -> Result<Vec<Value>, String> {
        listed_tools(self.kinds, self.env, self.load_inventory, None)
    }
}

/// What a server keeps to tell its client that the tool list changed.
pub struct ListWatch<S> {
    source: S,
    declared: bool,
    started: bool,
    given: Option<String>,
    stamp: Option<String>,
}

impl<S: ListSource> ListWatch<S> {
    pub fn new(source: S) -> Self {
        ListWatch {
            source,
            declared: false,
            started: false,
            given: None,
            stamp: None,
        }
    }

    /// At `initialize`: whether `listChanged` is declared.
    pub fn declare(&mut self) -> bool {
        self.declared = self.source.watches();
        self.declared
    }

    /// At `notifications/initialized`: the poll starts when `listChanged` was declared.
    pub fn start(&mut self) {
        self.started = self.declared;
    }

    pub fn started(&self) -> bool {
        self.started
    }

    /// Keeps the list of a `tools/list` answer.
    pub fn gave(&mut self, tools: &Value) {
        self.given = Some(js::stringify(tools));
    }

    /// One look: the notification when the list differs from the last one given or announced.
    pub fn tick(&mut self) -> Option<&'static str> {
        let stamp = self.source.stamp().ok()?;
        if self.stamp.as_ref() == Some(&stamp) {
            return None;
        }
        self.stamp = Some(stamp);
        let listed = tools::contain(|| self.source.tools())?.ok()?;
        let now = js::stringify(&Value::Array(listed));
        if self.given.as_ref().is_none_or(|given| *given == now) {
            return None;
        }
        self.given = Some(now);
        Some(LIST_CHANGED)
    }

    // What one message does to the watch: before it is carried out, and with its response.
    pub(crate) fn before(&mut self, message: &Value) -> bool {
        message.get("method").is_some_and(|m| m == "initialize") && self.declare()
    }

    pub(crate) fn after(&mut self, message: &Value, response: Option<&Value>) {
        let method = message.get("method").and_then(Value::as_str);
        if method == Some("notifications/initialized") && response.is_none() {
            self.start();
        }
        if method == Some("tools/list")
            && let Some(tools) = response.and_then(|r| r.get("result")).and_then(|r| r.get("tools"))
        {
            self.gave(tools);
        }
    }
}

/// Serves one backend, one message after the other, until the input ends, the client is gone or a signal comes, and
/// gives the exit code.
///
/// - The input ends: every call that was read is answered first, and the output has taken each answer. Then 0.
/// - The client is gone, or a signal comes: nothing is written any more, and no other message is taken. The server ends
///   once the running call has ended, so its end is in the log. A second signal does not wait.
///
/// The input may still be open then, so the caller ends the process.
pub async fn serve<R, W, S>(
    input: R,
    output: W,
    backend: &dyn Backend,
    mut watch: ListWatch<S>,
    poll: Duration,
    signals: &mut Signals,
) -> i32
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
    S: ListSource,
{
    let (mut lines, mut out) = (Lines::new(input), Output::new(output));
    let mut switch = StopSwitch::default();
    let mut ticks = tokio::time::interval(poll);
    ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    // What was read while a call ran, and whether the input ended.
    let mut ahead = VecDeque::new();
    let mut ended = false;
    while switch.code().is_none() {
        let line = match ahead.pop_front() {
            Some(line) => line,
            None if ended => break,
            None => tokio::select! {
                biased;
                number = next_signal(signals) => {
                    if switch.signalled(number) { break }
                    continue;
                }
                written = out.drain(), if !out.idle() => {
                    if written.is_err() { switch.client_gone() }
                    continue;
                }
                line = lines.next() => match line {
                    Ok(Some(line)) => line,
                    Ok(None) => break,
                    Err(_) => { switch.client_gone(); break }
                },
                _ = ticks.tick(), if watch.started() => {
                    if let Some(changed) = watch.tick() { out.push(changed) }
                    continue;
                }
            },
        };
        if js::trim(&line).is_empty() {
            continue;
        }
        let response = match read_line(&line) {
            Line::Answer(response) => response,
            Line::Message(message) => {
                let list_changed = watch.before(&message);
                let how = How {
                    origin: None,
                    signal: Some(switch.signal()),
                    stdio: true,
                };
                let mut handled = std::pin::pin!(handle_message(&message, backend, how, list_changed));
                // The call is awaited to its end; a stop reaches it through its signal.
                let response = loop {
                    tokio::select! {
                        biased;
                        number = next_signal(signals) => {
                            if switch.signalled(number) { return switch.code().unwrap_or(0) }
                        }
                        // Nothing is written to a client that is gone: its error can stay, and would be all that is looked at.
                        written = out.drain(), if switch.code().is_none() && !out.idle() => {
                            if written.is_err() { switch.client_gone() }
                        }
                        response = &mut handled => break response,
                        // A client whose input fails is gone, and the running call hears it.
                        line = lines.next(), if !ended && ahead.len() < READ_AHEAD => match line {
                            Ok(Some(line)) => ahead.push_back(line),
                            Ok(None) => ended = true,
                            Err(_) => { switch.client_gone(); ended = true }
                        },
                        _ = ticks.tick(), if watch.started() => {
                            if switch.code().is_none() && let Some(changed) = watch.tick() { out.push(changed) }
                        }
                    }
                };
                let watched = watch.started();
                watch.after(&message, response.as_ref());
                if watch.started() && !watched {
                    ticks.reset();
                }
                response
            }
        };
        if let Some(response) = response
            && switch.code().is_none()
        {
            out.push(&response_line(&response));
            let wait = write_wait(&out);
            if let Ok(Err(_)) = tokio::time::timeout(wait, out.drain()).await {
                switch.client_gone();
            }
        }
    }
    // The answers that the client has not taken yet.
    while switch.code().is_none() && !out.idle() {
        tokio::select! {
            number = next_signal(signals) => { switch.signalled(number); }
            written = out.drain() => {
                if written.is_err() { switch.client_gone() }
            }
        }
    }
    switch.code().unwrap_or(0)
}
