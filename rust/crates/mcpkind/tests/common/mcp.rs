//! The HTTP mode of test/fixtures/mcp-server.js, behind the loopback server: path /mcp, one message in each POST,
//! answered by a JSON body or, with `sse`, a stream. The options are those of the JavaScript file.

// Each test program uses its own part of it.
#![allow(dead_code)]

use super::http::{Got, Server, Step, head, reply};
use ksp_base::js;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc::UnboundedSender;

pub const ERROR_BODY: &str = "the stand-in error body mcp-B0DY-9f3c-unmistakable";
pub const METADATA_PATH: &str = "/.well-known/oauth-protected-resource/mcp";
const MODERN: &str = "2026-07-28";
const REMOVED: [&str; 3] = ["ping", "logging/setLevel", "notifications/roots/list_changed"];
const KNOWN: [&str; 4] = ["initialize", "ping", "tools/list", "tools/call"];

/// Whether a token is taken.
pub type Accept = Box<dyn Fn(&str) -> bool + Send + Sync>;

/// The bearer tokens that the OAuth mode takes, and those that lack a scope.
#[derive(Default)]
pub struct Tokens {
    pub good: HashSet<String>,
    pub short: HashSet<String>,
    /// Takes a token that `good` does not hold.
    pub accept: Option<Accept>,
}

#[derive(Default)]
struct State {
    options: Value,
    known: HashSet<String>,
    issued: u32,
    initializes: u32,
    carried: u64,
    initialized: bool,
    base: String,
    /// The stream of the call that waits for the answer to `ask-1`, and its head.
    asking: Option<(Value, Stream)>,
}

pub struct McpHttp {
    server: Server,
    pub url: String,
    pub base: String,
    state: Arc<Mutex<State>>,
    pub tokens: Arc<Mutex<Tokens>>,
}

#[derive(Clone)]
struct Stream {
    steps: UnboundedSender<Step>,
    sse: bool,
    keep_open: bool,
    session: Option<String>,
    delay: Option<Duration>,
}

impl Stream {
    fn put(&self, step: Step) {
        self.steps.send(step).ok();
    }

    fn write(&self, text: impl Into<Vec<u8>>) {
        self.put(Step::Write(text.into()));
    }

    fn headers<'a>(&'a self, kind: &'a str) -> Vec<(&'a str, &'a str)> {
        let mut out = vec![("content-type", kind)];
        out.extend(self.session.as_deref().map(|id| ("mcp-session-id", id)));
        out
    }

    /// The head of a stream, sent before anything it holds.
    fn open(&self) {
        if self.sse {
            self.write(format!("{}\r\n", head(200, &self.headers("text/event-stream"))));
        }
    }

    /// A message of the server that is not the answer: in a stream only.
    fn event(&self, message: &Value) {
        if self.sse {
            self.write(event(message));
        }
    }

    /// The answer, which ends the request.
    fn answer(&self, message: &Value) {
        if let Some(delay) = self.delay {
            self.put(Step::Wait(delay));
        }
        if !self.sse {
            for step in reply(200, &self.headers("application/json"), &js::stringify(message)) {
                self.put(step);
            }
            return;
        }
        self.write(event(message));
        if self.keep_open {
            self.put(Step::Hold);
        }
    }
}

fn event(message: &Value) -> String {
    format!("data: {}\n\n", js::stringify(message))
}

fn note(n: usize) -> String {
    let data = format!("note {n}");
    event(&json!({ "jsonrpc": "2.0", "method": "notifications/message", "params": { "data": data } }))
}

fn plain(steps: &UnboundedSender<Step>, delay: Option<Duration>, status: u16, headers: &[(&str, &str)], body: &str) {
    let delayed = delay.map(Step::Wait);
    for step in delayed.into_iter().chain(reply(status, headers, body)) {
        steps.send(step).ok();
    }
}

fn number(options: &Value, key: &str) -> Option<u64> {
    options.get(key).and_then(Value::as_u64)
}

fn flag(options: &Value, key: &str) -> bool {
    options.get(key).and_then(Value::as_bool) == Some(true)
}

fn text<'a>(options: &'a Value, key: &str) -> Option<&'a str> {
    options.get(key).and_then(Value::as_str)
}

