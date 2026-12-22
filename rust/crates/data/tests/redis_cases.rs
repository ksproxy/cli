//! The cases of the JavaScript tests of the redis kind that the replay does not reach: `perform` and `doctor` against
//! a small server of the test, directly and over a tunnel, and `redisConnection`. CASES.md names them.

use ksp_base::allowlist::Decision;
use ksp_base::resp::encode_command;
use ksp_base::traits::{
    CallCtx, CheckCtx, Checkup, Decided, Detail, Duplex, Kind, Names, Opened, Performed, Tool, Tunnel, TunnelWay,
    ValidateCtx,
};
use ksp_base::{Env, Object, js, stand_ins};
use ksp_data::redis::connection::{TLS_ASKED, redis_connection};
use ksp_data::redis::{RedisKind, check_host_name};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;

mod common;
use common::object;

const PASSWORD: &str = "pw-R3D1S-k1nd-77e2-unmistakable";
const PASSWORD_VAR: &str = "REDIS_TEST_PASSWORD";

type Commands = Arc<Mutex<Vec<Vec<String>>>>;

/// The commands of the buffer, and how many bytes they took.
fn parse(buffer: &[u8]) -> (Vec<Vec<String>>, usize) {
    let mut at = 0;
    let line = |at: &mut usize| {
        let end = buffer[*at..].windows(2).position(|w| w == b"\r\n")?;
        let text = String::from_utf8_lossy(&buffer[*at..*at + end]).into_owned();
        *at += end + 2;
        Some(text)
    };
    let mut commands = Vec::new();
    let mut used = 0;
    loop {
        let command = (|| {
            let count: usize = line(&mut at)?.strip_prefix('*')?.parse().ok()?;
            let mut words = Vec::new();
            for _ in 0..count {
                let size: usize = line(&mut at)?.strip_prefix('$')?.parse().ok()?;
                let word = buffer.get(at..at + size)?;
                words.push(String::from_utf8_lossy(word).into_owned());
                at += size + 2;
            }
            (at <= buffer.len()).then_some(words)
        })();
        let Some(command) = command else {
            return (commands, used);
        };
        used = at;
        commands.push(command);
    }
}

struct Server {
    port: u16,
    commands: Commands,
    /// How many connections the client closed.
    closed: Arc<Mutex<usize>>,
}

impl Server {
    fn taken(&self) -> Vec<Vec<String>> {
        std::mem::take(&mut self.commands.lock().unwrap())
    }
}

/// A stand-in redis server on the loopback address: `answer` gives the bytes for a command, or nothing.
async fn server(answer: fn(&[String]) -> Option<String>) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let commands = Commands::default();
    let closed = Arc::new(Mutex::new(0));
    let (seen, ended) = (commands.clone(), closed.clone());
    tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let (seen, ended) = (seen.clone(), ended.clone());
            tokio::spawn(async move {
                let mut pending = Vec::new();
                let mut chunk = [0; 4096];
                while let Ok(n @ 1..) = socket.read(&mut chunk).await {
                    pending.extend_from_slice(&chunk[..n]);
                    let (commands, used) = parse(&pending);
                    pending.drain(..used);
                    for words in commands {
                        seen.lock().unwrap().push(words.clone());
                        if let Some(reply) = answer(&words) {
                            let _ = socket.write_all(reply.as_bytes()).await;
                        }
                    }
                }
                *ended.lock().unwrap() += 1;
            });
        }
    });
    Server { port, commands, closed }
}

fn simple(words: &[String]) -> Option<String> {
    Some(match words[0].to_ascii_uppercase().as_str() {
        "AUTH" | "SELECT" | "SET" => "+OK\r\n".to_owned(),
        "PING" => "+PONG\r\n".to_owned(),
        "GET" => "$1\r\nv\r\n".to_owned(),
        _ => ":3\r\n".to_owned(),
    })
}

fn silent(words: &[String]) -> Option<String> {
    if words[0] == "AUTH" {
        Some("+OK\r\n".to_owned())
    } else {
        None
    }
}

