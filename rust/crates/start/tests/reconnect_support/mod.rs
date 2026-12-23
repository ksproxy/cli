//! What the tests of test/reconnect-*.test.js share: the kinds with the stand-in kind, and what a test asks a running
//! start: a call, a line on its control socket, and `ksproxy reconnect`.

#![allow(dead_code)]

pub mod again;

use std::sync::Arc;
use std::time::{Duration, Instant};

use ksp_base::broker::Answer;
use ksp_base::traits::{CallOptions, Kinds, SessionLink};
use ksp_base::{Env, js, paths};
use ksp_start::reconnect_cli::{Reconnect, reconnect_command};
use ksp_wire::control::{Asked, Message, ask_control};
use serde_json::{Value, json};

use crate::support::kept;

pub fn kinds(control: &Arc<again::Control>) -> Arc<Kinds> {
    let mut kinds = ksp_kinds::all();
    kinds.0.push(Arc::new(again::agn(control.clone())));
    Arc::new(kinds)
}

/// An agn target that answers `ping`.
pub fn target(name: &str) -> Value {
    json!({"name": name, "description": format!("the {name} box"), "allow": ["ping"]})
}

/// Waits until the check holds, for at most a minute.
pub async fn until(what: &str, check: impl Fn() -> bool) {
    let started = Instant::now();
    while !check() {
        assert!(started.elapsed() < Duration::from_secs(60), "waited for {what}");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// `ksproxy reconnect`: the exit code, and what it printed. `project`: the value of `--project`.
pub async fn command(kinds: &Kinds, env: &Env, project: Option<&str>, rest: &[&str]) -> (Result<i32, String>, String, String) {
    let (io, out, err) = kept();
    let rest: Vec<String> = rest.iter().map(|word| (*word).to_owned()).collect();
    let env = match project {
        Some(project) => paths::with_project(env, Some(project)),
        None => env.clone(),
    };
    let asked = Reconnect {
        project,
        named: project.is_some(),
        rest: &rest,
    };
    let code = reconnect_command(kinds, asked, &env, &io).await;
    (code, out.text(), err.text())
}

/// A call of `ping` on an agn target, on the call socket of the session of `env`.
pub async fn ask(env: &Env, name: &str) -> Answer {
    let socket = paths::call_socket_path(env).expect("the socket");
    let request = json!({"kind": "agn", "name": name, "input": "ping", "timeoutSeconds": 5});
    let options = CallOptions {
        word: Some("agn"),
        ..CallOptions::default()
    };
    ksp_wire::broker::Link
        .call(&socket, &request, Duration::from_secs(10), options)
        .await
        .answer
}

/// The nonce of the live object that answers a call to this name.
pub async fn nonce_behind(env: &Env, name: &str) -> String {
    let answer = ask(env, name).await;
    let found = answer.text.rsplit_once("reached ").map(|(_, nonce)| nonce.to_owned());
    found.unwrap_or_else(|| panic!("{}", answer.text))
}

/// What the start answers to a reconnect on its control socket: its messages, and how it ended.
pub async fn control(env: &Env, name: &str) -> (Vec<Said>, Asked) {
    let socket = paths::control_socket_path(env).expect("the socket");
    let mut said = Vec::new();
    let ended = ask_control(&socket, name, |message| {
        said.push(match message {
            Message::Line(line) => Said::Line(line),
            Message::Error(error) => Said::Error(error),
            Message::Login(address) => Said::Other(address),
            Message::Wait => Said::Other("wait".into()),
            Message::End(ok) => Said::Other(format!("end {ok}")),
        });
        true
    })
    .await;
    (said, ended)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Said {
    Line(String),
    Error(String),
    Other(String),
}

/// The entries of the audit log of `env` with this event.
pub fn logged(env: &Env, event: &str) -> Vec<Value> {
    let file = paths::audit_log_path(env).expect("the log");
    let text = std::fs::read_to_string(file).unwrap_or_default();
    let entries = text.lines().filter_map(|line| js::parse(line).ok());
    entries.filter(|entry| entry["event"] == event).collect()
}