fn listed(options: &Value, key: &str, what: &str) -> bool {
    options[key]
        .as_array()
        .is_some_and(|list| list.iter().any(|one| one == what))
}

/// The options of one request: those of the call's `standIn` go over the server's.
fn mode_of(options: &Value, message: &Value) -> Value {
    let mut mode = options.clone();
    if message["method"] == "tools/call"
        && let Some(own) = message["params"]["arguments"]["standIn"].as_object()
    {
        for (key, value) in own {
            mode[key.as_str()] = value.clone();
        }
    }
    mode
}

/// What an SSE stream gets before the answer; true when it gets no answer at all.
fn shape(mode: &Value, stream: &Stream) -> bool {
    if flag(mode, "foreign") {
        // The id of the other call that the test keeps in flight.
        let foreign = json!({ "content": [{ "type": "text", "text": "foreign" }] });
        for other in 1..=4 {
            if other != mode["own"] {
                stream.event(&json!({ "jsonrpc": "2.0", "id": other, "result": foreign }));
            }
        }
    }
    if let Some(flood) = number(mode, "flood") {
        stream.write((0..flood).map(|n| note(n as usize)).collect::<String>());
    }
    if let Some(requests) = number(mode, "requests") {
        let ping = |n| event(&json!({ "jsonrpc": "2.0", "id": format!("flood-{n}"), "method": "ping" }));
        stream.write((0..requests).map(ping).collect::<String>());
    }
    if let Some(size) = number(mode, "bigEvent") {
        let line = format!("data: \"{}\",\n", "x".repeat(91));
        let lines = line.repeat(size.div_ceil(101) as usize);
        stream.write(format!(
            "data: {{\"jsonrpc\": \"2.0\", \"method\": \"notifications/message\", \"params\": {{\"data\": [\n{lines}data: 0]}}}}\n\n"
        ));
    }
    if flag(mode, "closeEarly") || flag(mode, "destroyEarly") {
        stream.write(note(0));
        stream.put(Step::Close);
        return true;
    }
    if let Some(every) = number(mode, "trickleMs") {
        for _ in 0..3000 {
            stream.put(Step::Wait(Duration::from_millis(every)));
            stream.write(note(1));
        }
        stream.put(Step::Hold);
        return true;
    }
    false
}

/// A line that goes on past every limit and never ends.
fn endless(stream: &Stream, id: &Value) {
    let id = js::stringify(id);
    if stream.sse {
        stream.write("data: {\"jsonrpc\": \"2.0\", \"method\": \"notifications/message\", \"params\": {\"data\": \"");
    } else {
        let start = format!(
            "{{\"jsonrpc\": \"2.0\", \"id\": {id}, \"result\": {{\"content\": [{{\"type\": \"text\", \"text\": \""
        );
        stream.write(format!("{}\r\n{start}", head(200, &stream.headers("application/json"))));
    }
    for _ in 0..8 {
        stream.write("x".repeat(65536));
    }
    stream.put(Step::Hold);
}

/// The made-up tools of the stand-in.
fn stand_in_tools(count: u64) -> Vec<Value> {
    (1..=count)
        .map(|i| {
            json!({
                "name": format!("tool_{i}"),
                "description": format!("Tool number {i}"),
                "inputSchema": { "type": "object", "properties": { "key": { "type": "string" } } },
            })
        })
        .collect()
}

fn tools_of(options: &Value) -> Vec<Value> {
    match options.get("tools") {
        Some(Value::Array(tools)) => tools.clone(),
        _ => stand_in_tools(number(options, "tools").unwrap_or(3)),
    }
}

fn sends_header(request: &Got, message: &Value, options: &Value) -> Option<String> {
    let header = |name: &str| request.header(name).map(str::to_owned);
    if header("mcp-protocol-version").as_deref() != Some(MODERN) {
        return Some("MCP-Protocol-Version".to_owned());
    }
    if header("mcp-method").as_deref() != message["method"].as_str() {
        return Some("Mcp-Method".to_owned());
    }
    if message["method"] != "tools/call" {
        return None;
    }
    let name = message["params"]["name"].as_str();
    if header("mcp-name").as_deref() != name {
        return Some("Mcp-Name".to_owned());
    }
    let tools = tools_of(options);
    let tool = tools.iter().find(|tool| tool["name"].as_str() == name)?;
    for (property, schema) in tool["inputSchema"]["properties"].as_object().into_iter().flatten() {
        let Some(wanted) = schema.get("x-mcp-header").and_then(Value::as_str) else {
            continue;
        };
        let value = message["params"]["arguments"].get(property).map(js::to_text);
        if header(&format!("mcp-param-{}", wanted.to_ascii_lowercase())) != value {
            return Some(format!("Mcp-Param-{wanted}"));
        }
    }
    None
}

