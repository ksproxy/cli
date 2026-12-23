//! Whole sessions against Node: the same made-up inventory and the same calls give the same entries in the audit log, in
//! the same order, and the same lines on the screen, apart from times and ids. It needs Node 24 and runs only when asked:
//! `KSPROXY_NODE=/path/of/node cargo test -p ksp-start --test node -- --ignored`.

#[path = "support/fake.rs"]
mod fake;
#[path = "support/session.rs"]
mod session;
mod support;

use std::process::Stdio;
use std::time::{Duration, Instant};

use ksp_base::traits::CallOptions;
use ksp_base::{js, paths};
use ksp_start::start::StartOptions;
use ksp_wire::broker;
use serde_json::{Value, json};
use session::{World, run};
use tokio::io::AsyncReadExt;

fn inventory(folder: &str) -> Value {
    json!({ "targets": {
        "ssh": [
            { "name": "web1", "host": "web1.example.com", "allow": ["uptime"], "description": "the front" },
            { "name": "web2", "host": "web2.example.com", "allow": [] }
        ],
        "command": [{ "name": "report", "program": format!("{folder}/report"), "allow": ["summary", "usage *"] }]
    } })
}

// The world of one side, with the program of the command target in its folder.
fn world(settings: &[(&str, &str)]) -> World {
    let mut world = World::new(&json!({}));
    world.folder.script(
        "report",
        "#!/bin/sh\necho \"report of $*\"\n[ \"$1\" != usage ] || exit 3\n",
    );
    let file = world.folder.at("c/inventory.json");
    std::fs::write(file, js::stringify(&inventory(world.folder.path()))).expect("written");
    for (name, value) in settings {
        world.env.insert((*name).to_owned(), (*value).to_owned());
    }
    world
}

// What `ksproxy reconnect TARGET` gets for each name.
async fn reconnects(world: &World, names: &[&str]) -> Vec<String> {
    let socket = paths::control_socket_path(&world.env).expect("a socket");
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

/// The calls of a session, one after the other.
async fn calls(world: &World) -> Vec<(bool, String)> {
    let socket = paths::call_socket_path(&world.env).expect("a socket");
    let mut answers = Vec::new();
    for input in ["summary", "usage disk", "drop table"] {
        let request = json!({ "kind": "command", "name": "report", "input": input, "timeoutSeconds": 30 });
        let answer = broker::ask_call(&socket, &request, Duration::from_secs(60), CallOptions::default()).await;
        answers.push((answer.answer.is_error, answer.answer.text));
        // Each row is read by the follower before the next call, in both.
        tokio::time::sleep(Duration::from_millis(700)).await;
    }
    answers
}

// What differs from run to run: times, ids, process numbers and the folder.
fn normal(text: &str, folder: &str) -> String {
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
    if word.len() == 8 && word.chars().all(|c| c.is_ascii_hexdigit()) && !digits(word) {
        return "ID".to_owned();
    }
    if word.ends_with("ms") && digits(word.trim_end_matches("ms")) {
        return "Nms".to_owned();
    }
    word.to_owned()
}

fn entries(world: &World) -> Vec<String> {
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

struct Seen {
    out: String,
    err: String,
    log: Vec<String>,
    answers: Vec<(bool, String)>,
    session: String,
    agent: String,
}

async fn rust_side(world: &World, format: Option<&str>) -> Seen {
    let options = StartOptions {
        all: true,
        log_format: format.map(|text| ksp_wire::log_format::parse_log_format(text).expect("a format")),
        ..StartOptions::default()
    };
    let running = run(&world.env, options, |_| {});
    running.ready().await;
    let session = session_of(world);
    let agent = file(world, "session/AGENT.md");
    let mut answers = calls(world).await;
    answers.extend(
        reconnects(world, &["web1", "report", "web9"])
            .await
            .into_iter()
            .map(|line| (false, line)),
    );
    let (code, out, err) = running.stop().await;
    assert_eq!(code, Ok(0), "{err}");
    Seen {
        out: normal(&out, world.folder.path()),
        err: normal(&err, world.folder.path()),
        log: entries(world),
        answers,
        session,
        agent,
    }
}

async fn until_said(all: &std::sync::Arc<std::sync::Mutex<String>>, text: &str) {
    let started = Instant::now();
    while !all.lock().expect("a lock").contains(text) {
        assert!(
            started.elapsed() < Duration::from_secs(60),
            "waited for {text}: {}",
            all.lock().expect("a lock")
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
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
async fn node_side(node: &str, world: &World, format: Option<&str>) -> Seen {
    let bin = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../bin/ksproxy.js");
    let mut child = tokio::process::Command::new(node)
        .args([bin, "start", "--all"])
        .args(format.map(|text| format!("--log-format={text}")))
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
    until_said(&out, "Ctrl-C closes every connection.").await;
    let session = session_of(world);
    let agent = file(world, "session/AGENT.md");
    let mut answers = calls(world).await;
    answers.extend(
        reconnects(world, &["web1", "report", "web9"])
            .await
            .into_iter()
            .map(|line| (false, line)),
    );
    let pid = i32::try_from(child.id().expect("a pid")).expect("a pid");
    ksp_base::session::signal(pid, libc::SIGINT).expect("Ctrl-C");
    let status = child.wait().await.expect("it ends");
    out_task.await.expect("stdout");
    err_task.await.expect("stderr");
    let err = err.lock().expect("a lock").clone();
    assert!(status.success(), "{err}");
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

async fn compare(settings: &[(&str, &str)], format: Option<&str>) {
    let node = std::env::var("KSPROXY_NODE").expect("KSPROXY_NODE names the Node program");
    let ours = world(settings);
    let theirs = world(settings);
    let rust = rust_side(&ours, format).await;
    let node = node_side(&node, &theirs, format).await;
    assert_eq!(rust.log, node.log, "the audit log");
    assert_eq!(rust.err, node.err, "stderr");
    assert_eq!(rust.out, node.out, "stdout");
    assert_eq!(rust.answers, node.answers, "the answers of the calls");
    assert_eq!(rust.session, node.session, "session.json");
    assert_eq!(rust.agent, node.agent, "AGENT.md");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs Node: KSPROXY_NODE"]
async fn a_session_with_calls() {
    compare(&[], None).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs Node: KSPROXY_NODE"]
async fn a_session_with_a_target_that_is_skipped() {
    compare(&[("KSPROXY_FAKE_FAIL", "web2.example.com")], None).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs Node: KSPROXY_NODE"]
async fn a_session_with_a_format_of_the_owner() {
    compare(&[], Some("{kind} {target} {status} {command}")).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs Node: KSPROXY_NODE"]
async fn a_session_in_json() {
    compare(&[], Some("json")).await;
}
