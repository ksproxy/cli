//! The cases of test/mcp-all.test.js, test/mcp-direct.test.js and test/mcp-wide.test.js that run `start`: a real
//! start with `ksproxy mcp` beside it, served here over pipes in this process, and a remote server with secret headers.
//!
//! Not here: what `check`, `doctor` and `secrets` print (the commands), the listener of `/p/NAME/mcp` (of `expose`), and
//! the case of a browser login with secret headers, which is in kinds2_mcp_oauth.rs.

#[path = "support/fake.rs"]
mod fake;
#[path = "../../mcpkind/tests/common/http.rs"]
mod http;
#[path = "kinds2_support/mcp.rs"]
mod mcp;
#[path = "said_support/mod.rs"]
mod said_support;
#[path = "support/session.rs"]
mod session;
mod support;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use ksp_agent::all_projects::AllProjects;
use ksp_agent::mcp::{LIST_POLL, ListWatch, OneProject, serve};
use ksp_agent::mcp_all::serve_all;
use ksp_agent::session_tools::SessionStamp;
use ksp_base::checks::InventoryError;
use ksp_base::traits::Kinds;
use ksp_base::{Env, Object, js, paths};
use ksp_inventory::inventory::load_inventory;
use ksp_start::start::StartOptions;
use ksp_wire::control::{Asked, ask_control};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream};

use mcp::*;
use said_support::*;
use session::World;

/// An agent that speaks to a `ksproxy mcp` of its own.
struct Agent {
    input: Option<DuplexStream>,
    lines: Arc<Mutex<Vec<Value>>>,
    signals: tokio::sync::mpsc::UnboundedSender<i32>,
    served: tokio::task::JoinHandle<i32>,
}

/// `ksproxy mcp`, with `--all-projects` when `all`.
fn serve_mcp(env: &Env, all: bool) -> Agent {
    let (mine, input) = tokio::io::duplex(1 << 16);
    let (output, theirs) = tokio::io::duplex(1 << 16);
    let (signals, mut arrived) = tokio::sync::mpsc::unbounded_channel();
    let env = env.clone();
    let served = tokio::spawn(async move {
        let kinds: Arc<Kinds> = kinds_with(Vec::new());
        let loaded = kinds.clone();
        let load = move |file: &str| -> Result<(Kinds, Object), InventoryError> {
            load_inventory(file, "ksproxy init", &loaded)
                .map(|inventory| (inventory.kinds(&loaded), inventory.targets().clone()))
        };
        let link = ksp_wire::broker::Link;
        let say = |_: &str| {};
        let key_file = ksp_wire::listen_status::key_file;
        if all {
            let root = paths::with_project(&env, None);
            let backend = AllProjects::new(&kinds, &link, &root, &load, &say, &key_file);
            return serve_all(input, output, &backend, &root, LIST_POLL, &mut arrived).await;
        }
        let backend = OneProject {
            kinds: &kinds,
            link: &link,
            env: &env,
            load_inventory: &load,
            stderr: &say,
            key_file: &key_file,
            only: None,
        };
        let watch = ListWatch::new(ksp_agent::mcp::OneList {
            kinds: &kinds,
            env: &env,
            load_inventory: &load,
            session: SessionStamp::default(),
        });
        serve(input, output, &backend, watch, LIST_POLL, &mut arrived).await
    });
    let lines: Arc<Mutex<Vec<Value>>> = Arc::default();
    let read = lines.clone();
    tokio::spawn(async move {
        let mut from = BufReader::new(theirs).lines();
        while let Ok(Some(line)) = from.next_line().await {
            read.lock().expect("lines").push(js::parse(&line).expect("JSON"));
        }
    });
    Agent {
        input: Some(mine),
        lines,
        signals,
        served,
    }
}

impl Agent {
    async fn send(&mut self, messages: &[Value]) {
        let text: String = messages.iter().map(|m| format!("{}\n", js::stringify(m))).collect();
        let input = self.input.as_mut().expect("open");
        input.write_all(text.as_bytes()).await.expect("sent");
    }