/// The OAuth mode; true when it answered the request itself.
fn oauth_answer(
    state: &State,
    tokens: &Tokens,
    request: &Got,
    delay: Option<Duration>,
    steps: &UnboundedSender<Step>,
) -> bool {
    let oauth = &state.options["oauth"];
    if !oauth.is_null() && request.path == METADATA_PATH && oauth["authServer"].is_string() {
        let resource = format!("{}/mcp", state.base);
        let document = json!({ "resource": resource, "authorization_servers": [oauth["authServer"]] });
        let json_type = [("content-type", "application/json")];
        plain(steps, None, 200, &json_type, &js::stringify(&document));
        return true;
    }
    if oauth.is_null() || request.path != "/mcp" {
        return false;
    }
    let accepted =
        |token: &str| tokens.good.contains(token) || tokens.accept.as_ref().is_some_and(|accept| accept(token));
    let token = request
        .header("authorization")
        .and_then(|header| header.strip_prefix("Bearer "));
    let verdict = match token {
        Some(token) if tokens.short.contains(token) => "insufficient_scope",
        Some(token) if accepted(token) => return false,
        _ => "refused",
    };
    let mut parts = Vec::new();
    if verdict == "insufficient_scope" {
        parts.push("error=\"insufficient_scope\"".to_owned());
    } else if token.is_some() {
        parts.push("error=\"invalid_token\"".to_owned());
    }
    let challenge = &oauth["challenge"];
    let pointer = match challenge.get("resourceMetadata") {
        Some(Value::Null) => None,
        Some(given) => given.as_str().map(str::to_owned),
        None => Some(format!("{}{METADATA_PATH}", state.base)),
    };
    parts.extend(pointer.map(|pointer| format!("resource_metadata=\"{pointer}\"")));
    parts.extend(text(challenge, "scope").map(|scope| format!("scope=\"{scope}\"")));
    let bearer = if parts.is_empty() {
        "Bearer".to_owned()
    } else {
        format!("Bearer {}", parts.join(", "))
    };
    let status = if verdict == "insufficient_scope" { 403 } else { 401 };
    plain(steps, delay, status, &[("www-authenticate", &bearer)], "");
    true
}

fn rpc_error(
    steps: &UnboundedSender<Step>,
    delay: Option<Duration>,
    status: u16,
    id: &Value,
    code: i32,
    message: &str,
) {
    let body = json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } });
    let json = [("content-type", "application/json")];
    plain(steps, delay, status, &json, &js::stringify(&body));
}

/// A legacy server's session rule; true when it answered the request itself.
fn session_refusal(
    state: &mut State,
    request: &Got,
    message: &Value,
    delay: Option<Duration>,
    steps: &UnboundedSender<Step>,
) -> bool {
    if state.options["sessions"] == false || message["method"] == "initialize" {
        return false;
    }
    let Some(id) = request.header("mcp-session-id") else {
        match text(&state.options, "legacyAnswer") {
            Some("404") => plain(steps, delay, 404, &[], ERROR_BODY),
            Some("405") => plain(steps, delay, 405, &[("allow", "GET, DELETE")], ERROR_BODY),
            Some("method-not-found") => rpc_error(steps, delay, 200, &message["id"], -32601, "Method not found"),
            _ => rpc_error(
                steps,
                delay,
                400,
                &message["id"],
                -32000,
                "Bad Request: Mcp-Session-Id header is required",
            ),
        }
        return true;
    };
    if !state.known.contains(id) {
        plain(steps, delay, 404, &[], ERROR_BODY);
        return true;
    }
    if message.get("id").is_none() || !message["method"].is_string() {
        return false;
    }
    state.carried += 1;
    let expires = state.options["expireAt"]
        .as_array()
        .is_some_and(|list| list.iter().any(|at| at.as_u64() == Some(state.carried)));
    if !expires {
        return false;
    }
    state.known.remove(id);
    plain(steps, delay, 404, &[], ERROR_BODY);
    true
}

