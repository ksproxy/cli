//! A stand-in MCP server for the tests of the client engine, over stdio: one JSON message per line. It behaves as
//! test/fixtures/mcp-server.js of the Node version, as far as the Rust tests use it; its one argument is a JSON object
//! of options (see that file). cargo builds it with the tests; no real server.

// A stand-in of a test, not ksproxy: it ends as a server does, and leaves a program in its group on purpose.
#![allow(clippy::disallowed_methods, clippy::zombie_processes)]

use ksp_base::js;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::io::{BufRead, Write};
use std::os::fd::AsRawFd;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

const MODERN: &str = "2026-07-28";

static TERMED: AtomicBool = AtomicBool::new(false);

extern "C" fn on_term(_: libc::c_int) {
    TERMED.store(true, Ordering::SeqCst);
}

fn out(text: &str) {
    let mut stdout = std::io::stdout().lock();
    if stdout.write_all(text.as_bytes()).and_then(|()| stdout.flush()).is_err() {
        std::process::exit(0);
    }
}

fn send(message: &Value) {
    out(&format!("{}\n", js::stringify(message)));
}

fn sleep(ms: u64) {
    thread::sleep(Duration::from_millis(ms));
}

struct Server {
    options: Value,
    record: Option<String>,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    initialized: bool,
    received: u64,
    answered: u64,
    flood_answers: u64,
    asking: Option<Value>,
    cancelled: HashSet<String>,
    endless_for: Option<String>,
}

impl Server {
    fn record(&self, entry: &Value) {
        let Some(file) = &self.record else { return };
        let line = format!("{}\n", js::stringify(entry));
        let opened = std::fs::OpenOptions::new().create(true).append(true).open(file);
        opened
            .and_then(|mut file| file.write_all(line.as_bytes()))
            .expect("the record");
    }

    fn number(&self, name: &str) -> u64 {
        self.options[name].as_u64().unwrap_or(0)
    }

    fn modern(&self) -> bool {
        self.options["era"] != "legacy"
    }

    fn exit_code(&self) -> i32 {
        self.options["exitCode"].as_i64().unwrap_or(3) as i32
    }

    fn answer(&self, id: &Value, body: Value) {
        let mut message = json!({ "jsonrpc": "2.0", "id": id });
        message
            .as_object_mut()
            .expect("an object")
            .extend(body.as_object().expect("an object").clone());
        send(&message);
        self.record(&json!({ "answered": id }));
        let answered = {
            let mut state = self.state.lock().expect("the state");
            state.answered += 1;
            state.answered
        };
        if answered == self.number("exitAfter") {
            std::process::exit(self.exit_code());
        }
    }

    fn result(&self, id: &Value, mut value: Value) {
        if self.modern() {
            value["resultType"] = "complete".into();
        }
        self.answer(id, json!({ "result": value }));
    }

    fn error(&self, id: &Value, code: i64, message: &str) {
        self.answer(id, json!({ "error": { "code": code, "message": message } }));
    }

    fn server_info(&self) -> Value {
        self.options
            .get("serverInfo")
            .cloned()
            .unwrap_or_else(|| json!({ "name": "stand-in", "version": "1.0.0" }))
    }

    fn tools(&self) -> Vec<Value> {
        if let Some(tools) = self.options["tools"].as_array() {
            return tools.clone();
        }
        let count = self.options["tools"].as_u64().unwrap_or(3);
        let tool = |n: u64| {
            json!({
                "name": format!("tool_{n}"), "description": format!("Tool number {n}"),
                "inputSchema": { "type": "object", "properties": { "key": { "type": "string" } } },
            })
        };
        (1..=count).map(tool).collect()
    }

    fn noise(&self) {
        send(
            &json!({ "jsonrpc": "2.0", "method": "notifications/progress", "params": { "progressToken": 1, "progress": 1 } }),
        );
        send(
            &json!({ "jsonrpc": "2.0", "method": "notifications/message", "params": { "level": "info", "data": "working" } }),
        );
        send(&json!({ "jsonrpc": "2.0", "method": "notifications/tools/list_changed" }));
        send(&json!({ "jsonrpc": "2.0", "id": null, "method": "notifications/odd" }));
        send(&json!({ "jsonrpc": "2.0", "id": 999, "result": { "content": [] } }));
        out("42\n[1, 2]\nnull\n\n   \n");
    }

