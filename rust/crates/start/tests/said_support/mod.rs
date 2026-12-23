//! What the tests of the JavaScript files of `said_*.rs` share: a world whose inventory is given, a start in it, and
//! what is read of what it said.

#![allow(dead_code)]

use std::sync::Arc;
use std::time::{Duration, Instant};

use ksp_base::traits::{Kind, Kinds};
use ksp_base::{Env, js, paths};
use serde_json::{Value, json};

use crate::session::World;

/// The kinds of ksproxy, and these.
pub fn kinds_with(more: Vec<Arc<dyn Kind>>) -> Arc<Kinds> {
    let mut kinds = ksp_kinds::all();
    kinds.0.extend(more);
    Arc::new(kinds)
}

/// `world(inventory)` of the JavaScript: this inventory, with the fake ssh, no colour and a quick health round.
pub fn world(inventory: Value) -> World {
    let mut world = World::new(&inventory);
    for (name, value) in [("NO_COLOR", "1"), ("KSPROXY_HEALTH_MS", "200")] {
        world.env.insert(name.into(), value.into());
    }
    world.env.remove("DBUS_SESSION_BUS_ADDRESS");
    world
}

/// The ssh target of `makeWorld`.
pub fn web1() -> Value {
    json!({"name": "web1", "host": "web1.example.com", "description": "web box",
        "allow": ["uptime", "fail", "cat *"]})
}

/// The lines of `text` without their time, with runs of spaces as one.
pub fn rows(text: &str) -> Vec<String> {
    let row = |line: &str| {
        let line = match line.split_at_checked(8) {
            Some((time, rest)) if time.len() == 8 && time.as_bytes()[2] == b':' && time.as_bytes()[5] == b':' => rest,
            _ => line,
        };
        line.split(' ')
            .filter(|word| !word.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    };
    text.lines().filter(|line| !line.is_empty()).map(row).collect()
}

/// `rowRe`: a line with the kind, the status, the name and the rest is there.
pub fn has_row(text: &str, row: &str) -> bool {
    rows(text).iter().any(|line| line == row)
}

pub fn entries(env: &Env, event: &str) -> Vec<Value> {
    let file = paths::audit_log_path(env).expect("the log");
    let text = std::fs::read_to_string(file).unwrap_or_default();
    let all = text.lines().filter_map(|line| js::parse(line).ok());
    all.filter(|entry| entry["event"] == event).collect()
}

/// `openingsOf`: what was said of each opening of this target.
pub fn openings_of(env: &Env, name: &str) -> Vec<String> {
    let entries = entries(env, "target_opening");
    let of = entries.iter().filter(|entry| entry["target"] == name);
    of.map(|entry| js::to_text(&entry["message"])).collect()
}

/// The target, event and message of each of these entries.
pub fn said(env: &Env, event: &str) -> Vec<(String, String)> {
    let of = |entry: &Value| {
        let message = entry.get("message").map(js::to_text).unwrap_or_default();
        (js::to_text(&entry["target"]), message)
    };
    entries(env, event).iter().map(of).collect()
}

/// The names of the targets of session.json.
pub fn session_targets(env: &Env) -> Vec<String> {
    let dir = paths::session_dir(env).expect("the folder");
    let text = std::fs::read_to_string(format!("{dir}/session.json")).expect("the session");
    let session = js::parse(&text).expect("JSON");
    let targets = session["targets"].as_array().expect("targets").iter();
    targets.map(|t| js::to_text(&t["name"])).collect()
}

/// Waits until the check holds, for at most a minute.
pub async fn until(what: &str, check: impl Fn() -> bool) {
    let started = Instant::now();
    while !check() {
        assert!(started.elapsed() < Duration::from_secs(60), "waited for {what}");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// The fake ssh, with a shell that does not run the words of a call but prints them: a call ends with 0.
pub fn echo_ssh(world: &mut World) {
    let script = include_str!("../../../ssh/tests/common/fake-ssh.sh");
    let run = "exec /bin/sh -c \"$last\"";
    assert!(script.contains(run), "the fake ssh runs the words of a call");
    let script = script.replacen(run, "printf 'ran %s\\n' \"$last\"; exit 0", 1);
    let program = world.folder.script("ssh-echo", &script);
    world.env.insert("KSPROXY_SSH".into(), program);
    world.env.insert("KSPROXY_FAKE_SHELL".into(), "1".into());
}

/// One call of a tool as `ksproxy mcp` makes it: whether it is an error, and its text.
pub async fn call(env: &Env, kinds: &Kinds, tool: &str, args: Value) -> (bool, String) {
    let link = ksp_wire::broker::Link;
    let stderr = |_: &str| {};
    let ctx = ksp_agent::tools::CallContext::new(kinds, &link, env, &stderr, &ksp_wire::listen_status::key_file);
    let answer = ksp_agent::tools::call_tool(tool, &args, &ctx).await;
    (answer.is_error, answer.text)
}
