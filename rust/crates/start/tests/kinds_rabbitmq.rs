//! The sessions of test/rabbitmq-kind.test.js and test/rabbitmq-vhost.test.js: `start` with rabbitmq targets in front of
//! a made-up management API on this machine.

#[path = "support/compare.rs"]
mod compare;
#[path = "support/fake.rs"]
mod fake;
#[path = "support/kinds.rs"]
mod kinds;
#[path = "support/session.rs"]
mod session;
mod support;

use std::sync::{Arc, Mutex};

use compare::{Call, Script, compare};
use kinds::{Provider, call, inventory, logged, ready, rows, session_files, stop};
use ksp_base::js;
use ksp_start::signals::Signal;
use ksp_start::start::StartOptions;
use serde_json::{Value, json};
use session::{World, run};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const USER: &str = "mq-user-S3CR3T-19de-unmistakable";
const PASSWORD: &str = "mq-pw-S3CR3T-4b60-unmistakable";
const VHOST_RULE: &str = "GET /api/queues/%2F/*";
const USER_VAR: &str = "MQ_TEST_USER";
const PASSWORD_VAR: &str = "MQ_TEST_PASSWORD";

/// A request the service got: method, url and `authorization`.
type Seen = Vec<(String, String, Option<String>)>;

// The management API: it answers each request with what it got, `/echo-headers` with its headers.
async fn service() -> (String, Arc<Mutex<Seen>>) {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.expect("a port");
    let url = format!("http://{}/prefix", listener.local_addr().expect("a port"));
    let seen: Arc<Mutex<Seen>> = Arc::default();
    let into = seen.clone();
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let into = into.clone();
            tokio::spawn(async move {
                let mut got = Vec::new();
                let (head, body) = loop {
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
                        break (head.to_owned(), body.to_owned());
                    }
                };
                let mut lines = head.split("\r\n");
                let mut first = lines.next().unwrap_or_default().split(' ');
                let (method, path) = (first.next().unwrap_or_default(), first.next().unwrap_or_default());
                let mut headers = serde_json::Map::new();
                for (name, value) in lines.filter_map(|line| line.split_once(": ")) {
                    headers.insert(name.to_ascii_lowercase(), value.into());
                }
                let authorization = headers.get("authorization").and_then(Value::as_str).map(str::to_owned);
                into.lock()
                    .expect("a lock")
                    .push((method.to_owned(), path.to_owned(), authorization));
                let reply = if path.split('?').next().unwrap_or_default().ends_with("/echo-headers") {
                    js::stringify(&Value::Object(headers))
                } else {
                    js::stringify(&json!({ "method": method, "url": path, "body": body }))
                };
                let head = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                    reply.len()
                );
                socket.write_all(format!("{head}{reply}").as_bytes()).await.ok();
            });
        }
    });
    (url, seen)
}

fn answered(method: &str, url: &str) -> (bool, String) {
    let body = js::stringify(&json!({ "method": method, "url": url, "body": "" }));
    let text = format!("exit code: 0\n--- stdout ---\nHTTP 200\ncontent-type: application/json\n\n{body}");
    (false, text)
}

// A world with a server `web1` and the rabbitmq targets.
fn mq_world(targets: &Value, provider: Option<&Provider>, user: &str, password: &str) -> World {
    let mut world = World::new(&json!({ "targets": {} }));
    let mut all = json!({ "targets": {
        "ssh": [{ "name": "web1", "host": "web1.example.com", "allow": ["uptime"] }],
        "rabbitmq": targets,
    } });
    if let Some(provider) = provider {
        all["reviewers"] = json!({ "r1": { "baseUrl": provider.base_url, "model": "m" } });
    }
    inventory(&world, &all);
    world.env.insert(USER_VAR.into(), user.into());
    world.env.insert(PASSWORD_VAR.into(), password.into());
    world
}

fn options(names: &[&str]) -> StartOptions {
    let mut options = StartOptions::default();
    options.named.kinds.insert("ssh".into(), vec!["web1".into()]);
    let names = names.iter().map(|name| (*name).to_owned()).collect();
    options.named.kinds.insert("rabbitmq".into(), names);
    options
}

