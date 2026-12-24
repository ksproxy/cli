//! What the tests of test/reconnect-*.test.js share: the kinds with the stand-in kind, and what a test asks a running
//! start: a call, a line on its control socket, and `ksproxy reconnect`.

#![allow(dead_code)]

pub mod again;
pub mod tty;
pub mod tvs;

use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ksp_base::broker::Answer;
use ksp_base::traits::{CallOptions, Kinds, SessionLink};
use ksp_base::{Env, js, paths};
use ksp_start::reconnect_cli::{Reconnect, reconnect_command};
use ksp_start::start::{Host, StartOptions};
use ksp_wire::control::{Asked, Message, ask_control};
use serde_json::{Value, json};

use again::lock;

use crate::support::kept;

/// The longest a test waits for an answer of the start.
const LIMIT: Duration = Duration::from_secs(60);

pub fn kinds(control: &Arc<again::Control>) -> Arc<Kinds> {
    let mut kinds = ksp_kinds::all();
    kinds.0.push(Arc::new(again::agn(control.clone())));
    kinds.0.push(Arc::new(again::agt(control.clone())));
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
pub async fn command(
    kinds: &Kinds,
    env: &Env,
    project: Option<&str>,
    rest: &[&str],
) -> (Result<i32, String>, String, String) {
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
    let code = tokio::time::timeout(LIMIT, reconnect_command(kinds, asked, &env, &io))
        .await
        .expect("the command ends");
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
    control_telling(env, name, |_| {}).await
}

/// The same, and `each` hears every message as it comes.
pub async fn control_telling(env: &Env, name: &str, mut each: impl FnMut(&Message) + Send) -> (Vec<Said>, Asked) {
    let socket = paths::control_socket_path(env).expect("the socket");
    let mut said = Vec::new();
    let asking = ask_control(&socket, name, |message| {
        each(&message);
        said.push(match message {
            Message::Line(line) => Said::Line(line),
            Message::Error(error) => Said::Error(error),
            Message::Login(address) => Said::Other(address),
            Message::Wait => Said::Other("wait".into()),
            Message::End(ok) => Said::Other(format!("end {ok}")),
        });
        true
    });
    let ended = tokio::time::timeout(LIMIT, asking).await.expect("the reconnect ends");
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

/// The world of `makeWorld` of the JavaScript with these agn targets and more keys of the inventory, and no ssh target.
pub fn world(targets: Value, more: Value) -> crate::session::World {
    let mut inventory = more.as_object().cloned().unwrap_or_default();
    inventory.insert("agn".into(), targets);
    crate::session::World::new(&inventory.into())
}

/// The environment of a start of such a world, with these variables.
pub fn environment(world: &crate::session::World, more: &[(&str, &str)]) -> Env {
    let mut env = world.env.clone();
    env.insert("NO_COLOR".into(), "1".into());
    env.remove("DBUS_SESSION_BUS_ADDRESS");
    for (name, value) in more {
        env.insert((*name).into(), (*value).into());
    }
    env
}

/// `launch` with `{ all: true }`, the log followed every 50 ms and no late line of an opening.
pub fn begin(kinds: &Arc<Kinds>, env: &Env, adjust: impl FnOnce(&mut Host)) -> crate::session::Running {
    let kinds = kinds.clone();
    let options = StartOptions {
        all: true,
        ..StartOptions::default()
    };
    crate::session::run(env, options, move |host| {
        host.kinds = kinds;
        host.limits.follow = Duration::from_millis(50);
        host.limits.opening_ms = 600_000;
        adjust(host);
    })
}

/// Ready, and the control socket is there.
pub async fn ready_all(run: &crate::session::Running, env: &Env) {
    run.ready().await;
    let socket = paths::control_socket_path(env).expect("the socket");
    // The file is there before anything listens on it.
    until("the control socket", || UnixStream::connect(&socket).is_ok()).await;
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

/// Whether a row `kind status name rest` is there (`rowRe`).
pub fn has_row(text: &str, row: &str) -> bool {
    rows(text).iter().any(|line| line == row)
}

pub fn session_of(env: &Env) -> Value {
    let dir = paths::session_dir(env).expect("the folder");
    let text = std::fs::read_to_string(format!("{dir}/session.json")).expect("the session");
    js::parse(&text).expect("JSON")
}

pub fn audit_of(env: &Env) -> Vec<Value> {
    let file = paths::audit_log_path(env).expect("the log");
    let text = std::fs::read_to_string(file).unwrap_or_default();
    text.lines().filter_map(|line| js::parse(line).ok()).collect()
}

/// What a reconnect on the control socket answers, the way of the tests: the lines, the errors and the end.
pub async fn reconnect(env: &Env, name: &str) -> (Vec<Said>, Asked) {
    control(env, name).await
}

pub fn line(text: &str) -> Said {
    Said::Line(text.to_owned())
}

/// The answer of a reconnect that left the target open with no warning.
pub fn up(name: &str) -> (Vec<Said>, Asked) {
    (vec![line(&format!("agn {name} UP"))], Asked::End(true))
}

/// The answer of one that left it open with warnings: each but the last as an error, the last as the line.
pub fn warned(name: &str, texts: &[&str]) -> (Vec<Said>, Asked) {
    let (last, earlier) = texts.split_last().expect("a warning");
    let mut said: Vec<Said> = earlier
        .iter()
        .map(|text| Said::Error(format!("agn {name} WARN {text}")))
        .collect();
    said.push(Said::Line(format!("agn {name} WARN {last}")));
    (said, Asked::End(true))
}

/// The Authorization header and the body of each request of the reviewer.
pub type Sent = Arc<Mutex<Vec<(Option<String>, Value)>>>;

/// The reviewer stand-in on 127.0.0.1: it answers each request with its verdict, and keeps what it was sent.
pub struct Reviewer {
    pub base_url: String,
    pub verdict: Arc<Mutex<&'static str>>,
    pub seen: Sent,
}

pub fn reviewer() -> Reviewer {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("a port");
    let base_url = format!(
        "http://127.0.0.1:{}/v1",
        listener.local_addr().expect("an address").port()
    );
    let (verdict, seen) = (Arc::new(Mutex::new("allow")), Arc::new(Mutex::new(Vec::new())));
    let (says, keeps) = (verdict.clone(), seen.clone());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { return };
            let (says, keeps) = (says.clone(), keeps.clone());
            std::thread::spawn(move || answer_review(stream, &says, &keeps));
        }
    });
    Reviewer {
        base_url,
        verdict,
        seen,
    }
}

