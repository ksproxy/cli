//! What the cases of `mcp` share: the world whose inventory holds mcp targets, the servers of its targets (the stdio
//! stand-in of ksp-mcpkind, built here as the example `mcp_stand_in`), a start of all of them and the calls.

#![allow(dead_code)]

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use ksp_base::{Env, js, paths};
use ksp_start::start::StartOptions;
use serde_json::{Value, json};

use crate::said_support::*;
use crate::session::{self, Running, World};

pub const SECRET: &str = "S3cr3t-mcp-start-value-0077";
pub const SECRET_VAR: &str = "MCP_TEST_TOKEN";

pub fn issue_schema(extra: Value) -> Value {
    let mut properties = json!({"issue_key": {"type": "string"}, "standIn": {"type": "object"}});
    for (name, value) in extra.as_object().cloned().unwrap_or_default() {
        properties[&name] = value;
    }
    json!({"type": "object", "properties": properties, "required": ["issue_key"]})
}

pub fn tools() -> Value {
    json!([
        {"name": "get_issue", "description": "Get one issue", "inputSchema": issue_schema(json!({}))},
        {"name": "add_comment", "description": "Add a comment",
            "inputSchema": issue_schema(json!({"body": {"type": "string"}}))},
        {"name": "delete_issue", "description": "Delete an issue", "inputSchema": issue_schema(json!({}))},
    ])
}

/// The built stand-in, beside the folder of the test programs.
fn program() -> String {
    let test = std::env::current_exe().expect("this program");
    let target = test.parent().and_then(|deps| deps.parent()).expect("the target folder");
    let program = target.join("examples/mcp_stand_in");
    assert!(
        program.is_file(),
        "cargo did not build the stand-in: run the tests of the package, not one target"
    );
    program.to_string_lossy().into_owned()
}

pub struct StandIn {
    pub command: Vec<String>,
    pub record: String,
}

/// The command of a stand-in with these options, given in a file of their own.
pub fn stand_in(world: &World, options: Value) -> StandIn {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let next = NEXT.fetch_add(1, Ordering::SeqCst);
    let record = world.folder.at(&format!("{next}.record"));
    let file = world.folder.at(&format!("{next}.json"));
    let mut given = json!({"tools": tools(), "record": record});
    for (name, value) in options.as_object().cloned().unwrap_or_default() {
        given[&name] = value;
    }
    std::fs::write(&file, js::stringify(&given)).expect("the options");
    StandIn {
        command: vec![program(), format!("@{file}")],
        record,
    }
}

impl StandIn {
    pub fn lines(&self) -> Vec<Value> {
        let text = std::fs::read_to_string(&self.record).unwrap_or_default();
        text.split('\n').filter_map(|line| js::parse(line).ok()).collect()
    }

    /// The messages of this method that the server got.
    pub fn received(&self, method: &str) -> Vec<Value> {
        let got = self.lines().into_iter().filter_map(|entry| entry.get("got").cloned());
        got.filter(|message| message["method"] == method).collect()
    }
}

/// `mcpTarget`.
pub fn mcp_target(name: &str, server: &StandIn, extra: Value) -> Value {
    let mut target = json!({"name": name, "command": server.command,
        "env": {"TOKEN_OF_SERVER": {"fromEnv": SECRET_VAR}}, "description": format!("{name} server"),
        "allow": ["get_issue", {"tool": "add_comment", "arguments": {"issue_key": "regex(SHOP-[0-9]+)"}}]});
    for (key, value) in extra.as_object().cloned().unwrap_or_default() {
        target[&key] = value;
    }
    target
}

/// A world with no target yet and the secret in its environment.
pub fn mcp_world() -> World {
    let mut world = world(json!({"ssh": []}));
    world.env.insert(SECRET_VAR.into(), SECRET.into());
    world
}

pub fn inventory(world: &World, value: &Value) {
    std::fs::write(world.folder.at("c/inventory.json"), js::stringify(value)).expect("written");
}

/// `start --all`, with no OPENING row for a slow open on a busy machine.
pub fn start(world: &World) -> Running {
    let kinds = kinds_with(Vec::new());
    let options = StartOptions {
        all: true,
        ..StartOptions::default()
    };
    session::run(&world.env, options, move |host| {
        host.kinds = kinds;
        host.limits.follow = Duration::from_millis(50);
        host.limits.opening_ms = 600_000;
    })
}

pub async fn stop(run: Running) -> (String, String) {
    let (code, out, err) = run.stop().await;
    assert_eq!(code, Ok(0), "{err}");
    (out, err)
}

/// `mcp_call`: whether it failed, and its text.
pub async fn mcp_call(env: &Env, target: &str, tool: &str, arguments: Value) -> (bool, String) {
    let kinds = kinds_with(Vec::new());
    let args = json!({"target": target, "tool": tool, "arguments": arguments});
    call(env, &kinds, "mcp_call", args).await
}

pub fn done(text: &str) -> (bool, String) {
    (false, format!("exit code: 0\n--- stdout ---\n{text}"))
}

pub fn failed(text: &str) -> (bool, String) {
    (true, format!("exit code: 1\n--- stderr ---\n{text}"))
}

pub fn session_file(env: &Env, name: &str) -> String {
    let dir = paths::session_dir(env).expect("the folder");
    std::fs::read_to_string(format!("{dir}/{name}")).expect("a file of the session")
}

pub fn session_json(env: &Env, name: &str) -> Value {
    js::parse(&session_file(env, name)).expect("JSON")
}

/// Every file under the folder, with its text.
pub fn files_under(dir: &str) -> Vec<(String, String)> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path().to_string_lossy().into_owned();
        match entry.file_type() {
            Ok(kind) if kind.is_dir() => found.extend(files_under(&path)),
            Ok(kind) if kind.is_file() => {
                let bytes = std::fs::read(&path).unwrap_or_default();
                found.push((path, String::from_utf8_lossy(&bytes).into_owned()));
            }
            _ => {}
        }
    }
    found
}

pub fn audit(env: &Env) -> String {
    std::fs::read_to_string(paths::audit_log_path(env).expect("the log")).expect("the log")
}