    fn call(self: &Arc<Self>, id: &Value, params: &Value) {
        let mut mode = self.options.as_object().cloned().unwrap_or_default();
        if let Some(steer) = params["arguments"]["standIn"].as_object() {
            mode.extend(steer.clone());
        }
        let mode = Value::Object(mode);
        let text = |value: String| json!([{ "type": "text", "text": value }]);
        if mode["notify"] == true {
            self.noise();
        }
        // Lines as they are, before the answer.
        if let Some(lines) = mode["raw"].as_str() {
            out(lines);
        }
        if mode["pingClient"] == true {
            send(&json!({ "jsonrpc": "2.0", "id": "ping-1", "method": "ping" }));
        }
        if let Some(message) = mode["rpcError"].as_str() {
            self.error(id, -32602, message);
        } else if let Some(body) = mode.get("callAnswer") {
            self.answer(id, body.clone());
        } else if mode["callLine"] == "not-json" {
            out(&format!(
                "{{\"jsonrpc\": \"2.0\", \"id\": {}, \"result\": \n",
                js::stringify(id)
            ));
        } else if mode["callLine"] == "endless" {
            self.endless(&js::stringify(id));
        } else if mode.get("askInput").is_some_and(js::is_truthy) {
            let method = mode["askInput"].as_str().unwrap_or("elicitation/create").to_owned();
            let params =
                json!({ "message": "Which project?", "requestedSchema": { "type": "object", "properties": {} } });
            if self.modern() {
                let asked = json!({ "ask": { "method": method, "params": params } });
                self.answer(
                    id,
                    json!({ "result": { "resultType": "input_required", "inputRequests": asked } }),
                );
            } else {
                self.state.lock().expect("the state").asking = Some(id.clone());
                send(&json!({ "jsonrpc": "2.0", "id": "ask-1", "method": method, "params": params }));
            }
        } else if let Some(count) = mode["askFlood"].as_u64() {
            // stdin is not read while this runs, as this thread is the one that reads it.
            let line = "{\"jsonrpc\":\"2.0\",\"id\":\"flood\",\"method\":\"sampling/createMessage\",\"params\":{}}\n";
            let mut left = count;
            while left > 0 {
                let now = left.min(1000);
                left -= now;
                out(&line.repeat(now as usize));
            }
            self.result(id, json!({ "content": text(format!("asked {count} times")) }));
            let resume = mode["resume"].as_str().expect("resume").to_owned();
            while !std::path::Path::new(&resume).exists() {
                sleep(20);
            }
        } else if mode["countAnswers"] == true {
            let read = self.state.lock().expect("the state").flood_answers;
            self.result(id, json!({ "content": text(format!("read {read} answers")) }));
        } else {
            let value = match mode["bigAnswer"].as_u64() {
                Some(size) => "x".repeat(size as usize),
                None => {
                    let name = params["name"].as_str().unwrap_or_default();
                    format!("called {name} with {}", js::stringify(&params["arguments"]))
                }
            };
            let mut content = text(value);
            if mode["image"] == true {
                let image =
                    json!({ "type": "image", "data": js::base64_encode(b"not a picture"), "mimeType": "image/png" });
                content.as_array_mut().expect("a list").push(image);
            }
            self.result(id, json!({ "content": content, "isError": mode["isError"] == true }));
        }
    }

    /// A line that goes on until the request it belongs to is cancelled.
    fn endless(self: &Arc<Self>, id: &str) {
        self.state.lock().expect("the state").endless_for = Some(id.to_owned());
        out("{\"jsonrpc\": \"2.0\", \"method\": \"notifications/message\", \"params\": {\"data\": \"");
        let server = self.clone();
        thread::spawn(move || {
            let chunk = "x".repeat(65536);
            loop {
                let state = server.state.lock().expect("the state");
                if state.endless_for.is_none() {
                    break;
                }
                out(&chunk);
                drop(state);
                sleep(1);
            }
        });
    }

    fn list(self: &Arc<Self>, id: &Value, params: &Value) {
        let from = params["cursor"]
            .as_str()
            .and_then(|cursor| cursor.parse::<usize>().ok())
            .unwrap_or(0);
        let fat = self.number("fatPages") as usize;
        if self.options["listAnswer"] == "endless" {
            self.endless(&js::stringify(id));
        } else if fat > 0 {
            let page = from + 1;
            let tool = json!({ "name": format!("fat_{page}"), "description": "f".repeat(fat), "inputSchema": { "type": "object" } });
            self.result(id, json!({ "tools": [tool], "nextCursor": page.to_string() }));
        } else if let Some(body) = self.options.get("listAnswer") {
            self.answer(id, body.clone());
        } else {
            let tools = self.tools();
            let size = self.options["pageSize"]
                .as_u64()
                .map_or(tools.len(), |size| size as usize);
            let page: Vec<Value> = tools.iter().skip(from).take(size).cloned().collect();
            let mut value = json!({ "tools": page });
            if from + size < tools.len() {
                value["nextCursor"] = (from + size).to_string().into();
            }
            self.result(id, value);
        }
    }