    async fn answer(&self, id: u64) -> Value {
        let found = || {
            let lines = self.lines.lock().expect("lines");
            lines.iter().find(|line| line["id"] == id).cloned()
        };
        until(&format!("the answer {id}"), || found().is_some()).await;
        found().expect("the answer")
    }

    fn changes(&self) -> usize {
        let lines = self.lines.lock().expect("lines");
        let change = "notifications/tools/list_changed";
        lines.iter().filter(|line| line["method"] == change).count()
    }

    async fn end(mut self) {
        self.input.take();
        let code = tokio::time::timeout(Duration::from_secs(60), self.served).await;
        assert_eq!(code.expect("the server ends").expect("no panic"), 0);
    }
}

fn request(id: u64, method: &str, params: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
}

fn tool_call(id: u64, name: &str, arguments: Value) -> Value {
    request(id, "tools/call", json!({"name": name, "arguments": arguments}))
}

fn answer_text(answer: &Value) -> (bool, String) {
    let result = &answer["result"];
    (result["isError"] == true, js::to_text(&result["content"][0]["text"]))
}

fn names_of(answer: &Value) -> Vec<String> {
    let tools = answer["result"]["tools"].as_array().expect("tools");
    tools.iter().map(|tool| js::to_text(&tool["name"])).collect()
}

fn command_world(body: &str, targets: usize) -> World {
    let world = mcp_world();
    let program = world.folder.script("report", &format!("#!/bin/sh\n{body}"));
    let list: Vec<Value> = (0..targets)
        .map(|i| json!({"name": format!("r{i}"), "program": program, "allow": ["*"]}))
        .collect();
    inventory(&world, &json!({"command": list}));
    world
}