/// What the stand-in answers to a request with this method.
fn respond(state: &mut State, mode: &Value, message: &Value, stream: Stream) {
    let legacy = text(&state.options, "era") == Some("legacy");
    let id = message["id"].clone();
    let method = message["method"].as_str().unwrap_or_default();
    let params = &message["params"];
    let server_info = state
        .options
        .get("serverInfo")
        .cloned()
        .unwrap_or_else(|| json!({ "name": "stand-in", "version": "1.0.0" }));
    let result = |mut value: Value| {
        if !legacy {
            value["resultType"] = "complete".into();
        }
        stream.answer(&json!({ "jsonrpc": "2.0", "id": id, "result": value }));
    };
    let error = |code: i32, message: &str| {
        stream.answer(&json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } }));
    };
    if !legacy {
        match method {
            "initialize" => return error(-32601, "Method not found"),
            "server/discover" => {
                return result(json!({
                    "supportedVersions": [MODERN], "capabilities": { "tools": {} }, "serverInfo": server_info,
                }));
            }
            _ => {}
        }
    } else if method == "initialize" {
        match text(&state.options, "initialize") {
            Some("refuse") => return error(-32602, "Unsupported protocol version \u{1b}[31mred\u{1b}[0m"),
            Some("no-version") => return result(json!({ "capabilities": {}, "serverInfo": server_info })),
            _ => {
                let version = text(&state.options, "version").unwrap_or("2025-11-25");
                return result(
                    json!({ "protocolVersion": version, "capabilities": { "tools": {} }, "serverInfo": server_info }),
                );
            }
        }
    } else if !state.initialized && KNOWN.contains(&method) {
        return error(-32002, "Server not initialized");
    }
    match method {
        "ping" if legacy => {
            if flag(&state.options, "pingError") {
                error(-32603, "ping failed");
            } else {
                result(json!({}));
            }
        }
        "tools/list" => {
            let cursor: usize = params["cursor"].as_str().and_then(|c| c.parse().ok()).unwrap_or(0);
            if text(&state.options, "listAnswer") == Some("endless") {
                endless(&stream, &id);
            } else if let Some(size) = number(&state.options, "fatPages") {
                let page = cursor + 1;
                let description = "f".repeat(size as usize);
                let tool = json!({ "name": format!("fat_{page}"), "description": description, "inputSchema": { "type": "object" } });
                result(json!({ "tools": [tool], "nextCursor": page.to_string() }));
            } else {
                let now = tools_of(&state.options);
                let size = number(&state.options, "pageSize").map_or(now.len(), |size| size as usize);
                let page: Vec<Value> = now.iter().skip(cursor).take(size).cloned().collect();
                let mut value = json!({ "tools": page });
                if cursor + size < now.len() {
                    value["nextCursor"] = (cursor + size).to_string().into();
                }
                result(value);
            }
        }
        "tools/call" => {
            let slow = number(&state.options, "slowCallMs");
            if let Some(time) = slow {
                stream.put(Step::Wait(Duration::from_millis(time)));
            }
            if flag(mode, "pingClient") {
                stream.event(&json!({ "jsonrpc": "2.0", "id": "ping-1", "method": "ping" }));
            }
            if flag(mode, "notify") {
                for line in [
                    json!({ "jsonrpc": "2.0", "method": "notifications/progress", "params": { "progress": 1 } }),
                    json!({ "jsonrpc": "2.0", "id": null, "method": "notifications/odd" }),
                    json!({ "jsonrpc": "2.0", "id": 999, "result": { "content": [] } }),
                    json!(42),
                    json!([1, 2]),
                    json!(null),
                ] {
                    stream.event(&line);
                }
            }
            if text(mode, "callLine") == Some("not-json") {
                stream.write(format!(
                    "data: {{\"jsonrpc\": \"2.0\", \"id\": {}, \"result\": \n\n",
                    js::stringify(&id)
                ));
                stream.put(Step::Hold);
            } else if text(mode, "callLine") == Some("endless") {
                endless(&stream, &id);
            } else if let Some(asked) = text(mode, "askInput") {
                let ask = json!({ "message": "Which project?" });
                if legacy {
                    stream.event(&json!({ "jsonrpc": "2.0", "id": "ask-1", "method": asked, "params": ask }));
                    state.asking = Some((id.clone(), stream.clone()));
                } else {
                    let requests = json!({ "ask": { "method": asked, "params": ask } });
                    stream.answer(&json!({
                        "jsonrpc": "2.0", "id": id, "result": { "resultType": "input_required", "inputRequests": requests },
                    }));
                }
            } else {
                let name = params["name"].as_str().unwrap_or_default();
                let called = format!("called {name} with {}", js::stringify(&params["arguments"]));
                result(json!({ "content": [{ "type": "text", "text": called }], "isError": false }));
            }
        }
        _ => error(-32601, "Method not found"),
    }
}

