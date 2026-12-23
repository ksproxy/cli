//! The cases of test/redis-tunnel.test.js and test/http-tunnel.test.js that run `start`: tunnelled targets of redis,
//! http, elasticsearch and rabbitmq through the fake ssh, whose stream is this program. The JavaScript has no such file
//! for kafka.
//!
//! Not here: the cases of the engines and of `tunnelTo`, and those of `doctor`, which are of other parts.

#[path = "support/fake.rs"]
mod fake;
#[path = "../../mcpkind/tests/common/http.rs"]
mod http;
#[path = "support/relay.rs"]
mod relay;
#[path = "said_support/mod.rs"]
mod said_support;
#[path = "support/session.rs"]
mod session;
mod support;

use std::sync::{Arc, Mutex};

use ksp_base::{js, paths};
use ksp_start::start::StartOptions;
use ksp_start::targets::Named;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

use said_support::*;
use session::{Running, World};

#[test]
fn relay_process() {
    relay::relay();
}

const JUMP: &str = "ssh -i .ssh/app_key opsuser@192.0.2.10";
const ROUTE_PARTS: [&str; 4] = ["bastion1", "app_key", "opsuser", "192.0.2.10"];
const PASSWORD: &str = "pw-T7NNEL-77aa-unmistakable";
const TOKEN: &str = "tk-T7NNEL-41c9-unmistakable";
const USER: &str = "opsreader";
const REFUSED: &str = "channel 0: open failed: connect failed: Connection refused";

fn route() -> Value {
    json!({"host": "bastion1", "jumps": [JUMP]})
}

// The text without the lines that say an old field of the inventory.
fn without_old_fields(text: &str) -> String {
    text.lines()
        .filter(|line| !line.contains(" is old; write "))
        .collect::<Vec<_>>()
        .join("\n")
}

/// A world whose streams reach the service at `port`; `stream` is what a stream runs.
fn tunnelled_world(inventory: &Value, port: u16, stream: &str) -> World {
    let mut world = world(json!({"ssh": []}));
    let mut env = world.folder.env_with_streams(port, stream);
    let more = [
        ("NO_COLOR", "1"),
        ("KSPROXY_HEALTH_MS", "600000"),
        ("HT_TUNNEL_TOKEN", TOKEN),
        ("HT_TUNNEL_USER", USER),
        ("HT_TUNNEL_PASSWORD", PASSWORD),
        ("REDIS_TUNNEL_PASSWORD", PASSWORD),
    ];
    env.extend(more.map(|(name, value)| (name.to_owned(), value.to_owned())));
    std::fs::write(world.folder.at("c/inventory.json"), js::stringify(inventory)).expect("written");
    world.env = env;
    world
}

fn start(world: &World, names: &[(&str, &str)]) -> Running {
    let mut named = Named::default();
    for (kind, name) in names {
        named.kinds.insert((*kind).to_owned(), vec![(*name).to_owned()]);
    }
    let kinds = kinds_with(Vec::new());
    let options = StartOptions {
        named,
        ..StartOptions::default()
    };
    session::run(&world.env, options, move |host| {
        host.kinds = kinds;
        host.limits.opening_ms = 600_000;
    })
}

async fn no_child_left(world: &World) {
    let pids = world.folder.pids();
    assert!(!pids.is_empty(), "a stream ran");
    until("every stream ssh to end", || {
        // SAFETY: signal 0 is sent to nothing; it only asks whether the process is there.
        pids.iter().all(|pid| unsafe { libc::kill(*pid, 0) } != 0)
    })
    .await;
}

fn session_keys(world: &World, name: &str) -> Vec<String> {
    let session = world.session().expect("the session");
    let targets = session["targets"].as_array().expect("targets");
    let target = targets.iter().find(|t| t["name"] == name).expect("the target");
    let mut keys: Vec<String> = target.as_object().expect("a target").keys().cloned().collect();
    keys.sort();
    keys
}

/// Every text that the agent can see: the answers, the list, session.json, AGENT.md and the entries of the calls.
async fn shown(world: &World, mut texts: Vec<String>) -> Vec<String> {
    let kinds = kinds_with(Vec::new());
    texts.push(call(&world.env, &kinds, "list_targets", json!({})).await.1);
    let dir = paths::session_dir(&world.env).expect("the folder");
    for file in ["session.json", "AGENT.md"] {
        texts.push(std::fs::read_to_string(format!("{dir}/{file}")).expect("a file"));
    }
    texts.extend(entries(&world.env, "call").iter().map(js::stringify));
    texts
}

