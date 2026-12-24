//! test/listen.test.js, "tools/list and tools/call through /p/shop/mcp reach shop's ssh and brokered targets,
//! /p/ops/mcp reaches only ops": the listener of the part wire with `handle_message` of the part agent behind it, and a
//! session of each project. A test kind that runs its program here stands for ssh, and a brokered one for vault.

#[allow(dead_code)]
#[path = "../../agent/tests/common/diff_kinds.rs"]
mod diff_kinds;

use ksp_agent::mcp::{How, OneProject, handle_message};
use ksp_agent::tools::{BrokerContext, OpenState, OpenTarget, Review, answer_call};
use ksp_base::broker::Answer;
use ksp_base::traits::{Boxed, Kinds, Opened, Stop};
use ksp_base::{Env, Object, exec, js, paths, session};
use ksp_wire::broker::{CallServer, CallServerOptions, GO_MARGIN, Link, REQUEST_TIMEOUT, start_call_server};
use ksp_wire::listen::{Address, Event, Limits, ListenOptions, Listener, Served};
use ksp_wire::token::new_token;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::os::unix::fs::OpenOptionsExt;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const NO_KEY: fn(&ksp_base::Env) -> Option<String> = |_| None;

struct Root(String);

impl Drop for Root {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

fn now_ms() -> i64 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    i64::try_from(since.expect("after 1970").as_millis()).expect("in range")
}

// The session of a project: its targets, the output of the test kind, and its inventory file.
fn project(env: &Env, targets: &Value) {
    let dir = paths::session_dir(env).expect("the folder");
    std::fs::create_dir_all(&dir).expect("the folder");
    std::fs::create_dir_all(paths::log_dir(env).expect("the folder")).expect("the folder");
    let written = json!({"version": 1, "pid": std::process::id(), "startedAt": "2026-12-22T10:00:00.000Z",
        "callGo": true, "targets": targets});
    session::write_session(&dir, &written).expect("the session");
    let project = env.get("KSPROXY_PROJECT").expect("a project");
    std::fs::write(format!("{dir}/out"), format!("ran {project}\n")).expect("the output");
    std::fs::write(format!("{dir}/err"), "").expect("the output");
    let mut inventory = Object::new();
    for target in targets.as_array().expect("targets") {
        let kind = target["kind"].as_str().expect("a kind");
        inventory.insert(kind.to_owned(), json!([target]));
    }
    let file = paths::inventory_path(env).expect("the file");
    std::fs::create_dir_all(js::path::dirname(&file)).expect("the folder");
    std::fs::write(file, js::stringify(&inventory.into())).expect("the inventory");
}

fn target(kind: &str, name: &str, description: &str) -> Value {
    json!({"kind": kind, "name": name, "description": description, "allow": "any", "state": "up"})
}

// The call server of the brokered target of a project, as `start` runs it.
fn call_server(kinds: &Arc<Kinds>, env: &Env, record: &Value) -> CallServer {
    let target = record.as_object().expect("a record").clone();
    let open = Arc::new(OpenTarget {
        target: target.clone(),
        secrets: Env::default(),
        opened: Arc::new(Opened {
            target,
            extras: json!({"result": {"exitCode": 0, "stdout": "vault read\n", "stderr": ""}})
                .as_object()
                .expect("extras")
                .clone(),
            ..Opened::default()
        }),
        running: None,
        cut: None,
    });
    let (kinds, env_of, record) = (kinds.clone(), env.clone(), json!({"targets": [record]}));
    std::fs::create_dir_all(paths::socket_dir(env).expect("the folder")).expect("the folder");
    start_call_server(CallServerOptions {
        socket: &paths::call_socket_path(env).expect("the socket"),
        handle: Arc::new(move |request: Value, stop: Stop| -> Boxed<'static, Answer> {
            let (kinds, env, record, open) = (kinds.clone(), env_of.clone(), record.clone(), open.clone());
            Box::pin(async move {
                let review: Box<Review> = Box::new(|_| panic!("no target is reviewed"));
                let ctx = BrokerContext {
                    kinds: &kinds,
                    session: &record,
                    env: &env,
                    signal: stop,
                    review: &*review,
                    stderr: &|_| {},
                    platform: paths::PLATFORM,
                    key_file: &NO_KEY,
                };
                answer_call(&request, |_| Some(OpenState::Open(open)), &ctx).await
            })
        }),
        request_timeout: REQUEST_TIMEOUT,
        go_margin: GO_MARGIN,
    })
    .expect("the call server")
}

// A project that the listener serves with everything of it.
fn served(env: &Env) -> Served {
    Served {
        env: Arc::new(env.clone()),
        only: None,
    }
}