fn handle(state: &mut State, tokens: &Tokens, request: &Got, steps: &UnboundedSender<Step>) {
    let message = js::parse(&request.body).unwrap_or(Value::Null);
    let mut mode = mode_of(&state.options, &message);
    mode["own"] = message["id"].clone();
    let delay = number(&mode, "delayMs").map(Duration::from_millis);
    let legacy = text(&state.options, "era") == Some("legacy");
    let what = if request.method == "DELETE" {
        "DELETE"
    } else {
        message["method"].as_str().unwrap_or("answers")
    };
    if oauth_answer(state, tokens, request, delay, steps) {
        return;
    }
    if request.path.split('?').next() != Some("/mcp") {
        return plain(steps, delay, 404, &[], ERROR_BODY);
    }
    if listed(&state.options, "hang", what) {
        steps.send(Step::Hold).ok();
        return;
    }
    if !legacy && REMOVED.contains(&what) {
        return plain(steps, delay, 404, &[], ERROR_BODY);
    }
    let elsewhere = format!("{}/elsewhere", state.base);
    if flag(&state.options, "redirect") {
        return plain(steps, delay, 307, &[("location", &elsewhere)], ERROR_BODY);
    }
    if request.method == "DELETE" {
        state.known.remove(request.header("mcp-session-id").unwrap_or_default());
        let status = number(&state.options, "deleteAnswer").unwrap_or(200);
        return plain(steps, delay, status as u16, &[], "");
    }
    if !message.is_object() {
        return plain(steps, delay, 400, &[], ERROR_BODY);
    }
    if let Some(status) = number(&mode, "status") {
        let mut headers = Vec::new();
        headers.extend(text(&mode, "retryAfter").map(|after| ("retry-after", after)));
        if (300..400).contains(&status) {
            headers.push(("location", &elsewhere));
        }
        let body = if status >= 300 { ERROR_BODY } else { "" };
        return plain(steps, delay, status as u16, &headers, body);
    }
    let id = &message["id"];
    let authorization = request.header("authorization").unwrap_or_default();
    if flag(&mode, "echoAuth") {
        let said = format!("the credential {authorization} is refused");
        return rpc_error(steps, delay, 200, id, -32001, &said);
    }
    let json_type = [("content-type", "application/json")];
    if flag(&mode, "echoAuthResult") {
        let text = js::stringify(&authorization.into());
        let text = &text[1..text.len() - 1];
        let slashed = text.replace('/', "\\/");
        let signs = text
            .replace('<', "\\u003c")
            .replace('>', "\\u003e")
            .replace('&', "\\u0026");
        let forms = [authorization, text, &slashed, &signs].join("\n");
        let content = json!([{ "type": "text", "text": forms }]);
        let answer = json!({ "jsonrpc": "2.0", "id": id, "result": { "content": content } });
        return plain(steps, delay, 200, &json_type, &js::stringify(&answer));
    }
    if flag(&mode, "html") {
        return plain(
            steps,
            delay,
            200,
            &[("content-type", "text/html")],
            "<html>sign in</html>",
        );
    }
    if flag(&mode, "wrongId") {
        return plain(
            steps,
            delay,
            200,
            &json_type,
            "{\"jsonrpc\":\"2.0\",\"id\":12345,\"result\":{}}",
        );
    }
    let refused = if legacy {
        session_refusal(state, request, &message, delay, steps)
    } else if message["method"].is_string()
        && let Some(what) = sends_header(request, &message, &state.options)
    {
        rpc_error(steps, delay, 400, id, -32020, &format!("HeaderMismatch: {what}"));
        true
    } else {
        false
    };
    if refused {
        return;
    }
    let mut session = None;
    let initialize = message["method"] == "initialize";
    if initialize {
        state.initializes += 1;
        if legacy && state.options["sessions"] != false {
            state.issued += 1;
            let given = text(&state.options, "sessionId").map(str::to_owned);
            let given = given.unwrap_or_else(|| format!("session-{}", state.issued));
            state.known.insert(given.clone());
            session = Some(given);
        }
    }
    if message.get("id").is_none() || !message["method"].is_string() {
        plain(steps, delay, 202, &[], "");
        if message["method"] == "notifications/initialized" {
            state.initialized = true;
        }
        if message["id"] == "ask-1"
            && let Some((id, stream)) = state.asking.take()
        {
            let content = json!([{ "type": "text", "text": "answered after asking" }]);
            let value = json!({ "content": content, "isError": false });
            stream.answer(&json!({ "jsonrpc": "2.0", "id": id, "result": value }));
        }
        return;
    }
    let stream = Stream {
        steps: steps.clone(),
        sse: flag(&mode, "sse"),
        keep_open: flag(&mode, "keepOpen"),
        session,
        delay,
    };
    stream.open();
    if stream.sse && shape(&mode, &stream) {
        return;
    }
    if initialize
        && state.initializes > 1
        && let Some(wait) = number(&state.options, "slowRenewMs")
    {
        stream.put(Step::Wait(Duration::from_millis(wait)));
    }
    respond(state, &mode, &message, stream);
}

