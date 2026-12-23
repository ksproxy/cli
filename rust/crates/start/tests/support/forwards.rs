//! The world of test/portforward-world.js and of test/portforward-cluster-start.test.js: the JavaScript stand-ins of ssh
//! (in stream mode) and of kubectl (with its stand-in API) as the programs, and the services behind them in this process.

#![allow(dead_code)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::{Duration, Instant};

use ksp_base::{Env, js, paths};
use ksp_start::reconnect_cli::{Reconnect, reconnect_command};
use ksp_start::start::{Host, StartOptions};
use ksp_start::targets::Named;
use serde_json::{Value, json};

use crate::session::World;
use crate::term::{Term, launch, plain};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../test/fixtures");

/// A service on a port of this machine that answers `PING` with `PONG`.
pub fn pong() -> u16 {
    serve(|mut socket| {
        let _ = socket.read(&mut [0; 256]);
        let _ = socket.write_all(b"PONG\n");
        // It stays until the other end goes.
        while matches!(socket.read(&mut [0; 256]), Ok(1..)) {}
    })
}

/// A Redis as `simpleAnswer` of test/fixtures/resp-server.js.
pub fn redis() -> u16 {
    serve(|socket| {
        let mut read = BufReader::new(socket.try_clone().expect("the socket"));
        let mut socket = socket;
        loop {
            let mut line = String::new();
            let mut next = |line: &mut String| {
                line.clear();
                read.read_line(line).is_ok_and(|n| n > 0)
            };
            if !next(&mut line) {
                return;
            }
            let count: usize = js::trim(&line).trim_start_matches('*').parse().unwrap_or(0);
            let mut words = Vec::new();
            for _ in 0..count {
                if !(next(&mut line) && next(&mut line)) {
                    return;
                }
                words.push(js::trim(&line).to_owned());
            }
            let name = words.first().map(|w| js::upper(w)).unwrap_or_default();
            let answer = match name.as_str() {
                "AUTH" | "SELECT" | "SET" => "+OK\r\n".to_owned(),
                "PING" => "+PONG\r\n".to_owned(),
                "GET" => {
                    let value = format!("value-of-{}", words[1]);
                    format!("${}\r\n{value}\r\n", value.len())
                }
                _ => "-ERR unknown command\r\n".to_owned(),
            };
            if socket.write_all(answer.as_bytes()).is_err() {
                return;
            }
        }
    })
}

fn serve(connection: impl Fn(TcpStream) + Send + Clone + 'static) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    let port = listener.local_addr().expect("an address").port();
    std::thread::spawn(move || {
        for socket in listener.incoming().flatten() {
            let connection = connection.clone();
            std::thread::spawn(move || connection(socket));
        }
    });
    port
}

/// Sends the bytes to the port and gives what comes back first; empty when it is closed with no answer.
pub fn ask(port: u16, bytes: &[u8]) -> std::io::Result<String> {
    let mut socket = TcpStream::connect(("127.0.0.1", port))?;
    socket.set_read_timeout(Some(Duration::from_secs(30)))?;
    socket.write_all(bytes)?;
    let mut answer = [0; 256];
    match socket.read(&mut answer) {
        Ok(n) => Ok(String::from_utf8_lossy(&answer[..n]).into_owned()),
        Err(e) if e.kind() == std::io::ErrorKind::ConnectionReset => Ok(String::new()),
        Err(e) => Err(e),
    }
}

pub fn ping(port: u16) -> String {
    ask(port, b"PING\n").unwrap_or_else(|e| panic!("port {port}: {e}"))
}

/// `count` free ports, all held at once while they are chosen.
pub fn ports(count: usize) -> Vec<u16> {
    let held: Vec<TcpListener> = (0..count)
        .map(|_| TcpListener::bind("127.0.0.1:0").expect("a port"))
        .collect();
    held.iter()
        .map(|l| l.local_addr().expect("an address").port())
        .collect()
}

fn namespace(name: &str) -> String {
    format!("/api/v1/namespaces/{name}")
}

fn pods(ns: &str, app: &str) -> String {
    format!("{}/pods?labelSelector=app%3D{app}", namespace(ns))
}

/// Puts a service with one ready pod into the objects of the stand-in API.
pub fn service_of(api: &mut Value, ns: &str, name: &str, port: u16) {
    let service = json!({"spec": {"selector": {"app": name}, "ports": [{"port": port, "targetPort": port}]}});
    let pod = json!({"metadata": {"name": format!("{name}-0")},
        "status": {"phase": "Running", "conditions": [{"type": "Ready", "status": "True"}]}});
    api["objects"][format!("{}/services/{name}", namespace(ns))] = json!([200, service]);
    api["objects"][pods(ns, name)] = json!([200, {"items": [pod]}]);
}