/// Each command that the server got.
type Commands = Arc<Mutex<Vec<Vec<String>>>>;

/// A server of RESP on 127.0.0.1.
async fn resp() -> (u16, Commands) {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.expect("a port");
    let port = listener.local_addr().expect("a port").port();
    let commands: Commands = Arc::default();
    let seen = commands.clone();
    tokio::spawn(async move {
        while let Ok((socket, _)) = listener.accept().await {
            let seen = seen.clone();
            tokio::spawn(async move {
                let (from, mut to) = socket.into_split();
                let mut from = BufReader::new(from);
                while let Some(words) = read_command(&mut from).await {
                    seen.lock().expect("the commands").push(words.clone());
                    let answer = match words[0].to_uppercase().as_str() {
                        "AUTH" | "SELECT" => "+OK\r\n".to_owned(),
                        "PING" => "+PONG\r\n".to_owned(),
                        "GET" => {
                            let value = format!("value-of-{}", words[1]);
                            format!("${}\r\n{value}\r\n", value.len())
                        }
                        _ => "-ERR unknown command\r\n".to_owned(),
                    };
                    if to.write_all(answer.as_bytes()).await.is_err() {
                        break;
                    }
                }
            });
        }
    });
    (port, commands)
}

async fn read_command(from: &mut BufReader<tokio::net::tcp::OwnedReadHalf>) -> Option<Vec<String>> {
    async fn number(from: &mut BufReader<tokio::net::tcp::OwnedReadHalf>, sign: char) -> Option<usize> {
        let mut line = String::new();
        from.read_line(&mut line).await.ok()?;
        line.strip_prefix(sign)?.strip_suffix("\r\n")?.parse().ok()
    }
    let count = number(from, '*').await?;
    let mut words = Vec::new();
    for _ in 0..count {
        let size = number(from, '$').await?;
        let mut word = vec![0; size + 2];
        from.read_exact(&mut word).await.ok()?;
        word.truncate(size);
        words.push(String::from_utf8_lossy(&word).into_owned());
    }
    Some(words)
}

