//! What the tests of whole sessions with a kind share: a made-up client program that records each run, the rows of the
//! screen, the audit log and one call of a tool as `ksproxy mcp` makes it.

#![allow(dead_code)]

use std::time::{Duration, Instant};

use ksp_agent::tools::{CallContext, call_tool};
use ksp_base::{Env, js};
use ksp_start::start::StartOptions;
use serde_json::Value;

use crate::fake::Folder;
use crate::session::{Running, World};

/// A made-up client program. Each run keeps its words, its standard input and whether that was a pipe in a folder of its
/// own, then answers from the files `version.*` (a run with `--version`) or `run.*`: `out`, `err`, `code`, `hold`.
pub struct Client {
    pub dir: String,
    pub program: String,
}

/// One run of a `Client`.
#[derive(Debug, PartialEq)]
pub struct Ran {
    pub words: Vec<String>,
    pub stdin: String,
    pub pipe: bool,
}

impl Client {
    /// The answers without a file: of a run with `--version`, and of any other.
    pub fn new(folder: &Folder, name: &str, version: &str, run: &str) -> Client {
        let dir = folder.at(&format!("ctl-{name}"));
        std::fs::create_dir_all(&dir).expect("the folder of the client");
        std::fs::write(format!("{dir}/version.default"), version).expect("written");
        std::fs::write(format!("{dir}/run.default"), run).expect("written");
        let text = format!(
            r#"#!/bin/sh
d='{dir}'
n=1; while ! mkdir "$d/$n" 2>/dev/null; do n=$((n+1)); done
printf '%s\n' "$@" > "$d/$n/words"
[ -p /dev/stdin ] && : > "$d/$n/pipe"
cat > "$d/$n/stdin"
case " $* " in *' --version '*) which=version ;; *) which=run ;; esac
if [ -e "$d/$which.hold" ]; then echo $$ > "$d/pid.part"; mv "$d/pid.part" "$d/pid"; exec sleep 60; fi
if [ -e "$d/$which.out" ]; then cat "$d/$which.out"; else cat "$d/$which.default"; fi
[ ! -e "$d/$which.err" ] || cat "$d/$which.err" >&2
exit "$(cat "$d/$which.code" 2>/dev/null || echo 0)"
"#
        );
        let program = folder.script(name, &text);
        Client { dir, program }
    }

    pub fn answer(&self, file: &str, text: &str) {
        std::fs::write(format!("{}/{file}", self.dir), text).expect("written");
    }

    pub fn ran(&self) -> Vec<Ran> {
        let read = |n: usize, name: &str| std::fs::read_to_string(format!("{}/{n}/{name}", self.dir));
        (1..)
            .map_while(|n| {
                let words = read(n, "words").ok()?;
                Some(Ran {
                    words: words.lines().map(str::to_owned).collect(),
                    stdin: read(n, "stdin").unwrap_or_default(),
                    pipe: std::path::Path::new(&format!("{}/{n}/pipe", self.dir)).exists(),
                })
            })
            .collect()
    }

    /// The pid of the run that holds.
    pub fn held(&self) -> Option<i32> {
        let text = std::fs::read_to_string(format!("{}/pid", self.dir)).ok()?;
        js::trim(&text).parse().ok()
    }
}

pub fn all() -> StartOptions {
    StartOptions {
        all: true,
        ..StartOptions::default()
    }
}

/// A line of the screen without its time and with one space between its words.
pub fn rows(text: &str) -> Vec<String> {
    text.lines()
        .map(|line| {
            let words: Vec<&str> = js::split_space(line)
                .into_iter()
                .filter(|word| !word.is_empty())
                .collect();
            let timed = words.first().is_some_and(|word| word.matches(':').count() == 2);
            words.get(usize::from(timed)..).unwrap_or_default().join(" ")
        })
        .collect()
}