/// A tunnel whose stream is a socket to the stand-in server, or fails.
struct Way {
    port: Option<u16>,
    made: Mutex<usize>,
}

impl Tunnel for Way {
    fn connect(&self) -> ksp_base::traits::Boxed<'_, Result<Box<dyn Duplex>, String>> {
        *self.made.lock().unwrap() += 1;
        Box::pin(async move {
            let port = self.port.ok_or("the shared connection is not open")?;
            let socket = TcpStream::connect(("127.0.0.1", port))
                .await
                .map_err(|e| e.to_string())?;
            Ok(Box::new(socket) as Box<dyn Duplex>)
        })
    }
}

fn way(port: Option<u16>) -> Arc<Way> {
    Arc::new(Way {
        port,
        made: Mutex::new(0),
    })
}

fn target(over: Value) -> Object {
    let mut target = object(&json!({
        "kind": "redis", "name": "cache", "host": "cache.internal", "port": 6379, "tls": false, "db": 2,
        "userEnv": null, "passwordEnv": PASSWORD_VAR, "description": "", "allow": ["GET *"], "block": [],
    }));
    target.extend(object(&over));
    target
}

fn local(port: u16, over: Value) -> Object {
    let mut all = target(over);
    all.insert("host".into(), "127.0.0.1".into());
    all.insert("port".into(), port.into());
    all
}

fn secrets() -> Env {
    [(PASSWORD_VAR.to_owned(), PASSWORD.to_owned())].into_iter().collect()
}

struct Call<'a> {
    tunnel: Option<Arc<Way>>,
    secrets: &'a Env,
    time_limit: Duration,
    max_bytes: usize,
    stop: watch::Receiver<bool>,
}

fn call(secrets: &Env) -> Call<'_> {
    Call {
        tunnel: None,
        secrets,
        time_limit: Duration::from_secs(5),
        max_bytes: 1 << 20,
        stop: watch::channel(false).1,
    }
}

fn opened(target: &Object, tunnel: Option<Arc<Way>>) -> Opened {
    Opened {
        target: target.clone(),
        tunnel: tunnel.map(|t| t as Arc<dyn Tunnel>),
        ..Opened::default()
    }
}

async fn perform(target: &Object, decided: &Decided, command: &str, how: Call<'_>) -> Result<Performed, String> {
    let env = Env::new();
    let input = Value::from(command);
    let opened = opened(target, how.tunnel);
    let ctx = CallCtx {
        env: &env,
        secrets: how.secrets,
        time_limit: how.time_limit,
        max_bytes: how.max_bytes,
        stop: how.stop,
        input: &input,
        opened: &opened,
    };
    RedisKind.perform(target, decided, ctx).await
}

async fn doctor(target: &Object, how: Call<'_>) -> Checkup {
    let env = Env::new();
    let opened = opened(target, how.tunnel);
    let ctx = CheckCtx {
        env: &env,
        secrets: how.secrets,
        time_limit: how.time_limit,
        stop: how.stop,
        opened: &opened,
        extra_ca_bundle: None,
    };
    RedisKind.doctor(ctx).await
}

fn decided(allow: &Value, command: &str) -> Decided {
    RedisKind.decide(&object(&json!({ "allow": allow })), &command.into(), &Env::new())
}

fn by_rule(rule: &str) -> Decided {
    Decision::Allowed {
        rule: rule.to_owned(),
        trace: None,
    }
    .into()
}

/// The decision that the core makes after a reviewer approved the call.
fn approved(command: &str) -> Decided {
    let mut decided = by_rule("review");
    decided.argv = Some(command.split(' ').map(str::to_owned).collect());
    decided.command = Some(command.to_owned());
    decided
}

fn refusal(result: Result<Performed, String>) -> String {
    result.expect_err("refused")
}