// A request as an agent sends it; the status and the body of the answer.
async fn post(port: u16, path: &str, token: &str, message: Value) -> (u16, String) {
    let body = js::stringify(&message);
    let request = format!(
        "POST {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\n\
         Content-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    tokio::task::spawn_blocking(move || {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("the listener");
        stream.set_read_timeout(Some(Duration::from_secs(20))).expect("a limit");
        stream.write_all(request.as_bytes()).expect("sent");
        let mut answer = String::new();
        stream.read_to_string(&mut answer).ok();
        let status = answer.split(' ').nth(1).and_then(|word| word.parse().ok()).unwrap_or(0);
        let body = answer.split_once("\r\n\r\n").map_or("", |(_, body)| body);
        (status, body.to_owned())
    })
    .await
    .expect("the client")
}

#[tokio::test(flavor = "multi_thread")]
async fn each_path_reaches_the_targets_of_its_project() {
    let root = Root(format!("/tmp/ksn-{}", paths::random_hex(5).expect("random bytes")));
    let env: Env = [
        ("PATH", std::env::var("PATH").expect("PATH")),
        ("HOME", root.0.clone()),
        ("KSPROXY_STATE_DIR", format!("{}/st", root.0)),
        ("KSPROXY_CONFIG_DIR", format!("{}/cfg", root.0)),
    ]
    .into_iter()
    .map(|(key, value)| (key.to_owned(), value))
    .collect();
    let shop = paths::with_project(&env, Some("shop"));
    let ops = paths::with_project(&env, Some("ops"));
    let vault = target("fakeb", "v1", "shop vault");
    project(&shop, &json!([target("fake", "web1", "shop web box"), vault]));
    project(&ops, &json!([target("fake", "web1", "ops web box")]));

    let kinds = Arc::new(diff_kinds::diff_kinds());
    let server = call_server(&kinds, &shop, &vault);
    let events: Arc<Mutex<Vec<Event>>> = Arc::default();
    let seen = events.clone();
    let shared = kinds.clone();
    let token = new_token(&env, now_ms()).expect("a token");
    let listener = Listener::start(ListenOptions {
        addresses: vec![Address {
            host: "127.0.0.1".to_owned(),
            port: 0,
        }],
        tls: None,
        projects: HashMap::from([
            (Some("shop".to_owned()), served(&shop)),
            (Some("ops".to_owned()), served(&ops)),
        ]),
        counts: None,
        key_file: None,
        env: env.clone(),
        handle: Arc::new(move |handed| {
            let kinds = shared.clone();
            Box::pin(async move {
                let inventory_kinds = kinds.clone();
                let load = move |file: &str| {
                    let text = std::fs::read_to_string(file).expect("the inventory");
                    let targets = js::parse(&text).expect("JSON").as_object().expect("targets").clone();
                    Ok(((*inventory_kinds).clone(), targets))
                };
                let backend = OneProject {
                    kinds: &kinds,
                    link: &Link,
                    env: &handed.env,
                    load_inventory: &load,
                    stderr: &|_| {},
                    key_file: &NO_KEY,
                    only: handed.only,
                };
                let how = How::listener(handed.origin, handed.stop);
                handle_message(&handed.message, &backend, how, false).await
            })
        }),
        on_event: Arc::new(move |event| {
            seen.lock().expect("the lock").push(event);
            Ok(())
        }),
        now: Arc::new(now_ms),
        limits: Limits::default(),
    })
    .await
    .expect("the listener");
    let port: u16 = listener.bound()[0]
        .rsplit_once(':')
        .and_then(|(_, port)| port.parse().ok())
        .expect("a port");
    let token = token.as_str();
    let rpc = async |project: &str, method: &str, params: Value| {
        let message = json!({"jsonrpc": "2.0", "id": 9, "method": method, "params": params});
        let (status, body) = post(port, &format!("/p/{project}/mcp"), token, message).await;
        assert_eq!(status, 200, "{body}");
        js::parse(&body).expect("JSON")
    };
    let call = async |project: &str, name: &str, args: Value| {
        let answer = rpc(project, "tools/call", json!({"name": name, "arguments": args})).await;
        let text = answer["result"]["content"][0]["text"]
            .as_str()
            .expect("a text")
            .to_owned();
        (text, answer["result"]["isError"] == true)
    };

    let params = json!({"protocolVersion": "2025-06-18", "capabilities": {},
        "clientInfo": {"name": "test-agent", "version": "1.0"}});
    let init = rpc("shop", "initialize", params).await;
    let instructions = init["result"]["instructions"].as_str().expect("instructions");
    assert!(
        instructions.contains("\"ksproxy start --project shop\""),
        "{instructions}"
    );
    let tools = async |project: &str| -> Vec<String> {
        let answer = rpc(project, "tools/list", json!({})).await;
        let tools = answer["result"]["tools"].as_array().expect("tools");
        tools.iter().map(|tool| js::to_text(&tool["name"])).collect()
    };
    assert!(tools("shop").await.contains(&"fakeb_exec".to_owned()));
    assert!(!tools("ops").await.contains(&"fakeb_exec".to_owned()));

    let listed = async |project: &str| -> Vec<String> {
        let (text, _) = call(project, "list_targets", json!({})).await;
        let list = js::parse(&text).expect("JSON");
        let targets = list["targets"].as_array().expect("targets");
        targets
            .iter()
            .map(|t| {
                format!(
                    "{}:{}:{}",
                    js::to_text(&t["kind"]),
                    js::to_text(&t["name"]),
                    js::to_text(&t["description"])
                )
            })
            .collect()
    };
    assert_eq!(listed("shop").await, ["fake:web1:shop web box", "fakeb:v1:shop vault"]);
    assert_eq!(listed("ops").await, ["fake:web1:ops web box"]);
    let ssh = json!({"target": "web1", "command": "cat x"});
    let ran = |project: &str| (format!("exit code: 0\n--- stdout ---\nran {project}"), false);
    assert_eq!(call("shop", "fake_exec", ssh.clone()).await, ran("shop"));
    let read = json!({"target": "v1", "command": "read a"});
    assert_eq!(
        call("shop", "fakeb_exec", read.clone()).await,
        ("exit code: 0\n--- stdout ---\nvault read".to_owned(), false)
    );
    assert_eq!(call("ops", "fake_exec", ssh.clone()).await, ran("ops"));
    assert_eq!(
        call("ops", "fakeb_exec", read).await,
        ("unknown brokered target \"v1\". Open targets: none".to_owned(), true)
    );
    let ping = json!({"jsonrpc": "2.0", "id": 1, "method": "ping"});
    assert_eq!(post(port, "/p/nope/mcp", token, ping.clone()).await.0, 404);
    assert_eq!(post(port, "/mcp", token, ping).await.0, 404);

    // One entry for each call, in the log of its project, with where it came from.
    let audit = |env: &Env| -> Vec<(String, String, String)> {
        let text = std::fs::read_to_string(paths::audit_log_path(env).expect("the log")).expect("the log");
        assert!(!text.contains(token));
        text.lines()
            .map(|line| js::parse(line).expect("a line"))
            .filter(|entry| entry["event"] == "call" || entry["event"] == "list")
            .map(|entry| {
                assert_eq!(entry["from"], "127.0.0.1");
                assert_eq!(entry["client"], "test-agent 1.0");
                let word = |key: &str| entry[key].as_str().unwrap_or_default().to_owned();
                (word("event"), word("target"), word("command"))
            })
            .collect()
    };
    let entry = |event: &str, target: &str, command: &str| (event.to_owned(), target.to_owned(), command.to_owned());
    let list = entry("list", "", "");
    assert_eq!(
        audit(&shop),
        [
            list.clone(),
            entry("call", "web1", "cat x"),
            entry("call", "v1", "read a")
        ]
    );
    assert_eq!(
        audit(&ops),
        [list, entry("call", "web1", "cat x"), entry("call", "v1", "read a")]
    );
    let events = events
        .lock()
        .expect("the lock")
        .iter()
        .map(|event| format!("{event:?}"))
        .collect::<Vec<_>>();
    assert_eq!(events.len(), 1, "{events:?}");
    assert!(
        events[0].contains("test-agent 1.0") && events[0].contains("shop"),
        "{events:?}"
    );

    // The close of the listener ends a program that a call runs: it reads a pipe that nobody writes.
    let fifo = format!("{}/out", paths::session_dir(&shop).expect("the folder"));
    std::fs::remove_file(&fifo).expect("removed");
    let made = exec::command("mkfifo", &env).arg(&fifo).status().expect("mkfifo");
    assert!(made.success());
    // A writer that opens without waiting succeeds only while the program holds the pipe.
    let held = || {
        std::fs::OpenOptions::new()
            .write(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(&fifo)
    };
    let slow = json!({"name": "fake_exec", "arguments": {"target": "web1", "command": "slow", "timeout_seconds": 600}});
    let message = json!({"jsonrpc": "2.0", "id": 10, "method": "tools/call", "params": slow});
    let running = tokio::spawn({
        let token = token.to_owned();
        async move { post(port, "/p/shop/mcp", &token, message).await }
    });
    let until = Instant::now() + Duration::from_secs(10);
    let writer = loop {
        if let Ok(writer) = held() {
            break writer;
        }
        assert!(Instant::now() < until, "the program did not start");
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    let from = Instant::now();
    listener.close().await;
    assert!(from.elapsed() < Limits::default().close_wait, "{:?}", from.elapsed());
    drop(writer);
    assert!(held().is_err(), "the program is gone");
    let text = std::fs::read_to_string(paths::audit_log_path(&shop).expect("the log")).expect("the log");
    let slow: Vec<Value> = text
        .lines()
        .map(|line| js::parse(line).expect("a line"))
        .filter(|entry| entry["command"] == "slow" && entry["event"] == "call")
        .collect();
    assert_eq!(slow.len(), 1);
    assert_eq!(
        (
            &slow[0]["decision"],
            &slow[0]["timedOut"],
            &slow[0]["exitCode"],
            &slow[0]["from"]
        ),
        (&json!("allowed"), &json!(false), &Value::Null, &json!("127.0.0.1"))
    );
    running.await.expect("the client");
    assert!(
        !std::path::Path::new(&paths::listen_dir(&env).expect("the folder"))
            .join("listen.json")
            .exists()
    );
    server.close().await;
}

// test/listen-limits.test.js, "close ends the wait for a running brokered call at once": the call of the session goes
// on, the listener answers its client and waits for it no more.
#[tokio::test(flavor = "multi_thread")]
async fn the_close_ends_the_wait_for_a_running_brokered_call() {
    let root = Root(format!("/tmp/ksn-{}", paths::random_hex(5).expect("random bytes")));
    let env: Env = [
        ("PATH", std::env::var("PATH").expect("PATH")),
        ("HOME", root.0.clone()),
        ("KSPROXY_STATE_DIR", format!("{}/st", root.0)),
        ("KSPROXY_CONFIG_DIR", format!("{}/cfg", root.0)),
    ]
    .into_iter()
    .map(|(key, value)| (key.to_owned(), value))
    .collect();
    let shop = paths::with_project(&env, Some("shop"));
    project(&shop, &json!([target("fakeb", "v1", "shop vault")]));
    std::fs::create_dir_all(paths::socket_dir(&shop).expect("the folder")).expect("the folder");
    let running = Arc::new(tokio::sync::Notify::new());
    let runs = running.clone();
    let server = start_call_server(CallServerOptions {
        socket: &paths::call_socket_path(&shop).expect("the socket"),
        handle: Arc::new(move |_, _| -> Boxed<'static, Answer> {
            runs.notify_one();
            Box::pin(std::future::pending())
        }),
        request_timeout: REQUEST_TIMEOUT,
        go_margin: GO_MARGIN,
    })
    .expect("the call server");
    let kinds = Arc::new(diff_kinds::diff_kinds());
    let token = new_token(&env, now_ms()).expect("a token");
    let listener = Listener::start(ListenOptions {
        addresses: vec![Address {
            host: "127.0.0.1".to_owned(),
            port: 0,
        }],
        tls: None,
        projects: HashMap::from([(Some("shop".to_owned()), served(&shop))]),
        counts: None,
        key_file: None,
        env: env.clone(),
        handle: Arc::new(move |handed| {
            let kinds = kinds.clone();
            Box::pin(async move {
                let inventory_kinds = kinds.clone();
                let load = move |_: &str| Ok(((*inventory_kinds).clone(), Object::new()));
                let backend = OneProject {
                    kinds: &kinds,
                    link: &Link,
                    env: &handed.env,
                    load_inventory: &load,
                    stderr: &|_| {},
                    key_file: &NO_KEY,
                    only: handed.only,
                };
                let how = How::listener(handed.origin, handed.stop);
                handle_message(&handed.message, &backend, how, false).await
            })
        }),
        on_event: Arc::new(|_| Ok(())),
        now: Arc::new(now_ms),
        limits: Limits {
            close_wait: Duration::from_secs(60),
            ..Limits::default()
        },
    })
    .await
    .expect("the listener");
    let port: u16 = listener.bound()[0]
        .rsplit_once(':')
        .and_then(|(_, port)| port.parse().ok())
        .expect("a port");
    let params = json!({"name": "fakeb_exec", "arguments": {"target": "v1", "command": "read a"}});
    let message = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": params});
    let token = token.as_str().to_owned();
    let client = tokio::spawn(async move { post(port, "/p/shop/mcp", &token, message).await });
    tokio::time::timeout(Duration::from_secs(10), running.notified())
        .await
        .expect("the call runs");
    let from = Instant::now();
    listener.close().await;
    assert!(from.elapsed() < Duration::from_secs(10), "{:?}", from.elapsed());
    let (status, body) = client.await.expect("the client");
    assert_eq!(status, 200);
    assert!(
        body.contains("REFUSED (fakeb v1): the session did not answer"),
        "{body}"
    );
    server.close().await;
}