pub async fn until(what: &str, done: impl Fn() -> bool) {
    let started = Instant::now();
    while !done() {
        assert!(started.elapsed() < Duration::from_secs(60), "waited for {what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Waits for a row of the screen.
pub async fn row(running: &Running, wanted: &str) {
    until(wanted, || rows(&running.err.text()).iter().any(|line| line == wanted)).await;
}

/// Starts to the last lines. A start that ends first is a panic with what it said.
pub async fn ready(running: &Running) {
    assert!(running.ready_or_ended().await, "it ended: {}", running.err.text());
    // The READY row is written just after the last of those lines.
    running.said(" READY ").await;
}

pub async fn stop(running: Running) {
    let (code, _, err) = running.stop().await;
    assert_eq!(code, Ok(0), "{err}");
}

pub async fn call(env: &Env, tool: &str, args: Value) -> (bool, String) {
    let kinds = ksp_kinds::all();
    let link = ksp_wire::broker::Link;
    let stderr = |_: &str| {};
    let key_file = |_: &ksp_base::Env| None;
    let ctx = CallContext::new(&kinds, &link, env, &stderr, &key_file);
    let answer = call_tool(tool, &args, &ctx).await;
    (answer.is_error, answer.text)
}

/// The messages of the audit log of one event, each after the name of its target.
pub fn logged(world: &World, event: &str) -> Vec<String> {
    let of = |entry: &Value, key: &str| entry.get(key).and_then(Value::as_str).unwrap_or_default().to_owned();
    world
        .log()
        .iter()
        .filter(|entry| of(entry, "event") == event)
        .map(|entry| js::trim(&format!("{} {}", of(entry, "target"), of(entry, "message"))).to_owned())
        .collect()
}

/// Every file of the session folder, in one text.
pub fn session_files(world: &World) -> String {
    let mut text = String::new();
    let mut folders = vec![std::path::PathBuf::from(world.state("session"))];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            if entry.path().is_dir() {
                folders.push(entry.path());
            } else {
                text.push_str(&std::fs::read_to_string(entry.path()).unwrap_or_default());
            }
        }
    }
    text
}

/// What a reviewer's provider was asked, and the address it listens on: every command is allowed.
pub struct Provider {
    pub base_url: String,
    pub asked: std::sync::Arc<std::sync::Mutex<Vec<Value>>>,
}

impl Provider {
    pub async fn start() -> Provider {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.expect("a port");
        let base_url = format!("http://{}/v1", listener.local_addr().expect("a port"));
        let asked: std::sync::Arc<std::sync::Mutex<Vec<Value>>> = Default::default();
        let into = asked.clone();
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let into = into.clone();
                tokio::spawn(async move {
                    let mut got = Vec::new();
                    let body = loop {
                        let mut piece = [0; 4096];
                        match socket.read(&mut piece).await {
                            Ok(0) | Err(_) => return,
                            Ok(length) => got.extend_from_slice(&piece[..length]),
                        }
                        let text = String::from_utf8_lossy(&got);
                        let Some((head, body)) = text.split_once("\r\n\r\n") else {
                            continue;
                        };
                        let length: usize = head
                            .to_ascii_lowercase()
                            .split_once("content-length:")
                            .and_then(|(_, rest)| rest.split("\r\n").next().map(js::trim)?.parse().ok())
                            .unwrap_or(0);
                        if body.len() >= length {
                            break body.to_owned();
                        }
                    };
                    let request = js::parse(&body).unwrap_or_default();
                    into.lock().expect("a lock").push(request);
                    let content = r#"{\"verdict\":\"allow\",\"certainty\":\"sure\",\"reason\":\"fine\"}"#;
                    let reply = format!(r#"{{"choices":[{{"message":{{"content":"{content}"}}}}]}}"#);
                    let head = format!(
                        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                        reply.len()
                    );
                    socket.write_all(format!("{head}{reply}").as_bytes()).await.ok();
                });
            }
        });
        Provider { base_url, asked }
    }

    pub fn count(&self) -> usize {
        self.asked.lock().expect("a lock").len()
    }
}

/// Writes the inventory of a world.
pub fn inventory(world: &World, inventory: &Value) {
    std::fs::write(world.folder.at("c/inventory.json"), js::stringify(inventory)).expect("written");
}