/// The stand-in API of `API` of portforward-world.js: the port of each pod is the service at `port`.
pub fn api(port: u16) -> Value {
    let mut api = json!({"objects": {}, "ports": {"5432": port, "8080": port}});
    service_of(&mut api, "billing", "billing-db", 5432);
    service_of(&mut api, "reports", "reports", 8080);
    service_of(&mut api, "reports", "reports-api", 8080);
    api
}

/// The programs of the stand-ins in the environment of a world, and the file of the stand-in API.
pub fn with_stand_ins(world: &mut World, api: &Value) {
    let file = world.folder.at("api.json");
    std::fs::write(&file, js::stringify(api)).expect("written");
    for (name, value) in [
        ("KSPROXY_SSH", format!("{FIXTURES}/fake-ssh.js")),
        ("KSPROXY_KUBECTL", format!("{FIXTURES}/fake-kubectl.js")),
        ("KSPROXY_HEALTH_MS", "200".to_owned()),
        ("KSPROXY_FAKE_KUBECTL_API_FILE", file),
        ("KSPROXY_FAKE_SSH_PID_LOG", world.folder.at("pids")),
    ] {
        world.env.insert(name.to_owned(), value);
    }
}

/// The names that a killed run would leave in the folder of the sockets.
pub fn leftovers(env: &Env) -> Vec<String> {
    let folder = paths::socket_dir(env).expect("the folder");
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| ["fwd-", "kfw-", "tun-"].iter().any(|p| n.starts_with(p)))
        .collect();
    names.sort();
    names
}

/// The pid of a proxy of the forwards, from its file; waits for the file.
pub fn forward_pid(env: &Env, name: &str) -> i32 {
    let file = format!("{}/fwd-{name}.pid", paths::socket_dir(env).expect("the folder"));
    let started = Instant::now();
    loop {
        let pid = std::fs::read_to_string(&file)
            .ok()
            .and_then(|text| js::parse(&text).ok())
            .and_then(|value| value["pid"].as_i64());
        if let Some(pid) = pid {
            return pid as i32;
        }
        assert!(started.elapsed() < Duration::from_secs(60), "no {file}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

pub fn kill(pid: i32) {
    // SAFETY: a signal to a process that this test started.
    unsafe { libc::kill(pid, libc::SIGKILL) };
}

pub fn gone(pid: i32) -> bool {
    // SAFETY: signal 0 only asks whether it is there.
    unsafe { libc::kill(pid, 0) != 0 }
}

/// The messages of the openings of a target in the audit log.
pub fn openings(world: &World, target: &str) -> Vec<String> {
    let log = world.log();
    let of = log
        .iter()
        .filter(|e| e["event"] == "target_opening" && e["target"] == target);
    of.map(|e| js::to_text(&e["message"])).collect()
}

/// `ksproxy start` with the names of ports and of targets (`(flag, name)`), or `--all`.
pub fn begin(env: &Env, ports: &[&str], targets: &[(&str, &str)], all: bool, adjust: impl FnOnce(&mut Host)) -> Term {
    let mut named = Named {
        ports: (!ports.is_empty()).then(|| ports.iter().map(|p| (*p).to_owned()).collect()),
        ..Named::default()
    };
    for (key, name) in targets {
        named
            .kinds
            .entry((*key).to_owned())
            .or_default()
            .push((*name).to_owned());
    }
    let options = StartOptions {
        all,
        named,
        ..StartOptions::default()
    };
    launch(env, options, plain(), |host, _| adjust(host))
}

/// `ksproxy reconnect <name>`: the code, standard output and standard error.
pub async fn reconnect(env: &Env, name: &str) -> (i32, String, String) {
    let (io, out, err) = crate::support::kept();
    let rest = [name.to_owned()];
    let taken = Reconnect {
        project: None,
        named: false,
        rest: &rest,
    };
    let code = reconnect_command(&ksp_kinds::all(), taken, env, &io)
        .await
        .expect("no usage error");
    (code, out.text(), err.text())
}

/// The first row of the table with this kind, status and name, as the words after them.
pub fn rows(err: &str, kind: &str, status: &str, name: &str) -> String {
    err.lines()
        .find_map(|line| row_of(line, kind, status, name))
        .unwrap_or_else(|| panic!("no row {kind} {status} {name} in:\n{err}"))
}

pub fn row_of(line: &str, kind: &str, status: &str, name: &str) -> Option<String> {
    let mut words = line.split(' ').filter(|w| !w.is_empty());
    let found = [words.next()?, words.next()?, words.next()?] == [kind, status, name];
    found.then(|| words.collect::<Vec<_>>().join(" "))
}