#[tokio::test]
async fn perform_sends_auth_select_and_the_command() {
    let server = server(simple).await;
    let secrets = secrets();
    let got = perform(
        &local(server.port, json!({})),
        &by_rule("GET *"),
        "get k",
        call(&secrets),
    )
    .await
    .unwrap();
    assert_eq!(
        (got.exit_code, got.stdout.as_str(), got.stderr.as_str()),
        (Some(0), "\"v\"\n", "")
    );
    let sent = [vec!["AUTH", PASSWORD], vec!["SELECT", "2"], vec!["GET", "k"]];
    assert_eq!(
        server.taken(),
        sent.map(|c| c.into_iter().map(str::to_owned).collect::<Vec<_>>())
    );
    assert_eq!(
        encode_command(&["GET", "k"]).unwrap(),
        b"*2\r\n$3\r\nGET\r\n$1\r\nk\r\n"
    );
}

#[tokio::test]
async fn a_call_through_a_tunnel_sends_what_a_direct_call_sends() {
    let server = server(simple).await;
    let secrets = secrets();
    let tunnel = way(Some(server.port));
    let how = Call {
        tunnel: Some(tunnel.clone()),
        ..call(&secrets)
    };
    let got = perform(&target(json!({})), &by_rule("GET *"), "GET k", how)
        .await
        .unwrap();
    assert_eq!(got.stdout, "\"v\"\n");
    assert_eq!(*tunnel.made.lock().unwrap(), 1);
    assert_eq!(server.taken().len(), 3);
}

#[tokio::test]
async fn a_failed_stream_is_a_clean_failure() {
    let secrets = secrets();
    let texts = [
        (false, "the server could not be reached\n"),
        (
            true,
            "the server could not be reached over TLS, or its certificate is not trusted for this host\n",
        ),
    ];
    for (tls, text) in texts {
        let how = Call {
            tunnel: Some(way(None)),
            ..call(&secrets)
        };
        let got = perform(&target(json!({ "tls": tls })), &by_rule("GET *"), "GET k", how)
            .await
            .unwrap();
        assert_eq!((got.exit_code, got.stdout.as_str()), (Some(1), ""));
        assert_eq!(got.stderr, text);
    }
    let check = doctor(
        &target(json!({})),
        Call {
            tunnel: Some(way(None)),
            ..call(&secrets)
        },
    )
    .await;
    assert!(!check.ok);
}

