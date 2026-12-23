//! Many sessions against Node, each from a seed: an inventory of several kinds with made-up programs, random calls,
//! reconnects, failed opens and stops. `KSPROXY_NODE=... cargo test -p ksp-start --test node_random -- --ignored`;
//! `KSPROXY_SEEDS=A..B` chooses the seeds.

#[path = "support/compare.rs"]
mod compare;
#[path = "support/fake.rs"]
mod fake;
#[path = "support/session.rs"]
mod session;
mod support;

use std::io::{Read, Write};

use compare::{Call, Script, compare};
use ksp_base::js;
use ksp_start::signals::Signal;
use serde_json::{Value, json};
use session::World;

struct Random(u64);

impl Random {
    fn next(&mut self, below: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % below.max(1) as u64).unwrap_or(0)
    }

    fn chance(&mut self, percent: usize) -> bool {
        self.next(100) < percent
    }

    fn some<'a>(&mut self, of: &[&'a str]) -> Vec<&'a str> {
        of.iter().copied().filter(|_| self.chance(50)).collect()
    }

    fn one<'a>(&mut self, of: &[&'a str]) -> &'a str {
        of[self.next(of.len())]
    }
}

// A service that answers each request with the path it got; it lives as long as the test.
fn service() -> u16 {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("a port");
    let port = listener.local_addr().expect("a port").port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            std::thread::spawn(move || {
                let mut got = [0_u8; 4096];
                let Ok(length) = stream.read(&mut got) else { return };
                let line = String::from_utf8_lossy(&got[..length]).into_owned();
                let line = line.lines().next().unwrap_or_default().to_owned();
                let status = if line.contains("missing") {
                    "404 Not Found"
                } else {
                    "200 OK"
                };
                let body = format!("you asked: {line}\n");
                let answer = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                stream.write_all(answer.as_bytes()).ok();
            });
        }
    });
    port
}

fn fixture(name: &str) -> String {
    format!("{}/../../../test/fixtures/{name}", env!("CARGO_MANIFEST_DIR"))
}

struct Plan {
    inventory: Value,
    env: Vec<(String, String)>,
    script: Script,
}