fn answer_review(
    stream: std::net::TcpStream,
    verdict: &Mutex<&'static str>,
    seen: &Mutex<Vec<(Option<String>, Value)>>,
) {
    let mut reader = BufReader::new(stream);
    let (mut length, mut authorization) = (0, None);
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header).unwrap_or(0) == 0 {
            return;
        }
        if js::trim_end(&header).is_empty() {
            break;
        }
        if let Some((name, value)) = js::trim_end(&header).split_once(':') {
            match name.to_ascii_lowercase().as_str() {
                "content-length" => length = js::trim(value).parse().unwrap_or(0),
                "authorization" => authorization = Some(js::trim(value).to_owned()),
                _ => {}
            }
        }
    }
    let mut body = vec![0; length];
    if reader.read_exact(&mut body).is_err() {
        return;
    }
    let sent = js::parse(&String::from_utf8_lossy(&body)).unwrap_or_default();
    lock(seen).push((authorization, sent));
    let verdict = *lock(verdict);
    let content = js::stringify(&json!({"verdict": verdict, "certainty": "sure", "reason": "fine"}));
    let answer = js::stringify(&json!({"choices": [{"message": {"content": content}}]}));
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        answer.len()
    );
    reader.get_mut().write_all(format!("{head}{answer}").as_bytes()).ok();
}
