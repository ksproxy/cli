//! A server `web1` and a cluster `lab`, against the stand-ins of ssh and kubectl, and what a test reads of the run.
//! The test programs that use it have the test `fake_kubectl`.

#![allow(dead_code)]

use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::time::Duration;

use ksp_agent::tools::{CallContext, call_tool};
use ksp_base::js;
use ksp_start::start::StartOptions;
use serde_json::{Value, json};

use crate::kubectl;
use crate::session::{Running, World};

/// A port that nothing listens on now.
pub fn free_port() -> u16 {
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("a port");
    listener.local_addr().expect("a port").port()
}

pub fn listening(port: u16) -> bool {
    TcpStream::connect(("127.0.0.1", port)).is_ok()
}

pub struct Two {
    pub world: World,
    pub port: u16,
}

pub fn two() -> Two {
    two_with(&["uptime"])
}

// A server `web1` and a cluster `lab` behind a tunnel.
pub fn two_with(allow: &[&str]) -> Two {
    let (port, local) = (free_port(), free_port());
    let mut world = World::new(&json!({ "targets": {} }));
    let kubeconfig = world.folder.at("kube.yaml");
    std::fs::write(&kubeconfig, "apiVersion: v1\n").expect("a kubeconfig");
    let inventory = json!({ "targets": {
        "ssh": [{ "name": "web1", "host": "web1.example.com", "description": "web box", "allow": allow }],
        "kubernetes": [{
            "name": "lab", "kubeconfig": kubeconfig, "proxyPort": port,
            "tunnel": { "host": "tunhost", "localPort": local, "remote": "127.0.0.1:6443" },
            "description": "lab cluster", "allow": ["get ..."],
        }],
    } });
    std::fs::write(world.folder.at("c/inventory.json"), js::stringify(&inventory)).expect("written");
    let script = world.folder.script("kubectl", kubectl::SCRIPT);
    let own = std::env::current_exe().expect("this program");
    let settings = [
        ("KSPROXY_KUBECTL", script.as_str()),
        ("KSP_EXE", own.to_str().expect("UTF-8")),
        ("KSPROXY_FAKE_SHELL", "1"),
    ];
    for (name, value) in settings {
        world.env.insert(name.to_owned(), value.to_owned());
    }
    Two { world, port }
}

pub fn all() -> StartOptions {
    StartOptions {
        all: true,
        ..StartOptions::default()
    }
}

pub fn only(kind: &str, name: &str) -> StartOptions {
    let mut options = StartOptions::default();
    options.named.kinds.insert(kind.into(), vec![name.into()]);
    options
}

// One call of a tool as `ksproxy mcp` makes it.
pub async fn call(world: &World, tool: &str, args: Value) -> (bool, String) {
    let kinds = ksp_kinds::all();
    let link = ksp_wire::broker::Link;
    let stderr = |_: &str| {};
    let key_file = |_: &ksp_base::Env| None;
    let ctx = CallContext::new(&kinds, &link, &world.env, &stderr, &key_file);
    let answer = call_tool(tool, &args, &ctx).await;
    (answer.is_error, answer.text)
}

// A line of the screen without its time and with one space between its words.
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

pub fn mode(path: &str) -> u32 {
    std::fs::metadata(path).expect("there").permissions().mode() & 0o777
}

pub fn sockets(world: &World) -> Vec<String> {
    let found = std::fs::read_dir(world.state("s")).into_iter().flatten().flatten();
    found
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect()
}

pub async fn until(what: &str, done: impl Fn() -> bool) {
    let started = std::time::Instant::now();
    while !done() {
        assert!(started.elapsed() < Duration::from_secs(60), "waited for {what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

pub async fn row(running: &Running, wanted: &str) {
    until(wanted, || {
        let mut all = rows(&running.out.text());
        all.extend(rows(&running.err.text()));
        all.iter().any(|line| line.starts_with(wanted))
    })
    .await;
}