fn words(all: &[&[&str]]) -> Vec<Vec<String>> {
    let command = |command: &&[&str]| command.iter().map(|word| (*word).to_owned()).collect();
    all.iter().map(command).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tunnelled_redis_target_has_the_trial_then_calls_and_nothing_of_the_route_is_shown() {
    let (port, commands) = resp().await;
    let inventory = json!({"redis": [{"name": "cache", "host": "cache.internal", "port": 6379,
        "passwordEnv": "REDIS_TUNNEL_PASSWORD", "db": 2, "allow": ["GET *", "PING"], "tunnel": route()}]});
    let world = tunnelled_world(&inventory, port, relay::SCRIPT);
    let started = start(&world, &[("redis", "cache")]);
    started.ready().await;
    let got = || commands.lock().expect("the commands").clone();
    // The trial is the doctor check, through the tunnel.
    assert_eq!(got(), words(&[&["AUTH", PASSWORD], &["SELECT", "2"], &["PING"]]));
    let err = started.err.text();
    assert!(
        rows(&err).iter().any(|row| row.starts_with("rds OPENING cache")),
        "{err}"
    );
    assert_eq!(
        openings_of(&world.env, "cache"),
        ["cache.internal:6379, database 2, password from REDIS_TUNNEL_PASSWORD, through bastion1, then 1 jump"]
    );
    let new = without_old_fields(&err);
    assert!(
        !new.contains("bastion1") && !new.contains("REDIS_TUNNEL_PASSWORD"),
        "{err}"
    );
    assert!(err.contains("WARN"), "{err}");
    let before = got().len();
    let kinds = kinds_with(Vec::new());
    let mut agent = world.env.clone();
    agent.remove("REDIS_TUNNEL_PASSWORD");
    let args = json!({"target": "cache", "command": "get k1"});
    let answer = call(&agent, &kinds, "redis_command", args).await;
    assert_eq!(
        answer,
        (false, "exit code: 0\n--- stdout ---\n\"value-of-k1\"".to_owned())
    );
    assert_eq!(
        got()[before..],
        words(&[&["AUTH", PASSWORD], &["SELECT", "2"], &["GET", "k1"]])
    );
    assert_eq!(entries(&world.env, "call").len(), 1);
    for text in shown(&world, vec![answer.1]).await {
        for part in ROUTE_PARTS.iter().chain([&PASSWORD]) {
            assert!(!text.contains(part), "{part} must not appear: {text}");
        }
    }
    let keys = session_keys(&world, "cache");
    let want = [
        "allow",
        "db",
        "description",
        "host",
        "kind",
        "name",
        "passwordEnv",
        "port",
        "state",
        "tls",
        "userEnv",
    ];
    assert_eq!(keys, want);
    let (code, _, err) = started.stop().await;
    assert_eq!(code, Ok(0), "{err}");
    no_child_left(&world).await;
}

/// It answers every request with JSON that names the user of basic auth, and echoes the token of the token target.
async fn web() -> http::Server {
    http::Server::new(|request, steps| {
        let token = request
            .header("authorization")
            .is_some_and(|value| value.contains(TOKEN));
        let body = if token {
            format!("{{\"token\":\"{TOKEN}\"}}")
        } else {
            format!("{{\"status\":\"green\",\"name\":\"{USER}\"}}")
        };
        for step in http::reply(200, &[("content-type", "application/json")], &body) {
            steps.send(step).ok();
        }
    })
    .await
}

fn entries_with(tunnel: &Value) -> Value {
    json!({
        "http": [{"name": "grafana", "baseUrl": "http://grafana.internal.example.com:3000/",
            "auth": {"bearerEnv": "HT_TUNNEL_TOKEN"}, "allow": ["GET /api/search"], "tunnel": tunnel}],
        "elasticsearch": [{"name": "es-logs", "url": "http://es.internal.example.com:9200", "userEnv": "HT_TUNNEL_USER",
            "passwordEnv": "HT_TUNNEL_PASSWORD", "allow": ["GET /_cat/..."], "tunnel": tunnel}],
        "rabbitmq": [{"name": "mq-prod", "url": "http://mq.internal.example.com:15672", "userEnv": "HT_TUNNEL_USER",
            "passwordEnv": "HT_TUNNEL_PASSWORD", "allow": ["GET /api/queues/..."], "tunnel": tunnel}],
    })
}

fn port_of(server: &http::Server) -> u16 {
    server
        .base
        .rsplit(':')
        .next()
        .and_then(|port| port.parse().ok())
        .expect("a port")
}

const ALL_THREE: [(&str, &str); 3] = [
    ("http", "grafana"),
    ("elasticsearch", "es-logs"),
    ("rabbitmq", "mq-prod"),
];

#[tokio::test(flavor = "multi_thread")]
async fn a_tunnelled_target_of_each_http_kind_has_the_trial_then_calls_and_nothing_of_the_route_is_shown() {
    let service = web().await;
    let world = tunnelled_world(&entries_with(&route()), port_of(&service), relay::SCRIPT);
    let started = start(&world, &ALL_THREE);
    started.ready().await;
    let head = |request: &http::Got| {
        let host = request.header("host").unwrap_or_default();
        format!("{} {} {host}", request.method, request.path)
    };
    // The trials: OPTIONS * for http, the fixed GET of elasticsearch and of rabbitmq, each with the real host.
    let mut heads: Vec<String> = service.got().iter().map(head).collect();
    heads.sort();
    assert_eq!(
        heads,
        [
            "GET /_cluster/health es.internal.example.com:9200",
            "GET /api/whoami mq.internal.example.com:15672",
            "OPTIONS * grafana.internal.example.com:3000",
        ]
    );
    let err = started.err.text();
    for (kind, name) in [("http", "grafana"), ("es", "es-logs"), ("mq", "mq-prod")] {
        let opening = format!("{kind} OPENING {name}");
        assert!(rows(&err).iter().any(|row| row.starts_with(&opening)), "{err}");
        let up = format!("{kind} UP {name} ");
        let found = rows(&err).into_iter().find(|row| row.starts_with(&up));
        assert!(found.is_some_and(|row| row.ends_with(" 1 rule")), "{err}");
    }
    assert_eq!(
        openings_of(&world.env, "grafana"),
        ["http://grafana.internal.example.com:3000/, bearer token from HT_TUNNEL_TOKEN, through bastion1, then 1 jump"]
    );
    let begins = |name: &str, start: &str| {
        let said = openings_of(&world.env, name);
        assert!(said.len() == 1 && said[0].starts_with(start), "{said:?}");
    };
    // The audit log cuts a long message with a dots sign.
    begins(
        "es-logs",
        "http://es.internal.example.com:9200/, basic auth from HT_TUNNEL_USER and HT_TUNNEL_PASSWORD, through \
         bastion1, then 1 j",
    );
    begins("mq-prod", "http://mq.internal.example.com:15672/, basic auth from ");
    let new = without_old_fields(&err);
    assert!(!new.contains("bastion1") && !new.contains("HT_TUNNEL_"), "{err}");
    assert!(!err.contains("does not check the certificate"), "{err}");

    let kinds = kinds_with(Vec::new());
    let mut agent = world.env.clone();
    for name in ["HT_TUNNEL_TOKEN", "HT_TUNNEL_USER", "HT_TUNNEL_PASSWORD"] {
        agent.remove(name);
    }
    let before = service.got().len();
    let mut answers = Vec::new();
    for (tool, target, path) in [
        ("http_request", "grafana", "/api/search"),
        ("elasticsearch_request", "es-logs", "/_cat/indices"),
        ("rabbitmq_request", "mq-prod", "/api/queues/%2F"),
    ] {
        let args = json!({"target": target, "method": "GET", "path": path});
        answers.push(call(&agent, &kinds, tool, args).await);
    }
    let body = |json: &str| format!("exit code: 0\n--- stdout ---\nHTTP 200\ncontent-type: application/json\n\n{json}");
    assert_eq!(answers[0], (false, body("{\"token\":\"[hidden]\"}")));
    // The user name of basic auth is held as a secret too.
    assert_eq!(
        answers[1],
        (false, body("{\"status\":\"green\",\"name\":\"[hidden]\"}"))
    );
    assert!(!answers[2].0, "{}", answers[2].1);
    let basic = js::base64_encode(format!("{USER}:{PASSWORD}").as_bytes());
    let calls = service.got().split_off(before);
    let want = [
        (
            "/api/search",
            "grafana.internal.example.com:3000",
            format!("Bearer {TOKEN}"),
        ),
        (
            "/_cat/indices",
            "es.internal.example.com:9200",
            format!("Basic {basic}"),
        ),
        (
            "/api/queues/%2F",
            "mq.internal.example.com:15672",
            format!("Basic {basic}"),
        ),
    ];
    assert_eq!(calls.len(), 3);
    for (request, (path, host, authorization)) in calls.iter().zip(&want) {
        assert_eq!((request.method.as_str(), request.path.as_str()), ("GET", *path));
        assert_eq!(request.header("host"), Some(*host));
        assert_eq!(request.header("authorization"), Some(authorization.as_str()));
    }
    assert_eq!(entries(&world.env, "call").len(), 3);
    for text in shown(&world, answers.into_iter().map(|answer| answer.1).collect()).await {
        for part in ROUTE_PARTS.iter().chain(&[TOKEN, PASSWORD, USER, basic.as_str()]) {
            assert!(!text.contains(part), "{part} must not appear: {text}");
        }
    }
    for name in ["grafana", "es-logs", "mq-prod"] {
        let keys = session_keys(&world, name);
        assert_eq!(
            keys,
            ["allow", "auth", "baseUrl", "description", "kind", "name", "state"],
            "{name}"
        );
    }
    let (code, _, err) = started.stop().await;
    assert_eq!(code, Ok(0), "{err}");
    no_child_left(&world).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_trial_that_fails_skips_the_target_with_the_layer_the_route_or_the_service() {
    let service = web().await;
    let fail = format!("echo '{REFUSED}' >&2; exit 255");
    let world = tunnelled_world(&entries_with(&route()), port_of(&service), &fail);
    let (code, _, err) = start(&world, &ALL_THREE[..2]).ended().await;
    assert_eq!(code, Ok(1), "{err}");
    for start in ["http SKIPPED grafana", "es SKIPPED es-logs"] {
        let row = rows(&err).into_iter().find(|row| row.starts_with(start));
        let why = format!("the route failed: {REFUSED}");
        assert!(row.is_some_and(|row| row.ends_with(&why)), "{err}");
    }
    assert!(service.got().is_empty());

    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.expect("a port");
    let port = listener.local_addr().expect("a port").port();
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            socket.write_all(b"SSH-2.0-OpenSSH_9.6\r\n").await.ok();
            socket.shutdown().await.ok();
        }
    });
    let world = tunnelled_world(&entries_with(&json!({"host": "bastion1"})), port, relay::SCRIPT);
    let (code, _, err) = start(&world, &ALL_THREE[..1]).ended().await;
    assert_eq!(code, Ok(1), "{err}");
    let row = rows(&err)
        .into_iter()
        .find(|row| row.starts_with("http SKIPPED grafana"));
    let why = "the service did not answer through the tunnel: no HTTP answer from port 3000 through the tunnel \
        (not HTTP)";
    assert!(row.is_some_and(|row| row.ends_with(why)), "{err}");
    no_child_left(&world).await;
}
