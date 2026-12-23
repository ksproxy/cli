//! test/mcp-verbose-start.test.js: `start -v`, one line for each request that ksproxy makes to an MCP server of an open
//! mcp target, in the terminal of start only.
//!
//! Not here: the case of `activityText`, which is of the mcp kind, and that of `connectors`, which watches the call of
//! the engines through a table that Rust does not have.

#[path = "support/fake.rs"]
mod fake;
#[path = "../../mcpkind/tests/common/http.rs"]
mod http;
#[path = "kinds2_support/mcp.rs"]
mod mcp;
#[path = "../../mcpkind/tests/common/mcp.rs"]
mod mcp_http;
#[path = "said_support/mod.rs"]
mod said_support;
#[path = "support/session.rs"]
mod session;
mod support;
#[path = "support/term.rs"]
mod term;

use std::sync::Arc;
use std::time::Duration;

use ksp_base::traits::Kinds;
use ksp_base::{js, paths};
use ksp_start::start::StartOptions;
use ksp_wire::control::{Asked, ask_control};
use ksp_wire::log_format::{Format, parse_log_format};
use serde_json::{Value, json};

use mcp::*;
use mcp_http::{ERROR_BODY, McpHttp};
use said_support::*;
use session::{Running, World};
use term::{Shape, launch_many, project};

const GET: &str = "get_issue";
const CALL: &str = "tools/call get_issue";

fn one_tool() -> Value {
    json!([{"name": GET, "description": "Get one issue", "inputSchema": {"type": "object",
        "properties": {"issue_key": {"type": "string"}, "standIn": {"type": "object"}}}}])
}

fn remote(name: &str, server: &McpHttp) -> Value {
    json!({"name": name, "url": server.url, "login": "token", "tokenEnv": SECRET_VAR, "allow": [GET]})
}

fn local(world: &World, name: &str) -> Value {
    let server = stand_in(world, json!({"tools": one_tool()}));
    json!({"name": name, "command": server.command, "allow": [GET]})
}

// The mcp kind with a ping at every round of the health check.
fn pinging() -> Arc<Kinds> {
    let mut kinds = ksp_kinds::all();
    kinds.0.retain(|kind| kind.names().key != "mcp");
    let mut mcp = ksp_mcpkind::kind::McpKind::default();
    mcp.limits.ping_every = Duration::ZERO;
    kinds.0.push(Arc::new(mcp));
    Arc::new(kinds)
}

fn options(verbose: bool, format: Option<Format>) -> StartOptions {
    StartOptions {
        all: true,
        verbose,
        log_format: format,
        ..StartOptions::default()
    }
}

fn begin(world: &World, options: StartOptions) -> Running {
    let kinds = pinging();
    session::run(&world.env, options, move |host| {
        host.kinds = kinds;
        host.limits.follow = Duration::from_millis(50);
        host.limits.opening_ms = 600_000;
    })
}

/// Whether there is a line of a request of this target, step, status and outcome.
fn line(text: &str, name: &str, step: &str, status: &str, outcome: &str) -> bool {
    let start = format!("mcp {name} {step} {status} ");
    rows(text).iter().any(|row| {
        // With several projects a line after the table has a blank id column before its time.
        let at = row.find(&start);
        let rest = at.and_then(|at| row[at + start.len()..].split_once(" ms "));
        rest.is_some_and(|(ms, said)| ms.parse::<u64>().is_ok() && said == outcome)
    })
}

fn has_time(line: &str) -> bool {
    line.split(' ').any(|word| word == "ms")
}

#[tokio::test(flavor = "multi_thread")]
async fn a_line_for_each_request_to_a_remote_and_a_local_server_with_status_time_and_outcome() {
    let world = mcp_world();
    let server = McpHttp::new(json!({"tools": one_tool(), "era": "legacy"})).await;
    inventory(&world, &json!({"mcp": [remote("rem", &server), local(&world, "loc")]}));
    let started = begin(&world, options(true, None));
    started.ready().await;
    let env = &world.env;
    mcp_call(env, "rem", GET, json!({"issue_key": "A-1"})).await;
    mcp_call(
        env,
        "rem",
        GET,
        json!({"issue_key": "A-1", "standIn": {"echoAuth": true}}),
    )
    .await;
    mcp_call(env, "rem", GET, json!({"issue_key": "A-1", "standIn": {"status": 503}})).await;
    mcp_call(env, "loc", GET, json!({"issue_key": "A-1"})).await;
    until("a ping", || {
        line(&started.err.text(), "rem", "ping", "HTTP 200", "answered")
    })
    .await;
    let err = started.err.text();
    for (name, step, status, outcome) in [
        ("rem", "server/discover", "HTTP 400", "HTTP 400"),
        ("rem", "initialize", "HTTP 200", "answered"),
        ("rem", "tools/list", "HTTP 200", "1 tool"),
        ("rem", CALL, "HTTP 200", "answered"),
        ("rem", CALL, "HTTP 200", "JSON-RPC error -32001"),
        ("rem", CALL, "HTTP 503", "HTTP 503"),
        ("loc", "initialize", "-", "JSON-RPC error -32601"),
        ("loc", "server/discover", "-", "answered"),
        ("loc", "tools/list", "-", "1 tool"),
        ("loc", CALL, "-", "answered"),
    ] {
        assert!(
            line(&err, name, step, status, outcome),
            "{name} {step} {status} {outcome}:\n{err}"
        );
    }
    // An example of a line, as the default format prints it.
    let example = err.lines().any(|row| {
        row.contains("  mcp ") && row.contains("tools/call get_issue      HTTP 503 ") && row.ends_with(" ms  HTTP 503")
    });
    assert!(example, "{err}");
    let (_, err) = stop(started).await;
    assert!(line(&err, "rem", "DELETE", "HTTP 200", "answered"), "{err}");
    assert!(server.requests().iter().any(|request| request.method == "DELETE"));
}

