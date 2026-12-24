//! The two sides of a comparison with Node: a session of this crate in this process, and one of `bin/ksproxy.js`.

#![allow(dead_code)]

use std::process::Stdio;
use std::time::{Duration, Instant};

use ksp_base::{js, paths};
use ksp_start::signals::Signal;
use ksp_start::start::StartOptions;
use ksp_wire::broker;
use serde_json::{Value, json};
use tokio::io::AsyncReadExt;

use crate::session::{World, run};

/// One call of a brokered target.
pub struct Call {
    pub kind: &'static str,
    pub name: String,
    pub input: Value,
}

/// What a session is asked to do once it is ready.
pub struct Script {
    pub format: Option<&'static str>,
    pub calls: Vec<Call>,
    pub reconnects: Vec<String>,
    pub stop: Signal,
}

fn number(signal: Signal) -> libc::c_int {
    match signal {
        Signal::Terminate => libc::SIGTERM,
        Signal::HangUp => libc::SIGHUP,
        _ => libc::SIGINT,
    }
}

// A made-up client prints the environment it got, in the order it got it, which is not Node's.
fn sorted_env(text: &str) -> String {
    let lines = text.split('\n').map(|line| {
        let Ok(mut printed) = js::parse(line) else {
            return line.to_owned();
        };
        if let Some(env) = printed.get_mut("env").and_then(Value::as_object_mut) {
            env.sort_keys();
        }
        js::stringify(&printed)
    });
    lines.collect::<Vec<_>>().join("\n")
}

async fn calls(world: &World, list: &[Call]) -> Vec<(bool, String)> {
    let socket = paths::call_socket_path(&world.env).expect("a socket");
    let mut answers = Vec::new();
    for call in list {
        let request = json!({ "kind": call.kind, "name": call.name, "input": call.input, "timeoutSeconds": 30 });
        let answer = broker::ask_call(&socket, &request, Duration::from_secs(60), Default::default()).await;
        let text = sorted_env(&answer.answer.text.replace(world.folder.path(), "F"));
        answers.push((answer.answer.is_error, text));
        // Each row is read by the follower before the next call, in both.
        tokio::time::sleep(Duration::from_millis(700)).await;
    }
    answers
}

// What `ksproxy reconnect TARGET` gets for each name.
async fn reconnects(world: &World, names: &[String]) -> Vec<String> {
    let socket = paths::control_socket_path(&world.env).expect("a socket");
    crate::session::control_up(&socket).await;
    let mut said = Vec::new();
    for name in names {
        let into = &mut said;
        let asked = ksp_wire::control::ask_control(&socket, name, |message| {
            into.push(format!("{name}: {message:?}"));
            true
        })
        .await;
        said.push(format!("{name}: {asked:?}"));
        tokio::time::sleep(Duration::from_millis(700)).await;
    }
    said
}

async fn act(world: &World, script: &Script) -> Vec<(bool, String)> {
    let mut answers = calls(world, &script.calls).await;
    let said = reconnects(world, &script.reconnects).await;
    answers.extend(
        said.into_iter()
            .map(|line| (false, line.replace(world.folder.path(), "F"))),
    );
    answers
}

// What differs from run to run: times, ids, process numbers and the folder.
pub fn normal(text: &str, folder: &str) -> String {
    let text = text.replace(folder, "F");
    let text = text
        .lines()
        .map(|line| match js::parse(line) {
            Ok(mut entry) if entry.is_object() => {
                for key in ["ts", "callId", "durationMs", "rulesVersion", "pid"] {
                    if entry.get(key).is_some() {
                        entry[key] = Value::from("*");
                    }
                }
                js::stringify(&entry) + "\n"
            }
            _ => format!("{line}\n"),
        })
        .collect::<String>();
    let mut out = String::new();
    for line in text.lines() {
        let mut words: Vec<String> = line.split(' ').map(plain_word).collect();
        for at in 1..words.len() {
            if words[at - 1] == "pid" {
                words[at] = "N".to_owned();
            }
        }
        out.push_str(&words.join(" "));
        out.push('\n');
    }
    out
}

fn plain_word(word: &str) -> String {
    let digits = |text: &str| !text.is_empty() && text.chars().all(|c| c.is_ascii_digit());
    let bytes = word.as_bytes();
    let clock = word.len() == 8
        && bytes.iter().enumerate().all(|(i, b)| {
            if i == 2 || i == 5 {
                *b == b':'
            } else {
                b.is_ascii_digit()
            }
        });
    if clock {
        return "TIME".to_owned();
    }
    if word.len() == 8 && word.chars().all(|c| c.is_ascii_hexdigit()) {
        return "ID".to_owned();
    }
    if word.ends_with("ms") && digits(word.trim_end_matches("ms")) {
        return "Nms".to_owned();
    }
    word.to_owned()
}