impl McpHttp {
    pub async fn new(options: Value) -> McpHttp {
        let state = Arc::new(Mutex::new(State {
            options,
            ..State::default()
        }));
        let tokens = Arc::new(Mutex::new(Tokens::default()));
        let (seen, known) = (state.clone(), tokens.clone());
        let server = Server::new(move |request, steps| {
            handle(&mut seen.lock().unwrap(), &known.lock().unwrap(), request, steps);
        })
        .await;
        let base = server.base.clone();
        base.clone_into(&mut state.lock().unwrap().base);
        McpHttp {
            url: format!("{base}/mcp"),
            base,
            server,
            state,
            tokens,
        }
    }

    pub fn set(&self, key: &str, value: Value) {
        self.state.lock().unwrap().options[key] = value;
    }

    pub fn requests(&self) -> Vec<Got> {
        self.server.got()
    }

    /// The POSTs, with their messages.
    pub fn posts(&self) -> Vec<(HashMap<String, String>, Value)> {
        let posts = self.requests().into_iter().filter(|request| request.method == "POST");
        posts
            .map(|request| {
                let message = js::parse(&request.body).unwrap_or(Value::Null);
                (request.headers.into_iter().collect(), message)
            })
            .collect()
    }

    pub fn methods(&self) -> Vec<String> {
        let posts = self.posts().into_iter();
        posts
            .map(|(_, message)| message["method"].as_str().unwrap_or("answer").to_owned())
            .collect()
    }

    pub fn sent(&self, method: &str) -> Vec<(HashMap<String, String>, Value)> {
        self.posts()
            .into_iter()
            .filter(|(_, message)| message["method"] == method)
            .collect()
    }

    pub fn calls(&self) -> Vec<(HashMap<String, String>, Value)> {
        self.sent("tools/call")
    }

    pub fn cancels(&self) -> Vec<(HashMap<String, String>, Value)> {
        self.sent("notifications/cancelled")
    }

    /// Whether the client closed the request with this id before its end.
    pub fn closed_early(&self, id: &Value) -> bool {
        let closed = self.server.closed_early();
        closed
            .iter()
            .any(|request| js::parse(&request.body).is_ok_and(|message| message["id"] == *id))
    }

    /// Closes the listener: nothing can connect again.
    pub async fn stop(&self) {
        self.server.stop().await;
    }
}