    fn initialize(&self, id: &Value) {
        if self.modern() {
            match self.options["initializeError"].as_str() {
                Some("unsupported-version") => self.error(id, -32602, "Unsupported protocol version"),
                Some("not-json") => out("Server starting, please wait\n"),
                _ => self.error(id, -32601, "Method not found"),
            }
            return;
        }
        match self.options["initialize"].as_str() {
            Some("refuse") => self.error(id, -32602, "Unsupported protocol version \u{1b}[31mred\u{1b}[0m"),
            Some("no-version") => self.result(id, json!({ "capabilities": {}, "serverInfo": self.server_info() })),
            _ => {
                let version = self.options["version"].as_str().unwrap_or("2025-11-25");
                self.result(id, json!({ "protocolVersion": version, "capabilities": { "tools": {} }, "serverInfo": self.server_info() }));
            }
        }
    }

    fn request(self: &Arc<Self>, id: &Value, method: &str, params: &Value) {
        if self.modern() {
            if method == "initialize" {
                return self.initialize(id);
            }
            if params["_meta"]["io.modelcontextprotocol/protocolVersion"] != MODERN {
                return self.error(id, -32600, "the request has no protocol version");
            }
            if method == "server/discover" {
                let info = self.server_info();
                return self.result(
                    id,
                    json!({ "supportedVersions": [MODERN], "capabilities": { "tools": {} }, "serverInfo": info }),
                );
            }
        } else {
            let known = ["initialize", "ping", "tools/list", "tools/call"];
            if !known.contains(&method) && self.options["unknownMethod"] == "exit" {
                std::process::exit(1);
            }
            if method == "initialize" {
                return self.initialize(id);
            }
            if !self.state.lock().expect("the state").initialized {
                return self.error(id, -32002, "Server not initialized");
            }
        }
        match method {
            "ping" if !self.modern() => {
                let flood = self.number("floodOnPing") as usize;
                if flood > 0 {
                    let data = "y".repeat(flood);
                    out(&format!(
                        "{{\"jsonrpc\": \"2.0\", \"method\": \"notifications/message\", \"params\": {{\"data\": \"{data}\"}}}}\n"
                    ));
                }
                if self.options["pingError"] == true {
                    self.error(id, -32603, "ping failed");
                } else {
                    self.result(id, json!({}));
                }
            }
            "tools/list" => {
                sleep(self.number("slowListMs"));
                self.list(id, params);
            }
            "tools/call" => {
                let slow = self.number("slowCallMs");
                if slow == 0 {
                    return self.call(id, params);
                }
                let (server, id, params) = (self.clone(), id.clone(), params.clone());
                thread::spawn(move || {
                    sleep(slow);
                    let dropped = server
                        .state
                        .lock()
                        .expect("the state")
                        .cancelled
                        .contains(&js::stringify(&id));
                    if !dropped {
                        server.call(&id, &params);
                    }
                });
            }
            _ => self.error(id, -32601, "Method not found"),
        }
    }

    fn receive(self: &Arc<Self>, message: &Value) {
        self.record(&json!({ "got": message }));
        let Some(method) = message["method"].as_str() else {
            let asked = {
                let mut state = self.state.lock().expect("the state");
                if message["id"] == "flood" {
                    state.flood_answers += 1;
                }
                if message["id"] == "ask-1" {
                    state.asking.take()
                } else {
                    None
                }
            };
            if let Some(id) = asked {
                let content = json!([{ "type": "text", "text": "answered after asking" }]);
                self.result(&id, json!({ "content": content, "isError": false }));
            }
            return;
        };
        let params = message.get("params").cloned().unwrap_or_else(|| json!({}));
        let Some(id) = message.get("id") else {
            let mut state = self.state.lock().expect("the state");
            if method == "notifications/initialized" {
                state.initialized = true;
            }
            if method == "notifications/cancelled" {
                let id = js::stringify(&params["requestId"]);
                if state.endless_for.as_ref() == Some(&id) {
                    state.endless_for = None;
                    out("\"}}\n");
                }
                state.cancelled.insert(id);
            }
            return;
        };
        let received = {
            let mut state = self.state.lock().expect("the state");
            state.received += 1;
            state.received
        };
        if received == self.number("exitAt") {
            std::process::exit(self.exit_code());
        }
        self.request(id, method, &params);
    }
}