fn request(target: &str, method: &str, path: &str, body: &Option<Value>) -> Value {
    let mut request = json!({ "target": target, "method": method, "path": path });
    if let Some(body) = body {
        request["body"] = body.clone();
    }
    request
}

type Refusal = (String, String, Option<Value>, &'static str);

fn refusals() -> Vec<Refusal> {
    let mut all: Vec<Refusal> = Vec::new();
    let mut add = |method: &str, path: &str, body: Option<Value>, short: &'static str| {
        all.push((method.to_owned(), path.to_owned(), body, short));
    };
    for path in ["/", "/overview", "/apix/overview", "/metrics"] {
        add("GET", path, None, "not an api path");
    }
    for area in [
        "users",
        "permissions",
        "topic-permissions",
        "user-limits",
        "vhost-limits",
        "parameters",
        "global-parameters",
        "policies",
        "operator-policies",
        "vhosts",
        "auth",
        "reset",
    ] {
        for method in ["PUT", "POST", "DELETE", "PATCH"] {
            add(method, &format!("/api/{area}/x"), None, "admin write refused");
        }
    }
    for path in ["/api/us%65rs/x", "/api/USERS/x", "/api/vhosts"] {
        add("PUT", path, None, "admin write refused");
    }
    for method in ["POST", "PUT", "DELETE", "PATCH", "HEAD"] {
        add(method, "/api/definitions", None, "definitions write refused");
    }
    add("POST", "/api/definitions/vh1", None, "definitions write refused");
    add(
        "POST",
        "/api/queues/vh1/q1/get",
        Some(json!({ "count": 1 })),
        "queue get refused",
    );
    add("GET", "/api/queues/vh1/q1/get", None, "queue get refused");
    add("GET", "/api/queues/vh1/q1/GET", None, "queue get refused");
    add("DELETE", "/api/queues/vh1/q1/contents", None, "queue purge refused");
    add("DELETE", "/api/queues/vh1/q1/CONTENTS", None, "queue purge refused");
    add(
        "POST",
        "/api/exchanges/vh1/ex1/publish",
        Some(json!({ "payload": "x" })),
        "publish refused",
    );
    add("GET", "/api/exchanges/vh1/ex1/publish", None, "publish refused");
    all
}

fn vhost_refusals() -> Vec<Refusal> {
    let one = |method: &str, path: &str, body: Option<Value>, short| (method.to_owned(), path.to_owned(), body, short);
    let payload = || Some(json!({ "payload": "x" }));
    let get = json!({ "count": 1, "ackmode": "ack_requeue_true", "encoding": "auto" });
    vec![
        one("POST", "/api/queues/%2F/q/get", Some(get), "queue get refused"),
        one(
            "POST",
            "/api/queues/%2f/q/get",
            Some(json!({ "count": 1 })),
            "queue get refused",
        ),
        one("GET", "/api/queues/%2F/q/get", None, "queue get refused"),
        one("DELETE", "/api/queues/%2F/q/contents", None, "queue purge refused"),
        one("DELETE", "/api/queues/%2f/q/CONTENTS", None, "queue purge refused"),
        one("POST", "/api/exchanges/%2F/x/publish", payload(), "publish refused"),
        one(
            "POST",
            "/api/exchanges/%2F/amq.default/publish",
            payload(),
            "publish refused",
        ),
        one(
            "PUT",
            "/api/users/x",
            Some(json!({ "password": "x" })),
            "admin write refused",
        ),
        one("DELETE", "/api/vhosts/%2F", None, "admin write refused"),
        one(
            "PUT",
            "/api/permissions/%2F/guest",
            Some(json!({ "configure": ".*" })),
            "admin write refused",
        ),
        one(
            "PUT",
            "/api/policies/%2F/p",
            Some(json!({ "pattern": ".*" })),
            "admin write refused",
        ),
        one(
            "POST",
            "/api/definitions/%2F",
            Some(json!({ "queues": [] })),
            "definitions write refused",
        ),
        one("GET", "/%2F", None, "not an api path"),
        one("GET", "/%2F/api/overview", None, "not an api path"),
        one("GET", "/%2f/api", None, "not an api path"),
    ]
}