#[tokio::test]
async fn the_time_limit_and_the_stop_end_the_call() {
    let server = server(silent).await;
    let secrets = secrets();
    let target = local(server.port, json!({ "db": 0, "allow": ["BLPOP ..."] }));
    let allowed = decided(&json!(["BLPOP ..."]), "BLPOP q 0");
    assert!(allowed.is_allowed());
    let how = Call {
        time_limit: Duration::from_millis(300),
        ..call(&secrets)
    };
    let started = std::time::Instant::now();
    let got = perform(&target, &allowed, "BLPOP q 0", how).await.unwrap();
    assert_eq!((got.exit_code, got.timed_out, got.stdout.as_str()), (None, true, ""));
    assert!(started.elapsed() < Duration::from_secs(3), "{:?}", started.elapsed());
    assert_eq!(server.taken().pop().unwrap(), ["BLPOP", "q", "0"]);
    // The connection is closed, so the server frees the blocked client.
    for _ in 0..200 {
        if *server.closed.lock().unwrap() == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(*server.closed.lock().unwrap(), 1);

    let (stopper, stop) = watch::channel(true);
    let tunnel = way(Some(server.port));
    let how = Call {
        stop,
        tunnel: Some(tunnel.clone()),
        ..call(&secrets)
    };
    assert!(perform(&target, &allowed, "BLPOP q 0", how).await.unwrap().timed_out);
    assert_eq!(
        *tunnel.made.lock().unwrap(),
        0,
        "a stop before the connection makes no stream"
    );
    drop(stopper);
}

#[tokio::test]
async fn the_read_limit_ends_the_call() {
    fn big(_: &[String]) -> Option<String> {
        Some(format!("$5000\r\n{}\r\n", "x".repeat(5000)))
    }
    let server = server(big).await;
    let none = Env::new();
    let target = local(server.port, json!({ "passwordEnv": null, "db": 0 }));
    let how = Call {
        max_bytes: 200,
        ..call(&none)
    };
    let got = perform(&target, &by_rule("GET *"), "GET k", how).await.unwrap();
    assert_eq!((got.exit_code, got.truncated, got.own_stderr), (Some(1), true, true));
}

#[tokio::test]
async fn perform_checks_the_command_again_and_sends_nothing_refused() {
    let server = server(simple).await;
    let secrets = secrets();
    let at = |allow: Value| local(server.port, json!({ "allow": allow, "db": 0 }));
    let cases = [
        (vec!["FLUSHDB"], "flushdb"),
        (vec!["* ...", "FLUSHDB"], "FLUSHDB"),
        (vec!["SET k \"a\""], "SET k \"a\""),
        (vec!["regex(SELECT [0-9])"], "select 3"),
        (vec!["GET *"], "GET k"),
        (
            vec![r"regex(\S+ SET \S+ \S+|CONFIG SET \S+ \S+)"],
            "CONFIG SET maxmemory 1",
        ),
        (vec!["regex(.*|FLUSHDB)"], "FLUSHDB"),
        (
            vec![r"regex(XREAD COUNT 1 \S+ .*|XREAD \S+ \S+ BLOCK .*)"],
            "XREAD COUNT 1 BLOCK 0 STREAMS s $",
        ),
    ];
    for (allow, command) in cases {
        let allowed = decided(&json!(allow), command);
        assert!(allowed.is_allowed(), "{command}");
        let got = perform(&at(json!(allow)), &allowed, command, call(&secrets))
            .await
            .unwrap();
        assert_eq!(got.exit_code, Some(0), "{command}");
        assert_eq!(server.taken().pop(), allowed.argv, "{command}");
    }
    let closed = "FLUSHDB is not allowed here: it changes the whole server or all of its data, and no rule of this target names it";
    let flush = [
        (json!(["FLUSHDB"]), approved("FLUSHDB")),
        (json!("any"), by_rule("any")),
        (json!(["GET *"]), by_rule("FLUSHDB")),
        (json!(["* ...", "FLUSHDB"]), by_rule("* ...")),
        (json!(["FLUSHALL"]), by_rule("FLUSHALL")),
    ];
    for (allow, decision) in flush {
        assert_eq!(
            refusal(perform(&at(allow), &decision, "FLUSHDB", call(&secrets)).await),
            closed
        );
    }
    let others = [
        (
            json!(["* ..."]),
            by_rule("* ..."),
            "SET k \"a\"",
            "character \"\"\" is not allowed",
        ),
        (json!(["GET *"]), by_rule("GET *"), "DEL k", "not on the allowlist"),
        (json!(["SYNC"]), by_rule("SYNC"), "SYNC", "is never allowed"),
        (
            json!(["SET k *"]),
            by_rule("SET k *"),
            "SET k a\u{1}",
            "character U+0001 is not allowed",
        ),
        (json!(["GET *"]), by_rule("GET *"), "", "command is empty"),
    ];
    for (allow, decision, command, text) in others {
        let message = refusal(perform(&at(allow), &decision, command, call(&secrets)).await);
        assert!(message.contains(text), "{command}: {message}");
    }
    // A block rule stops a call whatever allowed it, a reviewer too.
    let blocked = local(server.port, json!({ "block": ["get secret"] }));
    let message = refusal(perform(&blocked, &approved("GET secret"), "GET secret", call(&secrets)).await);
    assert!(message.starts_with("blocked for this target"), "{message}");
    assert!(server.taken().is_empty(), "nothing refused reached the server");
}

/// The reviewer's approval and "any" are told from a rule by the decision, never by the text of a rule.
#[tokio::test]
async fn a_rule_named_review_or_any_is_checked_as_a_rule() {
    let server = server(simple).await;
    let secrets = secrets();
    let rules = json!(["review", "any", "GET *"]);
    let target = local(server.port, json!({ "allow": rules, "db": 0 }));
    perform(&target, &approved("DBSIZE"), "DBSIZE", call(&secrets))
        .await
        .unwrap();
    assert!(refusal(perform(&target, &approved("FLUSHDB"), "FLUSHDB", call(&secrets)).await).contains("server"));
    let any = local(server.port, json!({ "allow": "any", "db": 0 }));
    perform(&any, &by_rule("any"), "DBSIZE", call(&secrets)).await.unwrap();
    assert!(perform(&any, &by_rule("any"), "FLUSHDB", call(&secrets)).await.is_err());
    for word in ["review", "any"] {
        let decision = decided(&rules, word);
        assert!(decision.is_allowed());
        perform(&target, &decision, word, call(&secrets)).await.unwrap();
        let message = refusal(perform(&target, &decision, "DBSIZE", call(&secrets)).await);
        assert!(message.contains("not on the allowlist"), "{message}");
        assert!(perform(&target, &decision, "FLUSHDB", call(&secrets)).await.is_err());
    }
}

#[tokio::test]
async fn a_target_that_names_no_server_sends_nothing() {
    let secrets = secrets();
    for over in [
        json!({ "host": null }),
        json!({ "port": "1" }),
        json!({ "port": 70000 }),
        json!({ "db": "1" }),
    ] {
        let got = perform(&target(over.clone()), &by_rule("GET *"), "GET k", call(&secrets)).await;
        assert_eq!(got.expect_err("no server"), "the target names no server", "{over}");
        assert!(!doctor(&target(over), call(&secrets)).await.ok);
    }
    let broken = target(json!({ "block": [1] }));
    assert!(
        perform(&broken, &by_rule("GET *"), "GET k", call(&secrets))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn the_doctor_pings_with_or_without_a_tunnel() {
    let server = server(simple).await;
    let secrets = secrets();
    let tunnel = way(Some(server.port));
    let how = Call {
        tunnel: Some(tunnel.clone()),
        ..call(&secrets)
    };
    let check = doctor(&target(json!({ "db": 0 })), how).await;
    assert_eq!((check.ok, check.detail.as_str()), (true, "PONG"));
    assert_eq!(
        server.taken(),
        [vec!["AUTH", PASSWORD], vec!["PING"]].map(|c| { c.into_iter().map(str::to_owned).collect::<Vec<_>>() })
    );
    assert_eq!(*tunnel.made.lock().unwrap(), 1);
    assert!(doctor(&local(server.port, json!({ "db": 0 })), call(&secrets)).await.ok);
}

const URI_USER: &str = "u-5b2e-user";
const URI_PASSWORD: &str = "p4ss word-5b2e";
const URI_ENCODED: &str = "p4ss%20word-5b2e";

fn uri_target(port: u16) -> (Object, Env) {
    let target = target(json!({
        "uriEnv": "SHOP_CACHE_URI", "tlsNamed": false, "host": null, "port": null, "db": null, "passwordEnv": null,
    }));
    let uri = format!("redis://{URI_USER}:{URI_ENCODED}@127.0.0.1:{port}/3");
    let secrets = [("SHOP_CACHE_URI".to_owned(), uri)].into_iter().collect();
    (target, secrets)
}

#[tokio::test]
async fn perform_and_doctor_take_the_connection_from_the_string() {
    fn echo(words: &[String]) -> Option<String> {
        if words[0] == "PING" {
            return Some(format!(
                "-ERR {URI_PASSWORD} {URI_ENCODED} {URI_USER} redis://{URI_USER}:{URI_ENCODED}@h\r\n"
            ));
        }
        simple(words)
    }
    let server = server(echo).await;
    let (target, secrets) = uri_target(server.port);
    let got = perform(&target, &by_rule("GET *"), "GET k", call(&secrets))
        .await
        .unwrap();
    assert_eq!(got.stdout, "\"v\"\n");
    assert_eq!(
        server.taken(),
        [
            vec!["AUTH", URI_USER, URI_PASSWORD],
            vec!["SELECT", "3"],
            vec!["GET", "k"]
        ]
        .map(|c| { c.into_iter().map(str::to_owned).collect::<Vec<_>>() })
    );
    let check = doctor(&target, call(&secrets)).await;
    assert!(!check.ok);
    for piece in [URI_PASSWORD, URI_ENCODED, URI_USER] {
        assert!(!check.detail.contains(piece), "{piece} in {}", check.detail);
    }
    // A string that no longer makes a connection: a fixed error.
    let none = Env::new();
    let message = refusal(perform(&target, &by_rule("GET *"), "GET k", call(&none)).await);
    assert_eq!(
        message,
        "the secrets of this target no longer give a connection that ksproxy can use"
    );
    let check = doctor(&target, call(&none)).await;
    assert!(
        !check.ok && check.detail.starts_with("SHOP_CACHE_URI "),
        "{}",
        check.detail
    );
}

type Made = (Object, Vec<(String, String)>, Vec<String>);

fn made(over: Value, uri: &str, more: &[(&str, &str)]) -> Result<Made, String> {
    let mut target = uri_target(1).0;
    target.insert("userEnv".into(), Value::Null);
    target.extend(object(&over));
    let mut secrets: Env = more.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect();
    secrets.insert("SHOP_CACHE_URI".into(), uri.into());
    let host = |h: &str| check_host_name(Some(&h.into()), "").map(drop).map_err(|e| e.0);
    redis_connection(&target, &secrets, &host).map(|c| (c.target, c.values, c.notes))
}

#[test]
fn the_db_of_the_path_is_one_to_five_digits_within_the_range() {
    let db = |path: &str, over: Value| made(over, &format!("redis://:pw@redis1{path}"), &[]).map(|m| m.0["db"].clone());
    for (path, number) in [("", 0), ("/", 0), ("/00", 0), ("/15", 15), ("/65535", 65535)] {
        assert_eq!(db(path, json!({})), Ok(number.into()), "{path}");
    }
    let refused = Err("SHOP_CACHE_URI: db: must be an integer from 0 to 65535".to_owned());
    for path in ["/1e2", "/-1", "/99999", "/123456", "/1/2", "/x", "/%20", "/1.0"] {
        assert_eq!(db(path, json!({})), refused, "{path}");
    }
    assert_eq!(db("/7", json!({ "db": 2 })), Ok(2.into()));
    assert_eq!(db("/7", json!({ "db": 0 })), Ok(0.into()));
    assert_eq!(db("/1e2", json!({ "db": 2 })), refused);
}

#[test]
fn each_missing_part_of_a_string_and_the_parts_of_the_entry_that_win() {
    for uri in ["redis://u@redis1", "redis://u:@redis1"] {
        let error = made(json!({}), uri, &[]).unwrap_err();
        assert_eq!(
            error,
            "SHOP_CACHE_URI names a user without a password; add credentials.password to the target"
        );
    }
    let (target, values, _) = made(json!({}), "redis://:pw@redis1", &[]).unwrap();
    assert_eq!(
        (&target["userEnv"], &target["passwordEnv"]),
        (&Value::Null, &json!("SHOP_CACHE_URI"))
    );
    assert_eq!(values, [("SHOP_CACHE_URI".to_owned(), "pw".to_owned())]);
    for uri in ["redis://redis1", "redis://:@redis1", "redis://@redis1"] {
        let (target, values, notes) = made(json!({}), uri, &[]).unwrap();
        assert!(target["passwordEnv"].is_null() && values.is_empty(), "{uri}");
        assert_eq!(notes, ["SHOP_CACHE_URI holds no login"]);
    }
    let (target, values, _) = made(json!({ "passwordEnv": "P" }), "redis://u@redis1", &[("P", "entry")]).unwrap();
    assert_eq!(
        (&target["userEnv"], &target["passwordEnv"]),
        (&json!("SHOP_CACHE_URI user"), &json!("P"))
    );
    assert_eq!(values, [("SHOP_CACHE_URI user".to_owned(), "u".to_owned())]);
    assert!(
        made(json!({ "passwordEnv": "P" }), "redis://redis1", &[("P", "x")])
            .unwrap()
            .2
            .is_empty()
    );
    let both = json!({ "userEnv": "U", "passwordEnv": "P" });
    let (target, values, _) = made(both, "redis://a:b@redis1", &[("U", "u"), ("P", "p")]).unwrap();
    assert_eq!((&target["userEnv"], &target["passwordEnv"]), (&json!("U"), &json!("P")));
    assert!(values.is_empty());
    let asked = made(json!({}), "rediss://:pw@redis1", &[]).unwrap_err();
    assert_eq!(asked, format!("SHOP_CACHE_URI{TLS_ASKED}"));
    let unread = made(json!({}), "redis://:pw@redis1?ssl=maybe", &[]).unwrap_err();
    assert_eq!(
        unread,
        "SHOP_CACHE_URI sets a TLS option that ksproxy cannot read; name \"tls\" on the target"
    );
}

#[test]
fn options_that_are_not_used_give_a_note() {
    let (.., notes) = made(
        json!({}),
        "redis://:pw@redis1?connect_timeout=5&x-5b2e=1&protocol_version=3",
        &[],
    )
    .unwrap();
    assert_eq!(notes, ["SHOP_CACHE_URI: not used: connect_timeout and 2 more"]);
    let (.., notes) = made(json!({}), "redis://redis1?x=1", &[]).unwrap();
    assert_eq!(
        notes,
        ["SHOP_CACHE_URI: not used: 1 option", "SHOP_CACHE_URI holds no login"]
    );
}

#[test]
fn a_host_is_a_name_or_an_address() {
    for good in [
        "cache",
        "cache.example.com",
        "192.0.2.7",
        "2001:db8::5",
        "::1",
        "fe80::1%eth0",
        "::ffff:192.0.2.1",
    ] {
        assert!(check_host_name(Some(&good.into()), "x").is_ok(), "{good}");
    }
    for bad in [
        "",
        "-x",
        "a b",
        "u@h",
        "h_x",
        "fe80::1%",
        "::1%a b",
        ":",
        "::1::",
        "192.0.2.1:5",
        "[::1]",
    ] {
        assert!(check_host_name(Some(&bad.into()), "x").is_err(), "{bad}");
    }
    assert!(check_host_name(Some(&"a".repeat(254).into()), "x").is_err());
    assert!(check_host_name(Some(&"a".repeat(253).into()), "x").is_ok());
}

// test/kind-contract.js, for the kind redis.
#[test]
fn the_kind_keeps_the_contract() {
    let Names {
        key,
        flag,
        label,
        word,
        noun,
        count_noun,
    } = *RedisKind.names();
    assert_eq!((key, flag, label), ("redis", Some("redis"), "rds"));
    assert!([word, noun, count_noun].iter().all(|text| !text.is_empty()));
    let others = stand_ins::kinds();
    let listed = others.0.iter().find(|k| k.names().key == key).expect("in the list");
    let names = |k: &dyn Kind| {
        let n = k.names();
        (n.key, n.flag, n.label, n.word, n.noun, n.count_noun, k.tool().name)
    };
    assert_eq!(names(&RedisKind), names(listed.as_ref()));
    let Tool {
        name,
        name_key,
        detail_key,
        ref detail,
    } = *RedisKind.tool();
    assert!(matches!(detail, Detail::Text));
    let definition = RedisKind.definition();
    assert_eq!(definition["name"], name);
    for key in [name_key, detail_key] {
        assert!(definition["inputSchema"]["properties"][key].is_object(), "{key}");
    }
    assert!(RedisKind.listed() && RedisKind.brokered());
    assert!(RedisKind.tool_bullet().contains(name));
    assert!(!RedisKind.cut_hint().expect("a hint").contains('\n'));
    assert!(!RedisKind.back_message().is_empty());
    assert!(RedisKind.close_limit().is_none() && !RedisKind.has_word_places());
    assert_eq!(RedisKind.tunnel_way(), TunnelWay::Streams);
    for entry in RedisKind.sample() {
        assert!(!entry.contains_key("tunnel"));
        let mut seen_ports = BTreeSet::new();
        let mut ctx = ValidateCtx {
            reviewers: &Object::new(),
            seen_ports: &mut seen_ports,
        };
        let target = RedisKind
            .validate(&entry, "redis \"cache\"", &mut ctx)
            .expect("the sample");
        assert_eq!(target["kind"], key);
    }
}

// The texts of the kind object that no recorded call gives, as Node holds them (cases/redis-kind.json).
#[test]
fn the_texts_of_the_kind_are_those_of_node() {
    let node = js::parse(include_str!("cases/redis-kind.json")).expect("JSON");
    let ours = json!({
        "definition": RedisKind.definition(),
        "toolBullet": RedisKind.tool_bullet(),
        "sample": RedisKind.sample(),
        "backMessage": RedisKind.back_message(),
        "cutHint": RedisKind.cut_hint(),
        "down": RedisKind.down_message(&Object::new(), "", &Opened::default()),
    });
    assert_eq!(js::stringify(&ours), js::stringify(&node));
}

#[tokio::test]
async fn a_target_without_a_db_selects_none_and_one_without_a_host_has_no_tunnel_address() {
    let server = server(simple).await;
    let secrets = secrets();
    let mut without = local(server.port, json!({}));
    without.shift_remove("db");
    perform(&without, &by_rule("GET *"), "GET k", call(&secrets))
        .await
        .unwrap();
    assert_eq!(server.taken().len(), 2);
    for (over, text) in [
        (
            json!({ "host": null }),
            "Cannot read properties of null (reading 'includes')",
        ),
        (json!({ "host": 1 }), "target.host.includes is not a function"),
    ] {
        assert_eq!(RedisKind.tunnel_to(&target(over), &secrets), Err(text.to_owned()));
    }
    without.shift_remove("host");
    let missing = Err("Cannot read properties of undefined (reading 'includes')".to_owned());
    assert_eq!(RedisKind.tunnel_to(&without, &secrets), missing);
}

#[test]
fn a_bracket_that_names_no_group_stays_in_the_words_of_a_pattern() {
    for rule in ["regex((?<=get) x)", "regex((?<1>get))", "regex((?<get)"] {
        assert!(ksp_data::redis::words::regex_rule_word(rule).is_some(), "{rule}");
    }
    // A group whose name is no name is not a plain group, so it is not sure how a match of it begins.
    let case = ksp_data::redis::words::regex_rule_case;
    assert!(case("regex((?<ok>get))") && !case("regex((?<1>get))") && !case("regex((?<=get)x)"));
}

/// A stop that comes while the server is waited for ends the call, and soon.
#[tokio::test]
async fn a_later_stop_ends_a_call_that_waits() {
    let server = server(silent).await;
    let secrets = secrets();
    let target = local(server.port, json!({ "db": 0 }));
    let (stopper, stop) = watch::channel(false);
    let started = std::time::Instant::now();
    let how = Call {
        stop,
        time_limit: Duration::from_secs(60),
        ..call(&secrets)
    };
    let later = async {
        tokio::time::sleep(Duration::from_millis(200)).await;
        stopper.send(true).unwrap();
    };
    let allowed = by_rule("GET *");
    let (got, ()) = tokio::join!(perform(&target, &allowed, "GET k", how), later);
    assert!(got.unwrap().timed_out);
    assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
}

#[tokio::test]
async fn a_stop_that_comes_while_the_doctor_waits_ends_it() {
    let server = server(silent).await;
    let secrets = secrets();
    let target = local(server.port, json!({ "db": 0 }));
    let (stopper, stop) = watch::channel(false);
    let started = std::time::Instant::now();
    let how = Call {
        stop,
        time_limit: Duration::from_secs(60),
        ..call(&secrets)
    };
    let later = async {
        tokio::time::sleep(Duration::from_millis(200)).await;
        stopper.send(true).unwrap();
    };
    let (check, ()) = tokio::join!(doctor(&target, how), later);
    assert!(!check.ok);
    assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
}