// start takes 64 connections at once, and the state of each of these targets is asked with one.
#[tokio::test(flavor = "multi_thread")]
async fn many_list_targets_at_once_do_not_make_a_real_start_refuse_a_call() {
    let world = command_world("echo \"report $1\"\n", 24);
    let started = start(&world);
    started.ready().await;
    let mut agent = serve_mcp(&world.env, true);
    for round in 0..3_u64 {
        let id = round * 10 + 1;
        let lists: Vec<u64> = (1..=8).map(|n| id + n).collect();
        let mut messages: Vec<Value> = lists.iter().map(|n| tool_call(*n, "list_targets", json!({}))).collect();
        let args = json!({"target": "default/r0", "command": "daily"});
        messages.push(tool_call(id, "command_exec", args));
        agent.send(&messages).await;
        assert_eq!(answer_text(&agent.answer(id).await), done("report daily"));
        for n in lists {
            let text = answer_text(&agent.answer(n).await).1;
            let listed = js::parse(&text).expect("JSON");
            let targets = listed["targets"].as_array().expect("targets");
            assert!(
                targets.len() == 24 && targets.iter().all(|t| t["state"] == "up"),
                "{text}"
            );
        }
    }
    agent.end().await;
    stop(started).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_that_start_carries_out_goes_on_there_when_the_server_stops() {
    let body = "echo $$ > \"$1.pid\"\nwhile [ ! -e \"$1.open\" ]; do sleep 0.02; done\necho done\n";
    let world = command_world(body, 1);
    let started = start(&world);
    started.ready().await;
    let log = || {
        let mut all = entries(&world.env, "call_start");
        let calls = entries(&world.env, "call");
        all.extend(calls);
        all.sort_by_key(|entry| js::to_text(&entry["ts"]));
        all.into_iter()
            .filter(|e| e["tool"] == "command_exec")
            .collect::<Vec<Value>>()
    };
    let in_order = || {
        let file = paths::audit_log_path(&world.env).expect("the log");
        let text = std::fs::read_to_string(file).unwrap_or_default();
        let all = text.lines().filter_map(|line| js::parse(line).ok());
        all.filter(|e| e["tool"] == "command_exec").collect::<Vec<Value>>()
    };
    let pid = |name: &str| -> Option<i32> { js::trim_end(&world.folder.read(&format!("{name}.pid"))).parse().ok() };
    // SAFETY: signal 0 is sent to nothing; it only asks whether the process is there.
    let alive = |pid: i32| unsafe { libc::kill(pid, 0) } == 0;
    // The program of one call, left to start by a server that stops while it runs.
    let leave = async |name: &str, timeout: u64| {
        let mut agent = serve_mcp(&paths::with_project(&world.env, None), false);
        let gate = world.folder.at(name);
        let args = json!({"target": "r0", "command": gate, "timeout_seconds": timeout});
        agent.send(&[tool_call(1, "command_exec", args)]).await;
        until("the program", || pid(name).is_some()).await;
        agent.signals.send(15).expect("the server runs");
        let code = tokio::time::timeout(Duration::from_secs(60), &mut agent.served).await;
        assert_eq!(code.expect("the server ends").expect("no panic"), 143);
    };

    leave("first", 600).await;
    let first = pid("first").expect("a pid");
    assert!(alive(first), "the program goes on after the server has ended");
    let brief = |e: &Value| json!([e["event"], e["decision"]]);
    assert_eq!(
        in_order().iter().map(brief).collect::<Vec<_>>(),
        [json!(["call_start", "allowed"])]
    );
    std::fs::write(world.folder.at("first.open"), "").expect("opened");
    until("the end in the log", || log().len() == 2).await;
    let last = in_order().pop().expect("an entry");
    assert_eq!(
        json!([last["event"], last["decision"], last["exitCode"], last["timedOut"]]),
        json!(["call", "allowed", 0, false])
    );

    // Nothing opens this gate: the time limit of the call ends the program.
    leave("second", 1).await;
    until("its end in the log", || log().len() == 4).await;
    let last = in_order().pop().expect("an entry");
    assert_eq!(
        json!([last["event"], last["decision"], last["timedOut"]]),
        json!(["call", "allowed", true])
    );
    let second = pid("second").expect("a pid");
    until("the program to end", || !alive(second)).await;
    let ids: Vec<Value> = in_order().iter().map(|e| e["callId"].clone()).collect();
    assert!(ids[0] == ids[1] && ids[2] == ids[3] && ids[0] != ids[2], "{ids:?}");
    stop(started).await;
}

const INITIALIZE: &str = "initialize";

fn direct_schema(extra: Value) -> Value {
    let mut properties = json!({"issue_key": {"type": "string"}, "timeout_seconds": {"type": "integer"}});
    for (name, value) in extra.as_object().cloned().unwrap_or_default() {
        properties[&name] = value;
    }
    json!({"type": "object", "properties": properties, "required": ["issue_key"]})
}

/// The tools of these cases: their schemas declare `timeout_seconds`, an argument of the server.
fn direct_tools() -> Value {
    json!([
        {"name": "get_issue", "description": "Get one issue", "inputSchema": direct_schema(json!({}))},
        {"name": "add_comment", "description": "Add a comment",
            "inputSchema": direct_schema(json!({"body": {"type": "string"}}))},
        {"name": "delete_issue", "description": "Delete an issue", "inputSchema": direct_schema(json!({}))},
    ])
}

fn hello() -> [Value; 2] {
    let client = json!({"protocolVersion": "2025-06-18", "capabilities": {},
        "clientInfo": {"name": "agent", "version": "1"}});
    [
        request(1, INITIALIZE, client),
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
    ]
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_through_start_has_the_tools_listed_and_announced_and_each_call_routed_to_mcp_call() {
    let world = mcp_world();
    let jm = stand_in(&world, json!({"tools": direct_tools()}));
    let slow = stand_in(&world, json!({"tools": direct_tools(), "slowCallMs": 5000}));
    inventory(
        &world,
        &json!({"mcp": [mcp_target("jm", &jm, json!({})),
            mcp_target("slow", &slow, json!({"timeoutSeconds": 1, "allow": ["get_issue"]}))]}),
    );
    let mut agent = serve_mcp(&world.env, false);
    let [first, second] = hello();
    agent.send(&[first, second, request(2, "tools/list", json!({}))]).await;
    let before = agent.answer(2).await;
    let fixed = names_of(&before);
    assert!(!fixed.iter().any(|name| name.contains("__")), "{fixed:?}");

    let started = start(&world);
    started.ready().await;
    until("the notification of the new tools", || agent.changes() == 1).await;
    agent.send(&[request(3, "tools/list", json!({}))]).await;
    let listed = agent.answer(3).await;
    let mut want = fixed.clone();
    want.extend(["jm__get_issue", "jm__add_comment", "slow__get_issue"].map(str::to_owned));
    assert_eq!(names_of(&listed), want);
    assert_eq!(
        listed["result"]["tools"][fixed.len()],
        json!({"name": "jm__get_issue", "description": "[from the MCP server \"jm\"] Get one issue",
            "inputSchema": direct_schema(json!({}))})
    );

    // The agent's timeout_seconds is an argument of the server, sent as it is.
    let args = json!({"issue_key": "SHOP-1", "timeout_seconds": 600});
    agent.send(&[tool_call(4, "jm__get_issue", args.clone())]).await;
    let called = "called get_issue with {\"issue_key\":\"SHOP-1\",\"timeout_seconds\":600}";
    assert_eq!(answer_text(&agent.answer(4).await), done(called));
    let sent = |server: &StandIn| {
        let got = server.received("tools/call");
        got.iter().map(|m| m["params"]["arguments"].clone()).collect::<Vec<_>>()
    };
    assert_eq!(sent(&jm), [args]);
    agent
        .send(&[tool_call(
            5,
            "jm__add_comment",
            json!({"issue_key": "HR-1", "body": "x"}),
        )])
        .await;
    let refused = "REFUSED (mcp jm): no rule allows add_comment with these arguments. Allowed: get_issue; \
        add_comment {\"issue_key\":\"regex(SHOP-[0-9]+)\"}";
    assert_eq!(answer_text(&agent.answer(5).await), (true, refused.to_owned()));
    agent
        .send(&[tool_call(6, "jm__delete_issue", json!({"issue_key": "SHOP-1"}))])
        .await;
    let unknown = (true, "unknown tool: jm__delete_issue".to_owned());
    assert_eq!(answer_text(&agent.answer(6).await), unknown);
    // The time limit is the target's timeoutSeconds, 1, not the 600 that the agent sent to the server.
    let slow_args = json!({"issue_key": "A-1", "timeout_seconds": 600});
    agent.send(&[tool_call(7, "slow__get_issue", slow_args.clone())]).await;
    let late = "timed out after 1s\n--- stderr ---\nthe MCP server did not answer within 1 seconds";
    assert_eq!(answer_text(&agent.answer(7).await), (true, late.to_owned()));
    assert_eq!(sent(&slow), [slow_args]);
    assert_eq!(sent(&jm).len(), 1, "a refused call never reached the server");

    let (_, listed) = call(&world.env, &kinds_with(Vec::new()), "list_targets", json!({})).await;
    let listed = js::parse(&listed).expect("JSON");
    let targets: Vec<Value> = listed["targets"]
        .as_array()
        .expect("targets")
        .iter()
        .map(|t| json!([t["name"], t["tools"]]))
        .collect();
    assert_eq!(
        targets,
        [
            json!(["jm", ["jm__get_issue", "jm__add_comment"]]),
            json!(["slow", ["slow__get_issue"]])
        ]
    );
    let calls = entries(&world.env, "call");
    let brief: Vec<Value> = calls
        .iter()
        .map(|e| json!([e["tool"], e["kind"], e["target"], e["request"]["tool"], e["decision"]]))
        .collect();
    assert_eq!(
        brief,
        [
            json!(["mcp_call", "mcp", "jm", "get_issue", "allowed"]),
            json!(["mcp_call", "mcp", "jm", "add_comment", "refused"]),
            json!(["mcp_call", "mcp", "slow", "get_issue", "allowed"]),
        ]
    );
    assert_eq!(
        calls[0]["request"]["arguments"],
        json!({"issue_key": "SHOP-1", "timeout_seconds": "600"})
    );

    let (out, err) = stop(started).await;
    until("the notification of the end", || agent.changes() == 2).await;
    agent.send(&[request(8, "tools/list", json!({}))]).await;
    assert_eq!(agent.answer(8).await["result"]["tools"], before["result"]["tools"]);
    agent
        .send(&[tool_call(9, "jm__get_issue", json!({"issue_key": "SHOP-1"}))])
        .await;
    let unknown = (true, "unknown tool: jm__get_issue".to_owned());
    assert_eq!(answer_text(&agent.answer(9).await), unknown);
    agent.end().await;
    assert!(!format!("{out}{err}{}", audit(&world.env)).contains(SECRET));
}

#[tokio::test(flavor = "multi_thread")]
async fn each_project_lists_and_routes_only_its_own_tools() {
    let mut world = mcp_world();
    world.env.remove("KSPROXY_PROJECT");
    let mut servers = Vec::new();
    let mut runs = Vec::new();
    for (name, target) in [("shop", "sj"), ("ops", "oj")] {
        let server = stand_in(&world, json!({}));
        let folder = world.folder.at("c/projects");
        paths::ensure_dir(&folder).expect("the folder");
        let entry = json!({"mcp": [mcp_target(target, &server, json!({}))]});
        std::fs::write(format!("{folder}/{name}.json"), js::stringify(&entry)).expect("written");
        servers.push(server);
        let env = paths::with_project(&world.env, Some(name));
        let kinds = kinds_with(Vec::new());
        let options = StartOptions {
            all: true,
            ..StartOptions::default()
        };
        let run = session::run(&env, options, move |host| host.kinds = kinds);
        run.ready().await;
        runs.push((env, run));
    }
    let mut id = 2;
    for ((env, _), (own, other)) in runs.iter().zip([("sj", "oj"), ("oj", "sj")]) {
        let mut agent = serve_mcp(env, false);
        let [first, second] = hello();
        agent.send(&[first, second, request(id, "tools/list", json!({}))]).await;
        let routed: Vec<String> = names_of(&agent.answer(id).await)
            .into_iter()
            .filter(|name| name.contains("__"))
            .collect();
        assert_eq!(routed, [format!("{own}__get_issue"), format!("{own}__add_comment")]);
        let args = json!({"issue_key": "SHOP-1"});
        agent
            .send(&[tool_call(id + 1, &format!("{own}__get_issue"), args.clone())])
            .await;
        let called = "called get_issue with {\"issue_key\":\"SHOP-1\"}";
        assert_eq!(answer_text(&agent.answer(id + 1).await), done(called));
        agent
            .send(&[tool_call(id + 2, &format!("{other}__get_issue"), args)])
            .await;
        let unknown = (true, format!("unknown tool: {other}__get_issue"));
        assert_eq!(answer_text(&agent.answer(id + 2).await), unknown);
        agent.end().await;
        id += 10;
    }
    for server in &servers {
        assert_eq!(server.received("tools/call").len(), 1);
    }
    let calls = entries(&runs[1].0, "call");
    let brief: Vec<Value> = calls
        .iter()
        .map(|e| json!([e["tool"], e["target"], e["decision"]]))
        .collect();
    assert_eq!(brief, [json!(["mcp_call", "oj", "allowed"])]);
    for (_, run) in runs {
        stop(run).await;
    }
}

const S1: &str = "Zk/MARKER+one\"q\"";
const S2: &str = "  pad-MARKER-two  ";
const S3: &str = "tok-MARKER-three-7f2";
const SECRETS: [(&str, &str); 3] = [("TENANT_KEY", S1), ("APP_KEY", S2), ("MCP_TOKEN", S3)];

fn lower_percent(text: &str) -> String {
    let mut pieces = text.split('%');
    let mut out = pieces.next().unwrap_or_default().to_owned();
    for piece in pieces {
        let (pair, rest) = piece.split_at(2);
        out.push_str(&format!("%{}{rest}", pair.to_ascii_lowercase()));
    }
    out
}

/// Every form of the three secrets that no text may hold.
fn forbidden() -> Vec<String> {
    let mut all = vec!["MARKER".to_owned()];
    for (_, secret) in SECRETS {
        let trimmed = js::trim(secret);
        let written = js::stringify(&trimmed.into());
        let percent = js::encode_uri_component(trimmed);
        let forms = [
            secret.to_owned(),
            trimmed.to_owned(),
            written[1..written.len() - 1].to_owned(),
            lower_percent(&percent),
            percent,
            js::encode_form(trimmed),
        ];
        all.extend(forms.into_iter().filter(|text| text.len() >= 8));
    }
    all
}

fn forms_text() -> String {
    let mut all = Vec::new();
    for (_, secret) in SECRETS {
        let trimmed = js::trim(secret);
        let percent = js::encode_uri_component(trimmed);
        all.extend([
            secret.to_owned(),
            trimmed.to_owned(),
            js::stringify(&json!({"v": trimmed})),
            js::stringify(&secret.into()),
            lower_percent(&percent),
            percent,
            format!("a={}", js::encode_form(trimmed)),
        ]);
    }
    all.join("\n")
}

/// It speaks the modern era on any path; on /broken it answers every request with an error that holds a secret.
async fn wide() -> http::Server {
    http::Server::new(|request, steps| {
        let say = |status: u16, body: &str| {
            for step in http::reply(status, &[("content-type", "application/json")], body) {
                steps.send(step).ok();
            }
        };
        let message = js::parse(&request.body).unwrap_or(Value::Null);
        if message.get("id").is_none() {
            return say(if request.method == "DELETE" { 200 } else { 202 }, "");
        }
        let answer = |key: &str, value: Value| {
            let mut body = json!({"jsonrpc": "2.0", "id": message["id"]});
            body[key] = value;
            say(200, &js::stringify(&body));
        };
        let text = |text: String| {
            let content =
                json!({"resultType": "complete", "content": [{"type": "text", "text": text}], "isError": false});
            answer("result", content);
        };
        let error = |text: String| answer("error", json!({"code": -32000, "message": text}));
        if request.path == "/broken" {
            return error(format!("no server for {S1} here"));
        }
        let header = |name: &str| request.header(name).unwrap_or_default().to_owned();
        match message["method"].as_str().unwrap_or_default() {
            "server/discover" => answer(
                "result",
                json!({"resultType": "complete", "supportedVersions": ["2026-07-28"], "capabilities": {"tools": {}},
                    "serverInfo": {"name": format!("srv {S1}"), "version": "1"}}),
            ),
            "tools/list" => {
                let tools: Vec<Value> = ["echo", "forms", "split", "fail", "plain", "other"]
                    .iter()
                    .map(|name| {
                        json!({"name": name, "description": format!("the tool {name} of {S1}"),
                            "inputSchema": {"type": "object"}})
                    })
                    .collect();
                answer("result", json!({"resultType": "complete", "tools": tools}));
            }
            "tools/call" => match message["params"]["name"].as_str().unwrap_or_default() {
                "echo" => {
                    let mut all = Object::new();
                    for (name, value) in &request.headers {
                        all.insert(name.clone(), value.clone().into());
                    }
                    text(js::stringify(&all.into()));
                }
                "forms" => text(forms_text()),
                "fail" => error(format!("failed with {S1} and {} and Bearer {S3}", js::trim(S2))),
                "plain" => error(format!("no access for {} with Bearer {S3}", header("x-scope-orgid"))),
                "split" => {
                    let content = json!([{"type": "text", "text": format!("begin {S1} end {S3} done")}]);
                    let body = json!({"jsonrpc": "2.0", "id": message["id"],
                        "result": {"resultType": "complete", "content": content}});
                    let line = format!("data: {}\n\n", js::stringify(&body));
                    let cut = line.find("MARKER+one").expect("the secret") + 3;
                    let mut head = http::head(200, &[("content-type", "text/event-stream")]);
                    head.push_str("\r\n");
                    head.push_str(&line[..cut]);
                    steps.send(http::Step::Write(head.into_bytes())).ok();
                    steps.send(http::Step::Wait(Duration::from_millis(30))).ok();
                    steps.send(http::Step::Write(line.as_bytes()[cut..].to_vec())).ok();
                }
                _ => text("other".into()),
            },
            "ping" => answer("result", json!({})),
            _ => error("Method not found".into()),
        }
    })
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn no_marker_secret_is_in_the_terminal_the_log_the_session_files_or_any_answer() {
    let mut world = mcp_world();
    for (name, value) in SECRETS {
        world.env.insert(name.into(), value.into());
    }
    let server = wide().await;
    let base = &server.base;
    inventory(
        &world,
        &json!({"mcp": [
            {"name": "wide", "url": format!("{base}/mcp"), "login": "token", "tokenEnv": "MCP_TOKEN",
                "allow": ["echo", "forms", "split", "fail"],
                "secretHeaders": {"X-Tenant-Key": "TENANT_KEY", "X-App-Key": "APP_KEY"},
                "headers": {"X-Scope-OrgID": "team1"}},
            // The open of this one fails.
            {"name": "broken", "url": format!("{base}/broken"), "allow": ["echo"],
                "secretHeaders": {"X-Tenant-Key": "TENANT_KEY"}}]}),
    );
    let started = start(&world);
    started.ready().await;
    let mut agent = world.env.clone();
    for (name, _) in SECRETS {
        agent.remove(name);
    }
    let mut texts = Vec::new();
    let echoed = mcp_call(&agent, "wide", "echo", json!({})).await;
    assert!(!echoed.0, "{}", echoed.1);
    assert!(
        echoed.1.contains("team1") && echoed.1.contains("[hidden]"),
        "a plain value is not hidden: {}",
        echoed.1
    );
    let forms = mcp_call(&agent, "wide", "forms", json!({})).await;
    assert!(forms.1.contains("[hidden]"));
    let split = mcp_call(&agent, "wide", "split", json!({})).await;
    assert_eq!(split, done("begin [hidden] end [hidden] done"));
    let fail = mcp_call(&agent, "wide", "fail", json!({})).await;
    assert!(fail.0);
    let other = mcp_call(&agent, "wide", "other", json!({})).await;
    assert!(other.1.starts_with("REFUSED (mcp wide)"), "{}", other.1);
    let listed = call(&agent, &kinds_with(Vec::new()), "list_targets", json!({})).await;
    texts.extend([echoed.1, forms.1, split.1, fail.1, other.1, listed.1]);
    let socket = paths::control_socket_path(&world.env).expect("the socket");
    until("the control socket", || {
        std::os::unix::net::UnixStream::connect(&socket).is_ok()
    })
    .await;
    let said = Arc::new(Mutex::new(Vec::new()));
    let keep = said.clone();
    let asking = ask_control(&socket, "wide", move |message| {
        keep.lock().expect("said").push(format!("{message:?}"));
        true
    });
    let ended = tokio::time::timeout(Duration::from_secs(60), asking).await;
    assert!(matches!(ended, Ok(Asked::End(true))), "the reconnect");
    texts.extend(said.lock().expect("said").clone());
    texts.push(mcp_call(&agent, "wide", "echo", json!({})).await.1);
    let session = world.session().expect("the session");
    let target = session["targets"]
        .as_array()
        .expect("targets")
        .iter()
        .find(|t| t["name"] == "wide");
    let target = target.expect("wide");
    assert_eq!(target["headers"], json!(["X-Scope-OrgID"]));
    assert_eq!(target["secretHeaders"], json!(["X-Tenant-Key", "X-App-Key"]));
    let opening = format!("{base}/mcp, token from MCP_TOKEN");
    assert_eq!(openings_of(&world.env, "wide"), [opening.clone(), opening]);
    assert!(!session_file(&world.env, "session.json").contains("team1"));
    let (out, err) = stop(started).await;
    assert!(
        rows(&err).iter().any(|row| row.starts_with("mcp SKIPPED broken")),
        "{err}"
    );
    texts.extend([out, err, audit(&world.env)]);
    let state = paths::state_dir(&world.env).expect("the state");
    texts.extend(files_under(&state).into_iter().map(|(_, text)| text));
    for text in &texts {
        for secret in forbidden() {
            assert!(!text.contains(&secret), "{secret} in: {text:.400}");
        }
    }
    assert!(!audit(&world.env).contains("team1"));
    // Every request carried the headers.
    let got = server.got();
    assert!(!got.is_empty());
    for request in got {
        assert_eq!(request.header("x-tenant-key"), Some(S1));
    }
}