fn calls_of(world: &World) -> Vec<Value> {
    let entries = world.log().into_iter();
    entries
        .filter(|entry| entry["event"] == "call" && entry["tool"] == "rabbitmq_request")
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_keeps_every_fixed_refusal_from_the_service_and_shows_no_secret() {
    let (url, seen) = service().await;
    let provider = Provider::start().await;
    let examples = [
        "GET /api/overview",
        "GET /api/queues/...",
        "GET /api/exchanges/...",
        "GET /api/nodes",
        "GET /api/echo-headers",
    ];
    let targets = json!([
        { "name": "mq1", "url": url, "userEnv": USER_VAR, "passwordEnv": PASSWORD_VAR, "description": "basic",
          "allow": examples },
        { "name": "mq2", "url": format!("{url}/"), "allow": ["* /...", "* /... +body", "regex(.*)", "GET /api/echo-headers"] },
        { "name": "mq3", "url": url, "allow": ["GET /api/overview"], "review": { "reviewer": "r1", "policy": "read only" } },
    ]);
    let world = mq_world(&targets, Some(&provider), USER, PASSWORD);
    let env = world.env.clone();
    let running = run(&env, options(&["mq1", "mq2", "mq3"]), |_| {});
    ready(&running).await;
    let opening = logged(&world, "target_opening");
    let basic = format!("mq1 {url}/, basic auth from {USER_VAR} and {PASSWORD_VAR}");
    assert!(opening.contains(&basic), "{opening:?}");
    let lines = rows(&running.err.text());
    for wanted in ["mq UP mq1 basic 5 rules", "mq UP mq2 4 rules"] {
        assert!(lines.iter().any(|line| line == wanted), "{wanted}: {lines:?}");
    }
    let mut agent = env.clone();
    agent.remove(USER_VAR);
    agent.remove(PASSWORD_VAR);
    let replies = Mutex::new(Vec::new());
    let ask = |input: Value| {
        let (agent, replies) = (&agent, &replies);
        async move {
            let got = call(agent, "rabbitmq_request", input).await;
            replies.lock().expect("a lock").push(got.1.clone());
            got
        }
    };
    let count = || seen.lock().expect("a lock").len();
    let last = || seen.lock().expect("a lock").last().cloned().expect("a request");
    // base64 of `user:password`, and of each.
    let wire = "bXEtdXNlci1TM0NSM1QtMTlkZS11bm1pc3Rha2FibGU6bXEtcHctUzNDUjNULTRiNjAtdW5taXN0YWthYmxl";

    let mut first = request("mq1", "GET", "/api/overview", &None);
    first["query"] = json!({ "columns": "QUERY-VALUE-8" });
    assert_eq!(
        ask(first).await,
        answered("GET", "/prefix/api/overview?columns=QUERY-VALUE-8")
    );
    assert_eq!(last().2, Some(format!("Basic {wire}")));
    for path in ["/api/queues", "/api/queues/vh1/q1", "/api/exchanges/vh1", "/api/nodes"] {
        let (is_error, text) = ask(request("mq1", "GET", path, &None)).await;
        assert!(!is_error, "{path}: {text}");
    }
    assert_eq!(count(), 5);
    let refused = refusals();
    for (method, path, body, _) in &refused {
        let (is_error, text) = ask(request("mq2", method, path, body)).await;
        assert!(
            is_error && text.starts_with("REFUSED (rabbitmq mq2): "),
            "{method} {path}: {text}"
        );
    }
    assert_eq!(count(), 5, "no refused request reached the service");
    let echoed = ask(request("mq1", "GET", "/api/echo-headers", &None)).await;
    assert!(!echoed.0 && echoed.1.contains("[hidden]"), "{}", echoed.1);
    assert!(!ask(request("mq2", "GET", "/api/echo-headers", &None)).await.0);
    assert_eq!(last().2, None);

    let before = count();
    let purge = ask(request("mq3", "DELETE", "/api/queues/vh1/q1/contents", &None))
        .await
        .1;
    assert_eq!(
        purge,
        "REFUSED (rabbitmq mq3): purging a queue is not allowed here: no rule of this target matches this request and \
         names it"
    );
    let taken = request("mq3", "POST", "/api/queues/vh1/q1/get", &Some(json!({ "count": 1 })));
    assert!(ask(taken).await.0);
    assert_eq!(
        (provider.count(), count()),
        (0, before),
        "a reviewer cannot get past a fixed refusal"
    );
    let (is_error, reviewed) = ask(request("mq3", "GET", "/api/nodes", &None)).await;
    assert!(!is_error, "{reviewed}");
    assert_eq!((provider.count(), count()), (1, before + 1));
    let session = world.session().expect("a session");
    let auth: Vec<(Value, Value)> = session["targets"]
        .as_array()
        .expect("targets")
        .iter()
        .filter(|t| t["kind"] == "rabbitmq")
        .map(|t| (t["name"].clone(), t["auth"].clone()))
        .collect();
    assert_eq!(
        auth,
        [
            (
                json!("mq1"),
                json!({ "basicUserEnv": USER_VAR, "basicPasswordEnv": PASSWORD_VAR })
            ),
            (json!("mq2"), Value::Null),
            (json!("mq3"), Value::Null),
        ]
    );
    let (out, err) = (running.out.text(), running.err.text());
    let files = session_files(&world);
    stop(running).await;

    let calls = calls_of(&world);
    assert_eq!(calls.len(), 5 + refused.len() + 2 + 3);
    assert_eq!(
        calls[0]["request"],
        json!({ "method": "GET", "path": "/api/overview", "query": "columns=QUERY-VALUE-8", "body": false })
    );
    let denied: Vec<&Value> = calls.iter().filter(|e| e["decision"] == "refused").collect();
    let shorts: Vec<&str> = denied.iter().filter_map(|e| e["short"].as_str()).collect();
    let expected: Vec<&str> = refused.iter().map(|one| one.3).collect();
    assert_eq!(shorts[..refused.len()], expected);
    assert_eq!(calls.last().expect("a call")["ruleAt"], "review");
    assert!(
        calls
            .iter()
            .any(|e| e["decision"] == "allowed" && e["httpStatus"] == 200)
    );
    assert!(denied.iter().all(|e| e.get("httpStatus").is_none()));

    let mut everything = replies.lock().expect("a lock").clone();
    everything.extend([out, err, files]);
    everything.push(std::fs::read_to_string(world.state("logs/audit.log")).expect("the log"));
    for text in everything {
        for secret in [USER, PASSWORD, wire] {
            assert!(!text.contains(secret), "a secret in: {}", &text[..text.len().min(300)]);
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_user_name_with_a_colon_skips_the_target_at_open() {
    let (url, _) = service().await;
    let targets = json!([
        { "name": "bad", "url": url, "userEnv": USER_VAR, "passwordEnv": PASSWORD_VAR, "allow": ["GET /api/nodes"] },
        { "name": "far", "url": "http://mq.example.com:15672", "allow": ["GET /api/nodes"] },
    ]);
    let world = mq_world(&targets, None, "a:b", "x");
    let running = run(&world.env, options(&["bad", "far"]), |_| {});
    ready(&running).await;
    let lines = rows(&running.err.text());
    let skipped = format!("mq SKIPPED bad {USER_VAR} holds a character that is not allowed");
    assert!(lines.iter().any(|line| line.starts_with(&skipped)), "{lines:?}");
    // Plain http to another host opens without a word about it. Nothing is sent there: open does not call it.
    assert!(
        !lines
            .iter()
            .any(|line| line.starts_with("mq WARN far") && line.contains("http")),
        "{lines:?}"
    );
    assert!(lines.iter().any(|line| line == "mq UP far 1 rule"), "{lines:?}");
    assert!(logged(&world, "target_opening").contains(&"far http://mq.example.com:15672/, no auth".to_owned()));
    stop(running).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_reads_the_default_virtual_host_and_the_reviewer_sees_it() {
    let (url, seen) = service().await;
    let provider = Provider::start().await;
    let targets = json!([
        { "name": "mq1", "url": url, "allow": [VHOST_RULE] },
        { "name": "mq2", "url": url, "allow": ["* /...", "* /... +body", "regex(.*)"] },
        { "name": "mq3", "url": url, "allow": ["GET /api/overview"], "review": { "reviewer": "r1", "policy": "read only" } },
    ]);
    let world = mq_world(&targets, Some(&provider), "u", "p");
    let env = world.env.clone();
    let running = run(&env, options(&["mq1", "mq2", "mq3"]), |_| {});
    ready(&running).await;
    let ask = async |input: Value| call(&env, "rabbitmq_request", input).await;
    let count = || seen.lock().expect("a lock").len();
    let got = ask(request("mq1", "GET", "/api/queues/%2F/orders", &None)).await;
    assert_eq!(got, answered("GET", "/prefix/api/queues/%2F/orders"));
    assert!(!ask(request("mq1", "GET", "/api/queues/%2f/orders", &None)).await.0);
    assert_eq!(seen.lock().expect("a lock")[1].1, "/prefix/api/queues/%2f/orders");
    let other = ask(request("mq1", "GET", "/api/queues/vh1/orders", &None)).await.1;
    assert!(
        other.starts_with("REFUSED (rabbitmq mq1): not on the allowlist"),
        "{other}"
    );
    assert_eq!(count(), 2);
    let refused = vhost_refusals();
    for (method, path, body, _) in &refused {
        let (is_error, text) = ask(request("mq2", method, path, body)).await;
        assert!(
            is_error && text.starts_with("REFUSED (rabbitmq mq2): "),
            "{method} {path}: {text}"
        );
    }
    assert_eq!(count(), 2, "no refused request reached the service");
    assert!(!ask(request("mq3", "GET", "/api/exchanges/%2F", &None)).await.0);
    assert_eq!(provider.count(), 1);
    let question = provider.asked.lock().expect("a lock")[0].clone();
    let content = js::parse(question["messages"][1]["content"].as_str().expect("a text")).expect("JSON");
    assert_eq!(content["command"], json!(["GET", "/api", "/exchanges", "/%2F"]));
    assert_eq!(seen.lock().expect("a lock")[2].1, "/prefix/api/exchanges/%2F");
    let purge = ask(request("mq3", "DELETE", "/api/queues/%2F/q/contents", &None))
        .await
        .1;
    assert!(
        purge.starts_with("REFUSED (rabbitmq mq3): purging a queue is not allowed here"),
        "{purge}"
    );
    assert_eq!((provider.count(), count()), (1, 3));
    stop(running).await;
    let calls = calls_of(&world);
    assert_eq!(
        calls[0]["request"],
        json!({ "method": "GET", "path": "/api/queues/%2F/orders", "body": false })
    );
    assert_eq!(calls[0]["ruleAt"], "allow[0]");
    let shorts: Vec<&str> = calls
        .iter()
        .filter(|e| e["decision"] == "refused")
        .skip(1)
        .take(refused.len())
        .filter_map(|e| e["short"].as_str())
        .collect();
    let expected: Vec<&str> = refused.iter().map(|one| one.3).collect();
    assert_eq!(shorts, expected);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs Node: KSPROXY_NODE"]
async fn a_session_with_rabbitmq_targets_is_that_of_node() {
    let (url, _) = service().await;
    let side = || {
        let targets = json!([
            { "name": "mq1", "url": url, "userEnv": USER_VAR, "passwordEnv": PASSWORD_VAR,
              "allow": ["GET /api/overview", "GET /api/queues/..."] },
            { "name": "far", "url": "http://mq.example.com:15672", "allow": [] },
        ]);
        mq_world(&targets, None, USER, PASSWORD)
    };
    let (ours, theirs) = (side(), side());
    let call = |method: &str, path: &str| Call {
        kind: "rabbitmq",
        name: "mq1".to_owned(),
        input: json!({ "method": method, "path": path }),
    };
    let script = Script {
        format: None,
        calls: vec![
            call("GET", "/api/overview"),
            call("DELETE", "/api/queues/v/q/contents"),
            call("GET", "/api/nodes"),
        ],
        reconnects: ["mq1", "far"].map(str::to_owned).into(),
        stop: Signal::Interrupt,
    };
    compare(&ours, &theirs, &script).await;
}