fn plan(seed: u64, port: u16) -> Plan {
    let mut random = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut targets = serde_json::Map::new();
    let mut calls: Vec<(&'static str, String, Value)> = Vec::new();
    let mut names = vec!["nothing-here".to_owned()];
    let rules =
        |random: &mut Random, of: &[&str]| -> Vec<String> { random.some(of).into_iter().map(str::to_owned).collect() };
    let described = |random: &mut Random, mut entry: Value| {
        if random.chance(50) {
            entry["description"] = json!(random.one(&["the front", "", "data, read only", "ünï ✓ target"]));
        }
        entry
    };

    let mut ssh = Vec::new();
    for i in 1..=random.next(4) {
        let name = format!("web{i}");
        let entry = json!({ "name": name, "host": format!("web{i}.example.com"),
            "allow": rules(&mut random, &["uptime", "df -h", "ls *"]) });
        ssh.push(described(&mut random, entry));
        names.push(name);
    }
    let mut command = Vec::new();
    for i in 1..=random.next(3) {
        let name = format!("report{i}");
        let entry = json!({ "name": name, "program": "@F@/report", "allow": rules(&mut random, &["summary", "usage *", "fail"]) });
        command.push(described(&mut random, entry));
        for _ in 0..random.next(3) {
            let input = random.one(&["summary", "usage disk", "fail", "rm -rf /", "usage a b", "summary;x"]);
            calls.push(("command", name.clone(), input.into()));
        }
        names.push(name);
    }
    let mut http = Vec::new();
    for i in 1..=random.next(3) {
        let name = format!("api{i}");
        let mut entry = json!({ "name": name, "baseUrl": format!("http://127.0.0.1:{port}"),
            "allow": rules(&mut random, &["GET /a", "GET /missing", "GET /v1/*", "POST /a"]) });
        if random.chance(30) {
            entry["tunnel"] = json!({ "host": "bastion1" });
            entry["baseUrl"] = json!("http://svc.example.com:8080");
        }
        http.push(described(&mut random, entry));
        for _ in 0..random.next(3) {
            let method = random.one(&["GET", "GET", "POST", "DELETE"]);
            let path = random.one(&["/a", "/missing", "/v1/x", "/b"]);
            calls.push(("http", name.clone(), json!({ "method": method, "path": path })));
        }
        names.push(name);
    }
    let mut postgres = Vec::new();
    for i in 1..=random.next(3) {
        let name = format!("db{i}");
        let entry = json!({ "name": name, "host": format!("db{i}.example.com"), "database": "shop", "user": "agent_ro",
            "passwordEnv": "DB_PASSWORD", "allow": rules(&mut random, &["select *", "select 1"]) });
        postgres.push(described(&mut random, entry));
        for _ in 0..random.next(3) {
            let input = random.one(&["select 1", "select * from orders", "drop table orders", "select fail"]);
            calls.push(("postgres", name.clone(), input.into()));
        }
        names.push(name);
    }
    for (key, list) in [
        ("ssh", ssh),
        ("command", command),
        ("http", http),
        ("postgres", postgres),
    ] {
        if !list.is_empty() {
            targets.insert(key.to_owned(), Value::Array(list));
        }
    }
    if targets.is_empty() {
        targets.insert(
            "ssh".to_owned(),
            json!([{ "name": "web1", "host": "web1.example.com", "allow": ["uptime"] }]),
        );
        names.push("web1".to_owned());
    }

    let mut env = vec![("DB_PASSWORD".to_owned(), "made-up-password".to_owned())];
    if random.chance(15) {
        env.clear();
    }
    env.push(("KSPROXY_PSQL".to_owned(), fixture("fake-psql.js")));
    if random.chance(30) {
        let host = random.one(&["web1.example.com", "web2.example.com", "bastion1"]);
        env.push(("KSPROXY_FAKE_FAIL".to_owned(), host.to_owned()));
    }
    let mut script_calls = Vec::new();
    for (kind, name, input) in calls {
        script_calls.push(Call { kind, name, input });
    }
    let reconnects = (0..random.next(3))
        .map(|_| names[random.next(names.len())].clone())
        .collect();
    Plan {
        inventory: json!({ "targets": targets }),
        env,
        script: Script {
            format: [None, None, None, Some("json"), Some("{id} {name} {status} {command}")][random.next(5)],
            calls: script_calls,
            reconnects,
            stop: [Signal::Interrupt, Signal::Terminate, Signal::HangUp][random.next(3)],
        },
    }
}

fn world(plan: &Plan, service: u16) -> World {
    let mut world = World::new(&json!({}));
    world.folder.script(
        "report",
        "#!/bin/sh\necho \"report of $*\"\n[ \"$1\" != fail ] || { echo no >&2; exit 1; }\n[ \"$1\" != usage ] || exit 3\n",
    );
    let text = js::stringify(&plan.inventory).replace("@F@", world.folder.path());
    std::fs::write(world.folder.at("c/inventory.json"), text).expect("written");
    for (name, value) in &plan.env {
        world.env.insert(name.clone(), value.clone());
    }
    world.env.insert("KSPROXY_FAKE_PORT".to_owned(), service.to_string());
    world.env.insert("KSPROXY_FAKE_STREAM".to_owned(), STREAM.to_owned());
    world
}

// The stream of a tunnel: Node's own stand-in of `ssh -W`, to the port of the service.
const STREAM: &str = "exec node -e \"const n=require('net').connect(Number(process.env.KSPROXY_FAKE_PORT),'127.0.0.1');process.stdin.pipe(n);n.pipe(process.stdout);n.on('close',()=>process.exit(0))\"";

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs Node: KSPROXY_NODE"]
async fn many_random_sessions() {
    let seeds = std::env::var("KSPROXY_SEEDS").unwrap_or_else(|_| "0..10".to_owned());
    let (from, to) = seeds.split_once("..").expect("KSPROXY_SEEDS=A..B");
    let port = service();
    for seed in from.parse::<u64>().expect("a seed")..to.parse::<u64>().expect("a seed") {
        eprintln!("seed {seed}");
        let plan = plan(seed, port);
        compare(&world(&plan, port), &world(&plan, port), &plan.script).await;
    }
}