pub fn entries(world: &World) -> Vec<String> {
    let folder = world.folder.path().to_owned();
    world
        .log()
        .into_iter()
        .map(|mut entry| {
            if let Some(fields) = entry.as_object_mut() {
                for key in ["ts", "callId", "durationMs", "rulesVersion"] {
                    if fields.contains_key(key) {
                        fields.insert(key.to_owned(), Value::from("*"));
                    }
                }
                if fields.contains_key("pid") {
                    fields.insert("pid".to_owned(), Value::from("*"));
                }
            }
            let text = js::stringify(&entry).replace(&folder, "F");
            // The pid is in the message of the start too.
            match text.split_once("targets, pid ") {
                Some((before, after)) => format!(
                    "{before}targets, pid *{}",
                    after.trim_start_matches(|c: char| c.is_ascii_digit())
                ),
                None => text,
            }
        })
        .collect()
}

fn session_of(world: &World) -> String {
    let mut session = world.session().expect("a session");
    for key in ["pid", "startedAt", "processStartedAt"] {
        session[key] = Value::from("*");
    }
    js::stringify(&session).replace(world.folder.path(), "F")
}

fn file(world: &World, name: &str) -> String {
    let text = std::fs::read_to_string(world.state(name)).unwrap_or_default();
    text.replace(world.folder.path(), "F")
}

pub struct Seen {
    pub out: String,
    pub err: String,
    pub log: Vec<String>,
    pub answers: Vec<(bool, String)>,
    pub session: String,
    pub agent: String,
}

pub async fn rust_side(world: &World, script: &Script) -> Seen {
    let options = StartOptions {
        all: true,
        log_format: script
            .format
            .map(|text| ksp_wire::log_format::parse_log_format(text).expect("a format")),
        ..StartOptions::default()
    };
    let running = run(&world.env, options, |_| {});
    let ready = running.ready_or_ended().await;
    let session = if ready { session_of(world) } else { String::new() };
    let agent = file(world, "session/AGENT.md");
    let answers = if ready { act(world, script).await } else { Vec::new() };
    if ready {
        running.signals.send(script.stop);
    }
    let (code, out, mut err) = running.ended().await;
    let code = code.expect("no throw");
    err.push_str(&format!("exit {code}\n"));
    Seen {
        out: normal(&out, world.folder.path()),
        err: normal(&err, world.folder.path()),
        log: entries(world),
        answers,
        session,
        agent,
    }
}

fn gather(
    mut from: impl tokio::io::AsyncRead + Unpin + Send + 'static,
) -> (std::sync::Arc<std::sync::Mutex<String>>, tokio::task::JoinHandle<()>) {
    let all: std::sync::Arc<std::sync::Mutex<String>> = Default::default();
    let into = all.clone();
    let task = tokio::spawn(async move {
        let mut piece = [0_u8; 4096];
        while let Ok(length @ 1..) = from.read(&mut piece).await {
            let text = String::from_utf8_lossy(&piece[..length]).into_owned();
            into.lock().expect("a lock").push_str(&text);
        }
    });
    (all, task)
}

// The test stands for a shell that starts ksproxy: the environment is the one of the test.
#[allow(clippy::disallowed_methods)]
pub async fn node_side(node: &str, world: &World, script: &Script) -> Seen {
    let bin = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../bin/ksproxy.js");
    let mut child = tokio::process::Command::new(node)
        .args([bin, "start", "--all"])
        .args(script.format.map(|text| format!("--log-format={text}")))
        .env_clear()
        .envs(world.env.iter())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .expect("node");
    let (out, out_task) = gather(child.stdout.take().expect("stdout"));
    let (err, err_task) = gather(child.stderr.take().expect("stderr"));
    let started = Instant::now();
    while !out.lock().expect("a lock").contains("Ctrl-C closes every connection.")
        && child.try_wait().expect("asked").is_none()
    {
        assert!(started.elapsed() < Duration::from_secs(60), "neither");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let ready = child.try_wait().expect("asked").is_none();
    let session = if ready { session_of(world) } else { String::new() };
    let agent = file(world, "session/AGENT.md");
    let answers = if ready { act(world, script).await } else { Vec::new() };
    if ready {
        let pid = i32::try_from(child.id().expect("a pid")).expect("a pid");
        ksp_base::session::signal(pid, number(script.stop)).expect("a signal");
    }
    let status = child.wait().await.expect("it ends");
    out_task.await.expect("stdout");
    err_task.await.expect("stderr");
    let mut err = err.lock().expect("a lock").clone();
    err.push_str(&format!("exit {}\n", status.code().unwrap_or(-1)));
    let out = out.lock().expect("a lock").clone();
    Seen {
        out: normal(&out, world.folder.path()),
        err: normal(&err, world.folder.path()),
        log: entries(world),
        answers,
        session,
        agent,
    }
}

/// Both sides of one script, and everything they said the same.
pub async fn compare(ours: &World, theirs: &World, script: &Script) {
    let node = std::env::var("KSPROXY_NODE").expect("KSPROXY_NODE names the Node program");
    let rust = rust_side(ours, script).await;
    let node = node_side(&node, theirs, script).await;
    assert_eq!(rust.log, node.log, "the audit log");
    assert_eq!(rust.err, node.err, "stderr");
    assert_eq!(rust.out, node.out, "stdout");
    assert_eq!(rust.answers, node.answers, "the answers of the calls");
    assert_eq!(rust.session, node.session, "session.json");
    assert_eq!(rust.agent, node.agent, "AGENT.md");
}