fn main() {
    let argument = std::env::args().nth(1).unwrap_or_else(|| "{}".to_owned());
    // `@FILE`: the options are in that file, where they are too long for a word of a command.
    let argument = match argument.strip_prefix('@') {
        Some(file) => std::fs::read_to_string(file).expect("the options file"),
        None => argument,
    };
    let mut given = js::parse(&argument).expect("options");
    // Every @SECRET@ is the value of a variable, so that a test makes it print a secret that is in no argument.
    let secret = given["secretVar"].as_str().map(|name| {
        let value = std::env::var(name).unwrap_or_default();
        let written = js::stringify(&value.into());
        written.get(1..written.len() - 1).unwrap_or_default().to_owned()
    });
    let fill = move |text: &str| match &secret {
        Some(secret) => text.replace("@SECRET@", secret),
        None => text.to_owned(),
    };
    given = js::parse(&fill(&js::stringify(&given))).expect("options");
    let server = Arc::new(Server {
        record: given["record"].as_str().map(str::to_owned),
        options: given,
        state: Mutex::default(),
    });
    let env: serde_json::Map<String, Value> = std::env::vars().map(|(k, v)| (k, v.into())).collect();
    let cwd = std::env::current_dir()
        .map(|d| d.to_string_lossy().into_owned())
        .unwrap_or_default();
    server.record(&json!({ "event": "start", "pid": std::process::id(), "cwd": cwd, "env": env }));

    // SAFETY: the handler only stores into an atomic, which is safe in a signal handler.
    unsafe {
        libc::signal(
            libc::SIGTERM,
            on_term as extern "C" fn(libc::c_int) as libc::sighandler_t,
        )
    };
    let watcher = server.clone();
    thread::spawn(move || {
        loop {
            sleep(10);
            if !TERMED.swap(false, Ordering::SeqCst) {
                continue;
            }
            watcher.record(&json!({ "event": "signal", "name": "SIGTERM" }));
            if watcher.options["onTerm"] != "ignore" {
                // SAFETY: gives SIGTERM its default back and sends it to this process, which ends it.
                unsafe {
                    libc::signal(libc::SIGTERM, libc::SIG_DFL);
                    libc::raise(libc::SIGTERM);
                }
            }
        }
    });

    for _ in 0..server.options["stderrRepeat"].as_u64().unwrap_or(1) {
        if let Some(text) = server.options["stderrText"].as_str() {
            std::io::stderr().write_all(text.as_bytes()).ok();
        }
    }
    // Bytes that no text holds, such as half a character; the program then ends.
    if let Some(bytes) = server.options["stderrBase64"].as_str() {
        std::io::stderr().write_all(&js::base64_decode(bytes)).ok();
        std::process::exit(server.exit_code());
    }
    if server.options["child"] == true {
        #[allow(clippy::disallowed_methods)]
        let mut sleep = std::process::Command::new("sleep");
        sleep.arg("60");
        let child = ksp_base::started::spawn_alone(|| sleep.spawn()).expect("sleep");
        server.record(&json!({ "event": "child", "pid": child.id() }));
    }
    if server.options["deaf"] == true {
        // `initialize` is read first: a client that writes it late would find no reader and end this server before its
        // answer, on a busy machine.
        std::io::stdin().read_line(&mut String::new()).expect("initialize");
        let stdin = std::io::stdin().as_raw_fd();
        // SAFETY: closes the standard input of this process, which nothing reads afterwards.
        unsafe { libc::close(stdin) };
        let info = json!({ "name": "stand-in", "version": "1.0.0" });
        let result = json!({ "protocolVersion": "2025-11-25", "capabilities": {}, "serverInfo": info });
        send(&json!({ "jsonrpc": "2.0", "id": 1, "result": result }));
        loop {
            sleep(1000);
        }
    }

    let mut ready = false;
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        if !std::mem::replace(&mut ready, true) {
            sleep(server.number("slowStartMs"));
        }
        if js::trim(&line).is_empty() {
            continue;
        }
        match js::parse(&fill(&line)) {
            Ok(message) => server.receive(&message),
            Err(_) => server.record(&json!({ "bad": line })),
        }
    }
    server.record(&json!({ "event": "stdin-end" }));
    if server.options["onStdinEnd"] == "stay" {
        loop {
            sleep(1000);
        }
    }
    sleep(if ready { 0 } else { server.number("slowStartMs") });
    std::process::exit(0);
}