#[tokio::test(flavor = "multi_thread")]
async fn of_a_modern_server_the_health_check_is_server_discover_and_a_404_is_a_down_row() {
    let world = mcp_world();
    let server = McpHttp::new(json!({"tools": one_tool()})).await;
    inventory(&world, &json!({"mcp": [remote("rem", &server)]}));
    let started = begin(&world, options(true, None));
    started.ready().await;
    server.set("status", json!(404));
    let down = "mcp rem DOWN the MCP server answered server/discover with HTTP 404";
    until("the DOWN row", || has_row(&started.err.text(), down)).await;
    let err = started.err.text();
    assert!(line(&err, "rem", "server/discover", "HTTP 404", "HTTP 404"), "{err}");
    assert!(!err.contains(" ping "), "{err}");
    server.set("status", Value::Null);
    let up = "mcp rem UP the MCP server answers again";
    until("the UP row", || has_row(&started.err.text(), up)).await;
    assert!(server.sent("ping").is_empty(), "ping is never sent");
    stop(started).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn start_without_v_prints_no_line_of_a_request() {
    let world = mcp_world();
    let server = McpHttp::new(json!({"tools": one_tool(), "era": "legacy"})).await;
    inventory(&world, &json!({"mcp": [remote("rem", &server), local(&world, "loc")]}));
    let started = begin(&world, options(false, None));
    started.ready().await;
    for name in ["rem", "loc"] {
        mcp_call(&world.env, name, GET, json!({"issue_key": "A-1"})).await;
    }
    until("the pings", || server.sent("ping").len() > 1).await;
    let (_, err) = stop(started).await;
    for word in [
        "server/discover",
        "tools/list",
        "tools/call",
        "initialize",
        "ping",
        "DELETE",
    ] {
        assert!(!err.contains(word), "{word}: {err}");
    }
    assert!(!err.lines().any(has_time), "{err}");
}

#[tokio::test(flavor = "multi_thread")]
async fn no_url_header_token_argument_answer_or_server_error_text_is_in_a_line_and_no_line_in_a_file() {
    let world = mcp_world();
    let server = McpHttp::new(json!({"tools": one_tool(), "era": "legacy"})).await;
    inventory(&world, &json!({"mcp": [remote("rem", &server), local(&world, "loc")]}));
    let started = begin(&world, options(true, None));
    started.ready().await;
    let env = &world.env;
    let mut results = Vec::new();
    for how in [json!({"echoAuth": true}), json!({"status": 503})] {
        let args = json!({"issue_key": "ISSUE-7731", "standIn": how});
        results.push(mcp_call(env, "rem", GET, args).await.1);
    }
    mcp_call(env, "loc", GET, json!({"issue_key": "ISSUE-7731"})).await;
    until("a ping", || {
        line(&started.err.text(), "rem", "ping", "HTTP 200", "answered")
    })
    .await;
    // The files of the session, read while it runs: no line of a request is in any of them.
    let texts = [
        audit(env),
        session_file(env, "session.json"),
        session_file(env, "mcp-tools.json"),
    ];
    let (_, err) = stop(started).await;
    let lines: Vec<&str> = err.lines().filter(|row| row.contains(" ms ")).collect();
    assert!(lines.len() > 10, "{err}");
    let host = server.base.trim_start_matches("http://");
    let forbidden = [
        SECRET,
        "Bearer",
        "authorization",
        server.url.as_str(),
        host,
        "/mcp",
        "ISSUE-7731",
        "credential",
        "refused",
        ERROR_BODY,
        "Content-Type",
        "mcp-session-id",
        "session-1",
        "Get one issue",
    ];
    for row in lines {
        for text in forbidden {
            assert!(!row.contains(text), "{text} in: {row}");
        }
    }
    assert!(results.iter().all(|text| !text.contains(" ms ")), "{results:?}");
    for text in texts {
        for word in ["server/discover", "JSON-RPC error", "answered"] {
            assert!(!text.contains(word), "{word}: {text}");
        }
        let words: Vec<&str> = text.split(' ').collect();
        let timed = words
            .windows(2)
            .any(|two| two[0].parse::<u64>().is_ok() && two[1] == "ms");
        assert!(!timed, "{text}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reconnect_prints_its_requests_in_the_terminal_of_start_like_the_others() {
    let world = mcp_world();
    let server = McpHttp::new(json!({"tools": one_tool(), "era": "legacy"})).await;
    inventory(&world, &json!({"mcp": [remote("rem", &server)]}));
    let kinds = kinds_with(Vec::new());
    let started = session::run(&world.env, options(true, None), move |host| host.kinds = kinds);
    started.ready().await;
    let socket = paths::control_socket_path(&world.env).expect("the socket");
    until("the control socket", || {
        std::os::unix::net::UnixStream::connect(&socket).is_ok()
    })
    .await;
    let listed = |err: &str| {
        let lists = rows(err);
        lists
            .iter()
            .filter(|row| row.starts_with("mcp rem tools/list HTTP 200 "))
            .count()
    };
    assert_eq!(listed(&started.err.text()), 1);
    let ended = tokio::time::timeout(Duration::from_secs(60), ask_control(&socket, "rem", |_| true)).await;
    assert!(matches!(ended, Ok(Asked::End(true))), "the reconnect");
    until("its requests", || listed(&started.err.text()) == 2).await;
    let err = started.err.text();
    assert!(line(&err, "rem", "DELETE", "HTTP 200", "answered"), "{err}");
    stop(started).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn with_several_projects_the_name_of_a_line_is_project_and_target() {
    let world = mcp_world();
    for name in ["shop", "ops"] {
        project(&world, name, &json!({"mcp": [local(&world, "loc")]}));
    }
    let kinds = pinging();
    let projects = [Some("shop"), Some("ops")];
    let started = launch_many(
        &world.env,
        &projects,
        false,
        options(true, None),
        Shape::default(),
        move |host, _| {
            host.kinds = kinds;
        },
    );
    started
        .until("both sessions", |term| {
            let out = term.out.text();
            out.contains("[shop] Leave this running") && out.contains("[ops] Leave this running")
        })
        .await;
    let env = paths::with_project(&world.env, Some("shop"));
    mcp_call(&env, "loc", GET, json!({"issue_key": "A-1"})).await;
    started
        .until("the line", |term| {
            line(&term.err.text(), "shop/loc", CALL, "-", "answered")
        })
        .await;
    let (code, _, err) = started.stop().await;
    assert_eq!(code, Ok(0), "{err}");
}

#[tokio::test(flavor = "multi_thread")]
async fn under_log_format_the_request_is_the_command_and_json_gives_an_object_of_the_line() {
    let world = mcp_world();
    inventory(&world, &json!({"mcp": [local(&world, "loc")]}));
    let env = &world.env;
    let args = || json!({"issue_key": "A-1"});
    let custom = parse_log_format("[{kind}] {name} :: {command}").expect("a format");
    let started = begin(&world, options(true, Some(custom)));
    started.ready().await;
    mcp_call(env, "loc", GET, args()).await;
    let shown = |err: &str, step: &str, outcome: &str| {
        err.lines().any(|row| {
            row.starts_with("[mcp ] loc ")
                && row.contains(&format!(" :: {step} "))
                && row.ends_with(&format!(" ms  {outcome}"))
        })
    };
    until("the line", || shown(&started.err.text(), CALL, "answered")).await;
    let err = started.err.text();
    assert!(shown(&err, "initialize", "JSON-RPC error -32601"), "{err}");
    stop(started).await;

    let started = begin(&world, options(true, Some(Format::Json)));
    started.ready().await;
    mcp_call(env, "loc", GET, args()).await;
    let said = |err: &str| {
        let all = err.lines().filter_map(|row| js::parse(row).ok());
        all.filter(|item| item["event"] == "said").collect::<Vec<Value>>()
    };
    let called = |item: &&Value| js::to_text(&item["message"]).starts_with(CALL);
    until("the object", || {
        said(&started.err.text()).iter().any(|item| called(&item))
    })
    .await;
    let all = said(&started.err.text());
    let item = all.iter().find(called).expect("the line of the call");
    let keys: Vec<&String> = item.as_object().expect("an object").keys().collect();
    assert_eq!(keys, ["project", "ts", "event", "kind", "target", "message"]);
    assert_eq!(json!([item["kind"], item["target"]]), json!(["mcp", "loc"]));
    let words = |item: &Value| {
        let message = js::to_text(&item["message"]);
        message
            .split(' ')
            .filter(|word| !word.is_empty())
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    let got = words(item);
    assert_eq!(
        [&got[0], &got[1], &got[2], &got[4], &got[5]],
        ["tools/call", GET, "-", "ms", "answered"]
    );
    let listed = all
        .iter()
        .map(words)
        .any(|w| w[0] == "tools/list" && w.ends_with(&["1".into(), "tool".into()]));
    assert!(listed, "{all:?}");
    stop(started).await;

    let started = begin(&world, options(false, Some(Format::Json)));
    started.ready().await;
    let (_, err) = stop(started).await;
    assert!(!err.contains("tools/list"), "{err}");
}
