//! The cases of test/mcp-http.test.js: the client engine over HTTP against the stand-in server on loopback.

mod common {
    pub mod http;
    pub mod mcp;
}

use common::mcp::*;
use ksp_base::http::NodeFetch;
use ksp_base::http::{Chunks, Fetch, FetchError, FetchRequest, Reply};
use ksp_base::traits::Boxed;
use ksp_base::traits::OwnerTerminal;
use ksp_mcpkind::client::{
    Again, CallOptions, Client, ConnectError, End, Headers, Health, HttpError, HttpOptions, OnUnauthorized, Outcome,
    Report, ReportKind, WaitOptions, connect_http,
};
use ksp_mcpkind::oauth_http::Challenge;
use ksp_secrets::cleared::Cleared;
use ksp_secrets::terminal::{Console, Keys, Terminal};
use serde_json::{Map, Value, json};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};
use tokio::sync::watch;

const MODERN: &str = "2026-07-28";
const VERSION_KEY: &str = "io.modelcontextprotocol/protocolVersion";
const SECRET: &str = "mcp-S3CR3T-http-4b1e-unmistakable";
const AUTH: &str = "Bearer mcp-S3CR3T-http-4b1e-unmistakable";
const ACCEPT: &str = "application/json, text/event-stream";
const CANCEL_REASON: &str = "ksproxy stopped waiting for the answer";

/// Waits for what `check` gives, up to a time that a slow machine stays far below.
async fn wait_for(what: &str, mut check: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !check() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn headers(pairs: &[(&str, &str)]) -> Headers {
    let pairs: Vec<(String, String)> = pairs.iter().map(|(n, v)| ((*n).to_owned(), (*v).to_owned())).collect();
    Arc::new(move || {
        let pairs = pairs.clone();
        Box::pin(async move { Ok(pairs) })
    })
}

fn auth() -> Headers {
    headers(&[("authorization", AUTH)])
}

fn options(url: &str) -> HttpOptions {
    HttpOptions {
        headers: auth(),
        limit: Duration::from_secs(20),
        ..HttpOptions::new(url.to_owned(), Arc::new(NodeFetch))
    }
}

async fn connected(given: HttpOptions) -> Client {
    connect_http(given).await.expect("a client")
}

async fn open_with(given: Value, change: impl FnOnce(&mut HttpOptions)) -> (McpHttp, Client) {
    let server = McpHttp::new(given).await;
    let mut with = options(&server.url);
    change(&mut with);
    let client = connected(with).await;
    (server, client)
}

async fn open(given: Value) -> (McpHttp, Client) {
    open_with(given, |_| {}).await
}

async fn refused(given: HttpOptions) -> ConnectError {
    match connect_http(given).await {
        Ok(_) => panic!("connected"),
        Err(error) => error,
    }
}

fn object(value: Value) -> Map<String, Value> {
    value.as_object().cloned().unwrap_or_default()
}

fn within(ms: u64) -> CallOptions {
    CallOptions {
        timeout: Some(Duration::from_millis(ms)),
        ..CallOptions::default()
    }
}

async fn call_as(client: &Client, tool: &str, args: Value) -> Outcome {
    client.call_tool(tool, &object(args), within(20000)).await
}

async fn call(client: &Client, args: Value) -> Outcome {
    call_as(client, "tool_1", args).await
}

fn content(outcome: Outcome) -> Value {
    match outcome {
        Outcome::Result {
            mut result, truncated, ..
        } => {
            assert!(!truncated);
            result["content"].take()
        }
        other => panic!("no result: {other:?}"),
    }
}

fn text_of(outcome: Outcome) -> String {
    content(outcome)[0]["text"].as_str().expect("a text").to_owned()
}

fn rpc(code: f64, message: &str) -> Outcome {
    Outcome::Rpc {
        code: Some(code),
        message: message.to_owned(),
    }
}

fn status(status: f64, retry_after: Option<f64>) -> Outcome {
    Outcome::Http(HttpError {
        status: Some(status),
        retry_after,
        challenge: None,
    })
}

fn not_json() -> Outcome {
    rpc(-32700.0, "the MCP server sent a line that is not JSON")
}

fn closed_by_us() -> End {
    End::default()
}

async fn list_error(client: &Client) -> String {
    match client.list_tools(WaitOptions::default()).await {
        Ok(_) => panic!("a list"),
        Err(error) => error.message,
    }
}

async fn health(client: &Client) -> &'static str {
    client.health(WaitOptions::default()).await.state
}

fn stop() -> (watch::Sender<bool>, ksp_base::traits::Stop) {
    watch::channel(false)
}

#[tokio::test]
async fn modern_json_finds_the_era_and_every_request_carries_the_token_the_version_and_mcp_method() {
    let (server, client) = open(json!({ "serverInfo": { "name": "shop-tools", "version": "2.0.0" } })).await;
    assert_eq!(client.era(), MODERN);
    assert_eq!((client.server_name(), client.server_version()), ("shop-tools", "2.0.0"));
    assert!(client.stderr_tail(10).is_empty());
    let listed = client.list_tools(WaitOptions::default()).await.expect("a list");
    let names: Vec<&str> = listed.tools.iter().filter_map(|tool| tool["name"].as_str()).collect();
    assert_eq!(names, ["tool_1", "tool_2", "tool_3"]);
    let called = client
        .call_tool("tool_2", &object(json!({ "key": "SHOP-1" })), within(20000))
        .await;
    let Outcome::Result { result, truncated, .. } = called else {
        panic!("no result")
    };
    assert!(!truncated);
    assert_eq!(
        result,
        json!({ "content": [{ "type": "text", "text": "called tool_2 with {\"key\":\"SHOP-1\"}" }], "isError": false, "resultType": "complete" })
    );
    assert_eq!(health(&client).await, "up");
    assert_eq!(client.close().await, closed_by_us());

    let methods = server.methods();
    assert_eq!(
        methods,
        ["server/discover", "tools/list", "tools/call", "server/discover"]
    );
    assert_eq!(server.requests().len(), 4, "no DELETE without a session");
    for (i, (headers, message)) in server.posts().into_iter().enumerate() {
        assert_eq!(headers["authorization"], AUTH);
        assert_eq!(headers["accept"], ACCEPT);
        assert_eq!(headers["content-type"], "application/json");
        assert_eq!(headers["mcp-protocol-version"], MODERN);
        assert_eq!(headers["mcp-method"], message["method"].as_str().unwrap());
        assert!(!headers.contains_key("mcp-session-id"));
        assert_eq!(
            headers.get("mcp-name").map(String::as_str),
            (i == 2).then_some("tool_2")
        );
        assert_eq!(message["params"]["_meta"][VERSION_KEY], MODERN);
        assert_eq!(message["id"], i + 1);
    }
    assert_eq!(
        server.posts()[0].1["params"]["_meta"],
        json!({
            VERSION_KEY: MODERN,
            "io.modelcontextprotocol/clientInfo": { "name": "ksproxy", "version": env!("CARGO_PKG_VERSION") },
            "io.modelcontextprotocol/clientCapabilities": {},
        })
    );
    assert!(server.requests().iter().all(|request| request.path == "/mcp"));
}

#[tokio::test]
async fn modern_sse_reads_among_lines_to_drop_every_page_and_ends_at_the_answer() {
    let (server, client) =
        open(json!({ "sse": true, "keepOpen": true, "notify": true, "tools": 5, "pageSize": 2 })).await;
    assert_eq!(client.era(), MODERN);
    let listed = client.list_tools(WaitOptions::default()).await.expect("a list");
    assert_eq!(listed.tools.len(), 5);
    assert_eq!(
        text_of(call(&client, json!({ "key": 1 })).await),
        "called tool_1 with {\"key\":1}"
    );
    let id = server.calls()[0].1["id"].clone();
    wait_for("the client to close the stream", || server.closed_early(&id)).await;
    assert!(server.cancels().is_empty());
}

#[tokio::test]
async fn legacy_each_answer_of_a_session_server_to_discover_leads_to_initialize() {
    for given in [
        json!({ "legacyAnswer": "400-session-required" }),
        json!({ "legacyAnswer": "404" }),
        json!({ "legacyAnswer": "405" }),
        json!({ "legacyAnswer": "method-not-found" }),
        json!({ "sessions": false }),
    ] {
        let mut with = given.clone();
        with["era"] = "legacy".into();
        let (server, client) = open(with).await;
        assert_eq!(client.era(), "2025-11-25", "{given}");
        assert_eq!(
            server.methods(),
            ["server/discover", "initialize", "notifications/initialized"],
            "{given}"
        );
        text_of(call(&client, json!({})).await);
    }
}

#[tokio::test]
async fn legacy_the_session_id_and_version_go_on_every_later_message_and_delete_ends_the_session() {
    for sse in [false, true] {
        let given = json!({
            "era": "legacy", "version": "2025-06-18", "sse": sse, "serverInfo": { "name": "jira", "version": "0.24.8" },
        });
        let (server, client) = open(given).await;
        assert_eq!(client.era(), "2025-06-18");
        assert_eq!((client.server_name(), client.server_version()), ("jira", "0.24.8"));
        assert_eq!(client.list_tools(WaitOptions::default()).await.unwrap().tools.len(), 3);
        assert_eq!(
            text_of(call(&client, json!({ "key": "a" })).await),
            "called tool_1 with {\"key\":\"a\"}"
        );
        assert_eq!(health(&client).await, "up");
        assert_eq!(client.close().await, closed_by_us());
        let requests = server.requests();
        let sent: Vec<String> = requests
            .iter()
            .map(|request| {
                let message = ksp_base::js::parse(&request.body).unwrap_or_default();
                message["method"].as_str().unwrap_or(&request.method).to_owned()
            })
            .collect();
        assert_eq!(
            sent,
            [
                "server/discover",
                "initialize",
                "notifications/initialized",
                "tools/list",
                "tools/call",
                "ping",
                "DELETE"
            ]
        );
        assert_eq!(requests[0].header("mcp-protocol-version"), Some(MODERN));
        assert_eq!(requests[0].header("mcp-method"), Some("server/discover"));
        assert_eq!(requests[1].header("mcp-protocol-version"), Some("2025-11-25"));
        assert_eq!(requests[1].header("mcp-session-id"), None);
        assert_eq!(
            server.posts()[1].1["params"],
            json!({ "protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": { "name": "ksproxy", "version": env!("CARGO_PKG_VERSION") } })
        );
        for request in &requests[1..] {
            assert_eq!(request.header("authorization"), Some(AUTH));
            assert_eq!(request.header("mcp-method"), None);
            assert_eq!(request.header("mcp-name"), None);
            assert!(ksp_base::js::parse(&request.body).unwrap_or_default()["params"]["_meta"].is_null());
        }
        for request in &requests[2..] {
            assert_eq!(request.header("mcp-session-id"), Some("session-1"));
            assert_eq!(request.header("mcp-protocol-version"), Some("2025-06-18"));
        }
        assert!(server.posts()[2].1.get("id").is_none());
    }
    let (server, client) = open(json!({ "era": "legacy", "deleteAnswer": 405 })).await;
    assert_eq!(client.close().await, closed_by_us());
    assert_eq!(server.requests().last().unwrap().method, "DELETE");
}

fn answer_to(server: &McpHttp, id: &str) -> Option<(std::collections::HashMap<String, String>, Value)> {
    server.posts().into_iter().find(|(_, message)| message["id"] == id)
}

#[tokio::test]
async fn a_request_from_the_server_inside_a_stream_is_answered_by_post() {
    let (server, client) = open(json!({ "sse": true, "pingClient": true })).await;
    assert_eq!(text_of(call(&client, json!({})).await), "called tool_1 with {}");
    wait_for("the answer to ping", || answer_to(&server, "ping-1").is_some()).await;
    let (headers, pong) = answer_to(&server, "ping-1").unwrap();
    assert_eq!(pong, json!({ "jsonrpc": "2.0", "id": "ping-1", "result": {} }));
    assert_eq!(headers["authorization"], AUTH);
    assert_eq!(headers["mcp-protocol-version"], MODERN);
    assert!(!headers.contains_key("mcp-method"));

    let (older, asked) = open(json!({ "era": "legacy", "sse": true, "askInput": "sampling/createMessage" })).await;
    assert_eq!(text_of(call(&asked, json!({})).await), "answered after asking");
    let (headers, refusal) = answer_to(&older, "ask-1").unwrap();
    assert_eq!(
        refusal["error"],
        json!({ "code": -32601, "message": "ksproxy does not support requests from an MCP server" })
    );
    assert_eq!(headers["mcp-session-id"], "session-1");
    assert_eq!(headers["authorization"], AUTH);
    assert!(older.cancels().is_empty());
}

#[tokio::test]
async fn a_session_that_expires_is_renewed_once_and_the_request_repeated_once() {
    let (server, client) = open(json!({ "era": "legacy", "expireAt": [1] })).await;
    assert_eq!(client.list_tools(WaitOptions::default()).await.unwrap().tools.len(), 3);
    assert_eq!(
        server.methods(),
        [
            "server/discover",
            "initialize",
            "notifications/initialized",
            "tools/list",
            "initialize",
            "notifications/initialized",
            "tools/list"
        ]
    );
    let lists = server.sent("tools/list");
    let sessions: Vec<&str> = lists
        .iter()
        .map(|(headers, _)| headers["mcp-session-id"].as_str())
        .collect();
    assert_eq!(sessions, ["session-1", "session-2"]);
    assert_eq!(
        [&lists[0].1["id"], &lists[1].1["id"]],
        [&json!(3), &json!(3)],
        "the same request is repeated"
    );
    client.close().await;
    assert_eq!(
        server.requests().last().unwrap().header("mcp-session-id"),
        Some("session-2")
    );

    let (twice, gone) = open(json!({ "era": "legacy", "expireAt": [1, 2, 3, 4] })).await;
    assert_eq!(
        call(&gone, json!({ "standIn": { "status": 503 } })).await,
        status(503.0, None)
    );
    assert_eq!(call(&gone, json!({})).await, status(404.0, None));
    assert_eq!(
        list_error(&gone).await,
        "the MCP server answered tools/list with HTTP 404"
    );
    assert_eq!(twice.sent("initialize").len(), 3);
}

#[tokio::test]
async fn one_reinitialize_at_a_time_and_a_late_404_only_repeats() {
    let (server, client) = open(json!({ "era": "legacy", "expireAt": [1], "slowRenewMs": 300 })).await;
    let (listed, called) = tokio::join!(client.list_tools(WaitOptions::default()), call(&client, json!({})));
    assert_eq!(listed.unwrap().tools.len(), 3);
    assert_eq!(text_of(called), "called tool_1 with {}");
    assert_eq!(server.sent("initialize").len(), 2);

    let (late, slow) = open(json!({ "era": "legacy", "expireAt": [1] })).await;
    let (first, second) = tokio::join!(
        call(&slow, json!({ "standIn": { "delayMs": 400 } })),
        call_as(&slow, "tool_2", json!({})),
    );
    assert_eq!(text_of(first), "called tool_1 with {\"standIn\":{\"delayMs\":400}}");
    assert_eq!(text_of(second), "called tool_2 with {}");
    assert_eq!(late.sent("initialize").len(), 2);
}

#[tokio::test]
async fn a_renewal_that_fails_leaves_the_404_and_the_next_request_renews_again() {
    let (server, client) = open(json!({ "era": "legacy", "expireAt": [1] })).await;
    server.set("initialize", "refuse".into());
    assert_eq!(call(&client, json!({})).await, status(404.0, None));
    server.set("initialize", Value::Null);
    assert_eq!(text_of(call(&client, json!({})).await), "called tool_1 with {}");
    assert_eq!(server.sent("initialize").len(), 3);
}

fn marked() -> Value {
    json!([
        { "name": "get_issue", "inputSchema": { "type": "object", "properties": {
            "region": { "type": "string", "x-mcp-header": "Region" },
            "count": { "type": "number", "x-mcp-header": "Count" },
            "flag": { "type": "boolean", "x-mcp-header": "Flag" },
            "key": { "type": "string" },
            "odd": { "type": "string", "x-mcp-header": "Bad Name" },
        } } },
        { "name": "outil_é", "inputSchema": { "type": "object" } },
        null,
        5,
        { "name": "no_schema" },
        { "name": "odd_schema", "inputSchema": 5 },
        { "name": "odd_properties", "inputSchema": { "properties": 5 } },
        { "name": "odd_marks", "inputSchema": { "properties": { "p": 5, "q": { "x-mcp-header": 5 }, "constructor": { "type": "string" } } } },
    ])
}

#[tokio::test]
async fn modern_mcp_name_and_an_mcp_param_header_for_each_marked_argument() {
    let (server, client) = open(json!({ "tools": marked() })).await;
    assert_eq!(client.list_tools(WaitOptions::default()).await.unwrap().tools.len(), 8);
    let long = "x".repeat(1000);
    for (tool, args) in [
        (
            "get_issue",
            json!({ "region": "eu-1", "count": 3, "flag": false, "key": "SHOP-1" }),
        ),
        ("get_issue", json!({ "key": "SHOP-2", "region": long, "flag": true })),
        ("get_issue", json!({ "key": "SHOP-3", "region": "" })),
        ("odd_marks", json!({ "p": "é", "constructor": "x" })),
        ("no_schema", json!({ "region": "é" })),
    ] {
        text_of(call_as(&client, tool, args).await);
    }
    let calls = server.calls();
    let first = &calls[0].0;
    assert_eq!(first["mcp-name"], "get_issue");
    assert_eq!(first["mcp-param-region"], "eu-1");
    assert_eq!(first["mcp-param-count"], "3");
    assert_eq!(first["mcp-param-flag"], "false");
    assert!(!calls[1].0.contains_key("mcp-param-count"));
    assert_eq!(calls.len(), 5);
}

#[tokio::test]
async fn modern_a_value_that_no_header_can_carry_fails_closed_and_nothing_is_sent() {
    let (server, client) = open(json!({ "tools": marked() })).await;
    client.list_tools(WaitOptions::default()).await.unwrap();
    for (tool, args, what) in [
        ("get_issue", json!({ "region": "é" }), "the argument region"),
        (
            "get_issue",
            json!({ "region": "x".repeat(1001) }),
            "the argument region",
        ),
        ("get_issue", json!({ "region": " lead" }), "the argument region"),
        ("get_issue", json!({ "region": "trail " }), "the argument region"),
        ("get_issue", json!({ "region": "a\nb" }), "the argument region"),
        ("get_issue", json!({ "region": "ab\n" }), "the argument region"),
        (
            "get_issue",
            json!({ "region": "ab\r\nx-evil: 1" }),
            "the argument region",
        ),
        ("get_issue", json!({ "count": { "n": 1 } }), "the argument count"),
        ("get_issue", json!({ "flag": null }), "the argument flag"),
        ("outil_é", json!({}), "the tool name"),
    ] {
        let text = format!(
            "ksproxy cannot send this call: the MCP server wants {what} in a header, and its value is not printable ASCII of at most 1000 characters without a space at either end"
        );
        assert_eq!(
            call_as(&client, tool, args.clone()).await,
            rpc(-32602.0, &text),
            "{args}"
        );
    }
    for (tool, args, what) in [
        ("get_issue", json!({ "key": "k", "odd": "x" }), "the argument odd"),
        ("odd_marks", json!({ "q": "x" }), "the argument q"),
    ] {
        let text = format!(
            "ksproxy cannot send this call: the MCP server wants {what} in a header, but the header name it gives is not 1 to 64 letters, digits, _ or -"
        );
        assert_eq!(call_as(&client, tool, args).await, rpc(-32602.0, &text));
    }
    assert!(server.calls().is_empty());

    let (older, legacy) = open(json!({ "era": "legacy", "tools": marked() })).await;
    legacy.list_tools(WaitOptions::default()).await.unwrap();
    text_of(call_as(&legacy, "get_issue", json!({ "region": "é" })).await);
    assert!(!older.calls()[0].0.contains_key("mcp-param-region"));
}

#[tokio::test]
async fn a_redirect_is_never_followed() {
    let (server, client) = open(json!({})).await;
    assert_eq!(
        call(&client, json!({ "standIn": { "status": 307 } })).await,
        status(307.0, None)
    );
    let redirecting = McpHttp::new(json!({ "redirect": true })).await;
    let error = refused(options(&redirecting.url)).await;
    assert_eq!(
        error.message,
        "the MCP server answered initialize with a redirect (HTTP 307), which is not followed"
    );
    for stand in [&server, &redirecting] {
        assert!(
            stand.requests().iter().all(|request| request.path == "/mcp"),
            "nothing reached /elsewhere"
        );
    }
}

#[tokio::test]
async fn an_http_error_gives_the_status_and_retry_after_in_seconds_never_its_body() {
    let (server, client) = open(json!({})).await;
    let status_of = async |stand_in: Value| call(&client, json!({ "standIn": stand_in })).await;
    assert_eq!(
        status_of(json!({ "status": 429, "retryAfter": "30" })).await,
        status(429.0, Some(30.0))
    );
    let later = status_of(json!({ "status": 503, "retryAfter": "Fri, 01 Jan 2100 00:00:00 GMT" })).await;
    let Outcome::Http(HttpError {
        retry_after: Some(seconds),
        ..
    }) = later
    else {
        panic!("no seconds")
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap();
    assert!(
        (4_102_444_800.0 - now.as_secs_f64() - seconds).abs() < 60.0,
        "{seconds}"
    );
    let before = status_of(json!({ "status": 503, "retryAfter": "Sun, 06 Nov 1994 08:49:37 GMT" })).await;
    assert_eq!(before, status(503.0, Some(0.0)));
    assert_eq!(
        status_of(json!({ "status": 500, "retryAfter": "soon" })).await,
        status(500.0, None)
    );
    assert_eq!(status_of(json!({ "status": 401 })).await, status(401.0, None));

    server.set("status", 500.into());
    assert_eq!(
        list_error(&client).await,
        "the MCP server answered tools/list with HTTP 500"
    );
    let refusing = McpHttp::new(json!({ "status": 429, "retryAfter": "30" })).await;
    let error = refused(options(&refusing.url)).await;
    assert_eq!(
        error.message,
        "the MCP server answered initialize with HTTP 429, retry after 30 seconds"
    );
}

#[tokio::test]
async fn an_answer_that_ends_without_the_answer_is_cut_off() {
    let (server, client) = open(json!({})).await;
    for stand_in in [
        json!({ "status": 202 }),
        json!({ "status": 204 }),
        json!({ "wrongId": true }),
        json!({ "sse": true, "closeEarly": true }),
        json!({ "sse": true, "destroyEarly": true }),
    ] {
        assert_eq!(
            call(&client, json!({ "standIn": stand_in })).await,
            Outcome::CutOff,
            "{stand_in}"
        );
    }
    assert!(server.cancels().is_empty());
    server.set("sse", true.into());
    server.set("closeEarly", true.into());
    assert_eq!(
        list_error(&client).await,
        "the answer of the MCP server to tools/list ended early"
    );

    let (older, legacy) = open(json!({ "era": "legacy" })).await;
    let cut = call(&legacy, json!({ "standIn": { "sse": true, "closeEarly": true } })).await;
    assert_eq!(cut, Outcome::CutOff);
    wait_for("the cancel", || !older.cancels().is_empty()).await;
    let (headers, cancel) = older.cancels().remove(0);
    assert_eq!(
        cancel,
        json!({ "jsonrpc": "2.0", "method": "notifications/cancelled",
            "params": { "requestId": older.calls()[0].1["id"], "reason": CANCEL_REASON } })
    );
    assert_eq!(headers["mcp-session-id"], "session-1");
    assert_eq!(headers["authorization"], AUTH);
}

#[tokio::test]
async fn an_answer_that_is_not_json() {
    let (server, client) = open(json!({})).await;
    assert_eq!(call(&client, json!({ "standIn": { "html": true } })).await, not_json());
    let streamed = call(&client, json!({ "standIn": { "sse": true, "callLine": "not-json" } })).await;
    assert_eq!(streamed, not_json());
    let id = server.calls()[1].1["id"].clone();
    wait_for("the stream to be closed", || server.closed_early(&id)).await;
    let html = McpHttp::new(json!({ "html": true })).await;
    let error = refused(options(&html.url)).await;
    assert_eq!(
        error.message,
        "the MCP server sent a line that is not JSON in answer to server/discover"
    );

    let (older, legacy) = open(json!({ "era": "legacy" })).await;
    let streamed = call(&legacy, json!({ "standIn": { "sse": true, "callLine": "not-json" } })).await;
    assert_eq!(streamed, not_json());
    wait_for("the cancel", || older.cancels().len() == 1).await;
}

#[tokio::test]
async fn the_limit_of_a_message_caps_a_body_a_line_and_the_data_of_one_event() {
    let limit = |with: &mut HttpOptions| with.max_message_bytes = 200_000;
    let (server, client) = open_with(json!({}), limit).await;
    for stand_in in [
        json!({ "callLine": "endless" }),
        json!({ "sse": true, "callLine": "endless" }),
        json!({ "sse": true, "bigEvent": 300_000 }),
    ] {
        assert_eq!(
            call(&client, json!({ "standIn": stand_in })).await,
            Outcome::TooLarge,
            "{stand_in}"
        );
    }
    for (_, call) in server.calls().into_iter().take(2) {
        wait_for("the answer to be closed", || server.closed_early(&call["id"])).await;
    }
    assert!(server.cancels().is_empty());
    text_of(call(&client, json!({ "standIn": { "sse": true, "bigEvent": 150_000 } })).await);

    let (_lists, listing) = open_with(json!({ "listAnswer": "endless", "sse": true }), limit).await;
    assert_eq!(
        list_error(&listing).await,
        "the answer of the MCP server to tools/list is larger than 200000 bytes"
    );

    let (older, legacy) = open_with(json!({ "era": "legacy" }), limit).await;
    let large = call(&legacy, json!({ "standIn": { "sse": true, "bigEvent": 300_000 } })).await;
    assert_eq!(large, Outcome::TooLarge);
    wait_for("the cancel", || older.cancels().len() == 1).await;
}

#[tokio::test]
async fn a_hostile_stream_never_holds_a_call_or_grows() {
    let (server, client) = open(json!({ "sse": true })).await;
    let flooded = call(&client, json!({ "standIn": { "flood": 20000 } })).await;
    assert_eq!(text_of(flooded), "called tool_1 with {\"standIn\":{\"flood\":20000}}");

    let (held, asked) = open(json!({ "sse": true, "hang": ["answers"] })).await;
    let answered = call(&asked, json!({ "standIn": { "requests": 40 } })).await;
    assert_eq!(text_of(answered), "called tool_1 with {\"standIn\":{\"requests\":40}}");
    let answers = || {
        let posts = held.posts().into_iter();
        posts
            .filter(|(_, message)| message["id"].as_str().is_some_and(|id| id.starts_with("flood-")))
            .count()
    };
    wait_for("the answers", || answers() >= 8).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(answers(), 8, "at most 8 answers to the server are on their way at once");
    asked.close().await;

    let started = Instant::now();
    let args = object(json!({ "standIn": { "trickleMs": 20 } }));
    assert_eq!(client.call_tool("tool_1", &args, within(300)).await, Outcome::TimedOut);
    assert!(started.elapsed() < Duration::from_secs(10));
    let id = server.calls().last().unwrap().1["id"].clone();
    wait_for("the stream to be closed", || server.closed_early(&id)).await;
    assert!(server.cancels().is_empty());
}

#[tokio::test]
async fn at_the_time_limit_a_modern_stream_is_closed_and_an_older_call_cancelled() {
    let (server, client) = open(json!({ "slowCallMs": 60000 })).await;
    assert_eq!(
        client.call_tool("tool_1", &Map::new(), within(200)).await,
        Outcome::TimedOut
    );
    let id = server.calls()[0].1["id"].clone();
    wait_for("the request to be closed", || server.closed_early(&id)).await;
    assert!(server.cancels().is_empty());

    for sse in [false, true] {
        let (older, legacy) = open(json!({ "era": "legacy", "slowCallMs": 60000, "sse": sse })).await;
        let (stopper, stopped) = stop();
        let with = CallOptions {
            stop: Some(stopped.clone()),
            ..within(60000)
        };
        let no_arguments = Map::new();
        let (pending, ()) = tokio::join!(client_call(&legacy, &no_arguments, with), async {
            wait_for("the call to arrive", || older.calls().len() == 1).await;
            stopper.send_replace(true);
        });
        assert_eq!(pending, Outcome::TimedOut);
        wait_for("the cancel", || !older.cancels().is_empty()).await;
        let (headers, cancel) = older.cancels().remove(0);
        assert_eq!(cancel["params"]["requestId"], older.calls()[0].1["id"]);
        assert_eq!(headers["mcp-session-id"], "session-1");
        let waits = WaitOptions {
            stop: Some(stopped.clone()),
            limit: None,
        };
        assert_eq!(legacy.health(waits).await.state, "down");
        let with = CallOptions {
            stop: Some(stopped),
            ..CallOptions::default()
        };
        assert_eq!(legacy.call_tool("tool_2", &Map::new(), with).await, Outcome::TimedOut);
        assert_eq!(older.calls().len(), 1);
        let waits = WaitOptions {
            stop: None,
            limit: Some(Duration::from_secs(5)),
        };
        assert_eq!(legacy.list_tools(waits).await.unwrap().tools.len(), 3);
    }
}

async fn client_call(client: &Client, arguments: &Map<String, Value>, with: CallOptions) -> Outcome {
    client.call_tool("tool_1", arguments, with).await
}

#[tokio::test]
async fn calls_run_at_the_same_time_and_each_takes_only_the_answer_with_its_id() {
    let (server, client) = open(json!({ "slowCallMs": 300, "sse": true })).await;
    let (first, second) = tokio::join!(call(&client, json!({})), async {
        wait_for("the first call", || server.calls().len() == 1).await;
        call_as(&client, "tool_2", json!({ "standIn": { "foreign": true } })).await
    });
    assert_eq!(text_of(first), "called tool_1 with {}");
    assert_eq!(text_of(second), "called tool_2 with {\"standIn\":{\"foreign\":true}}");
}

#[tokio::test]
async fn the_token_goes_on_every_request_ksproxys_headers_win_and_no_error_text_holds_it() {
    let asked = Arc::new(AtomicUsize::new(0));
    let counted = asked.clone();
    let given: Headers = Arc::new(move || {
        counted.fetch_add(1, Ordering::SeqCst);
        headers(&[
            ("Authorization", AUTH),
            ("accept", "text/plain"),
            ("MCP-Protocol-Version", "1999-01-01"),
        ])()
    });
    let (server, client) = open_with(json!({ "era": "legacy", "sse": true, "pingClient": true }), |with| {
        with.headers = given;
    })
    .await;
    let echoed = call(&client, json!({ "standIn": { "echoAuth": true } })).await;
    assert_eq!(echoed, rpc(-32001.0, "the credential [hidden] is refused"));
    text_of(call(&client, json!({})).await);
    wait_for("the answer to ping", || answer_to(&server, "ping-1").is_some()).await;
    client.close().await;
    let requests = server.requests();
    assert_eq!(asked.load(Ordering::SeqCst), requests.len());
    for request in &requests {
        assert_eq!(request.header("authorization"), Some(AUTH));
        assert_ne!(request.header("mcp-protocol-version"), Some("1999-01-01"));
    }
    for (headers, _) in server.posts() {
        assert_eq!(headers["accept"], ACCEPT);
    }

    let echoing = McpHttp::new(json!({ "echoAuth": true })).await;
    let mut with = options(&echoing.url);
    with.headers = headers(&[("authorization", AUTH), ("x-tools", "issues pull_requests")]);
    let error = refused(with).await;
    assert_eq!(
        error.message,
        "the MCP server refused initialize: the credential [hidden] is refused"
    );
    let plain = McpHttp::new(json!({})).await;
    let broken = format!("{AUTH}\nX");
    let throwing: Headers = Arc::new(|| Box::pin(async { Err(()) }));
    for given in [headers(&[("authorization", &broken)]), throwing] {
        let mut with = options(&plain.url);
        with.headers = given;
        assert_eq!(
            refused(with).await.message,
            "the MCP server could not be reached for server/discover"
        );
    }
    assert!(plain.requests().is_empty());
}

#[tokio::test]
async fn health_up_for_an_answer_or_429_refused_forbidden_or_down() {
    let (server, client) = open(json!({ "era": "legacy", "pingError": true })).await;
    assert_eq!(health(&client).await, "up");
    server.set("pingError", false.into());
    assert_eq!(health(&client).await, "up");
    for (given, state) in [
        (429, "up"),
        (401, "refused"),
        (403, "forbidden"),
        (404, "down"),
        (500, "down"),
        (503, "down"),
    ] {
        server.set("status", given.into());
        assert_eq!(health(&client).await, state, "{given}");
    }
    server.set("status", Value::Null);
    server.set("hang", json!(["ping"]));
    let waits = WaitOptions {
        stop: None,
        limit: Some(Duration::from_millis(200)),
    };
    assert_eq!(client.health(waits).await.state, "down");
    server.stop().await;
    assert_eq!(health(&client).await, "down");
    assert_eq!(
        call(&client, json!({})).await,
        Outcome::Unreachable {
            reason: Some("the connection was refused".to_owned()),
            not_sent: false
        }
    );
    assert_eq!(
        list_error(&client).await,
        "the MCP server could not be reached for tools/list: the connection was refused"
    );
}

#[tokio::test]
async fn health_of_2026_07_28_sends_server_discover_in_place_of_ping() {
    let (server, client) = open(json!({})).await;
    let found = |state, status| Health {
        state,
        step: "server/discover",
        status,
    };
    assert_eq!(client.health(WaitOptions::default()).await, found("up", None));
    let (headers, sent) = server.posts().pop().unwrap();
    assert_eq!(headers["mcp-method"], "server/discover");
    assert_eq!(
        sent["params"].as_object().unwrap().keys().collect::<Vec<_>>(),
        ["_meta"]
    );
    assert!(!server.methods().contains(&"ping".to_owned()));
    for (given, state) in [
        (429, "up"),
        (401, "refused"),
        (403, "forbidden"),
        (404, "down"),
        (500, "down"),
    ] {
        server.set("status", given.into());
        assert_eq!(
            client.health(WaitOptions::default()).await,
            found(state, Some(f64::from(given))),
            "{given}"
        );
    }
    server.set("status", Value::Null);
    server.set("hang", json!(["server/discover"]));
    let waits = WaitOptions {
        stop: None,
        limit: Some(Duration::from_millis(200)),
    };
    assert_eq!(client.health(waits).await, found("down", None));
}

#[tokio::test]
async fn health_of_an_older_era_pings_and_renews_the_session_on_a_404() {
    let (server, client) = open(json!({ "era": "legacy" })).await;
    let found = |state, status| Health {
        state,
        step: "ping",
        status,
    };
    assert_eq!(client.health(WaitOptions::default()).await, found("up", None));
    server.set("status", 404.into());
    assert_eq!(client.health(WaitOptions::default()).await, found("down", Some(404.0)));
    assert_eq!(server.sent("initialize").len(), 2, "the session was renewed once");
    assert_eq!(server.posts().pop().unwrap().1["method"], "ping");
}

#[tokio::test]
async fn the_start_its_limit_its_stop_a_server_out_of_reach_and_failures_of_initialize() {
    let hanging = McpHttp::new(json!({ "hang": ["server/discover"] })).await;
    let mut with = options(&hanging.url);
    with.limit = Duration::from_millis(300);
    let error = refused(with).await;
    assert_eq!(error.message, "the MCP server did not answer within 0.3 seconds");
    assert!(error.timed_out);

    let (stopper, stopped) = stop();
    let mut with = options(&hanging.url);
    with.stop = Some(stopped.clone());
    let (error, ()) = tokio::join!(refused(with), async {
        wait_for("the request to arrive", || hanging.requests().len() == 2).await;
        stopper.send_replace(true);
    });
    assert_eq!(error.message, "the connection to the MCP server was stopped");
    assert!(!error.timed_out);
    let never = McpHttp::new(json!({})).await;
    let mut with = options(&never.url);
    with.stop = Some(stopped);
    assert_eq!(
        refused(with).await.message,
        "the connection to the MCP server was stopped"
    );
    assert!(never.requests().is_empty());

    let closed = McpHttp::new(json!({})).await;
    closed.stop().await;
    let error = refused(options(&closed.url)).await;
    assert_eq!(
        error.message,
        "the MCP server could not be reached for server/discover: the connection was refused"
    );

    for (given, expected) in [
        (
            json!({ "era": "legacy", "initialize": "no-version" }),
            "the MCP server answered initialize without a protocol version",
        ),
        (
            json!({ "era": "legacy", "initialize": "refuse" }),
            "the MCP server refused initialize: Unsupported protocol version red",
        ),
        (
            json!({ "era": "legacy", "sessionId": "a b" }),
            "the MCP server sent a session id that is not visible ASCII",
        ),
    ] {
        let stand = McpHttp::new(given).await;
        assert_eq!(refused(options(&stand.url)).await.message, expected);
    }

    let stuck = McpHttp::new(json!({ "era": "legacy", "hang": ["notifications/initialized"] })).await;
    let mut with = options(&stuck.url);
    with.limit = Duration::from_millis(1000);
    assert_eq!(
        refused(with).await.message,
        "the MCP server did not answer within 1 seconds"
    );
    wait_for("the DELETE", || {
        stuck.requests().iter().any(|request| request.method == "DELETE")
    })
    .await;
    let requests = stuck.requests();
    let ended = requests.iter().find(|request| request.method == "DELETE").unwrap();
    assert_eq!(ended.header("mcp-session-id"), Some("session-1"));
    assert_eq!(ended.header("authorization"), Some(AUTH));
}

#[tokio::test]
async fn close_ends_a_call_in_flight_tells_on_end_and_delete_has_a_limit() {
    let (server, client) = open(json!({ "era": "legacy", "slowCallMs": 60000, "hang": ["DELETE"] })).await;
    let ends = Arc::new(Mutex::new(Vec::new()));
    let told = ends.clone();
    client.on_end(Box::new(move |end: &End| told.lock().unwrap().push(end.clone())));
    let started = Mutex::new(None);
    let (pending, closed) = tokio::join!(call(&client, json!({})), async {
        wait_for("the call to arrive", || server.calls().len() == 1).await;
        *started.lock().unwrap() = Some(Instant::now());
        let (first, second) = tokio::join!(client.close(), client.close());
        assert_eq!(first, second);
        first
    });
    let waited = started.lock().unwrap().unwrap().elapsed();
    assert_eq!(pending, Outcome::Ended(closed_by_us()));
    assert_eq!(closed, closed_by_us());
    assert!(
        waited >= Duration::from_millis(1900) && waited < Duration::from_secs(10),
        "{waited:?}"
    );
    assert_eq!(*ends.lock().unwrap(), [closed_by_us()]);
    assert_eq!(call(&client, json!({})).await, Outcome::Ended(closed_by_us()));
    assert_eq!(health(&client).await, "down");
    assert_eq!(list_error(&client).await, "the connection to the MCP server was closed");
    let late = Arc::new(AtomicBool::new(false));
    let seen = late.clone();
    client.on_end(Box::new(move |_| seen.store(true, Ordering::SeqCst)));
    wait_for("one that comes after to be told", || late.load(Ordering::SeqCst)).await;
    assert_eq!(server.requests().last().unwrap().method, "DELETE");
    assert!(server.cancels().is_empty());

    let (held, holding) =
        open(json!({ "era": "legacy", "slowCallMs": 60000, "hang": ["notifications/cancelled"] })).await;
    assert_eq!(
        holding.call_tool("tool_1", &Map::new(), within(200)).await,
        Outcome::TimedOut
    );
    wait_for("the cancel to arrive", || held.cancels().len() == 1).await;
    assert_eq!(holding.close().await, closed_by_us());
}

#[tokio::test]
async fn a_client_that_is_dropped_ends_its_requests() {
    let (server, client) = open(json!({ "slowCallMs": 60000 })).await;
    let args = Map::new();
    let pending = client.call_tool("tool_1", &args, within(60000));
    tokio::select! {
        _ = pending => panic!("the call ended"),
        () = wait_for("the call to arrive", || server.calls().len() == 1) => {}
    }
    let id = server.calls()[0].1["id"].clone();
    wait_for("the request to be closed", || server.closed_early(&id)).await;
    let told = Arc::new(AtomicBool::new(false));
    let seen = told.clone();
    client.on_end(Box::new(move |_| seen.store(true, Ordering::SeqCst)));
    drop(client);
    assert!(
        told.load(Ordering::SeqCst),
        "a drop ends the session as close does, but sends no DELETE"
    );
}

/// A fetch that answers every request itself.
struct Fake(Answers);

/// The content type and the body for a message.
type Answers = Box<dyn Fn(&Value) -> (&'static str, String) + Send + Sync>;

struct Body(Option<Vec<u8>>);

impl Chunks for Body {
    fn next(&mut self) -> Boxed<'_, Result<Option<Vec<u8>>, FetchError>> {
        let chunk = self.0.take();
        Box::pin(async move { Ok(chunk) })
    }
}

impl Fetch for Fake {
    fn fetch<'a>(&'a self, request: FetchRequest<'a>) -> Boxed<'a, Result<Reply, FetchError>> {
        let body = String::from_utf8_lossy(request.body.unwrap_or_default());
        let (kind, text) = (self.0)(&ksp_base::js::parse(&body).unwrap_or_default());
        let reply = Reply {
            status: 200,
            headers: vec![("content-type".to_owned(), kind.to_owned())],
            body: Box::new(Body(Some(text.into_bytes()))),
        };
        Box::pin(async move { Ok(reply) })
    }
}

/// server/discover is answered with a result, anything else with what `answer` gives.
fn fake(answer: impl Fn(&Value) -> (&'static str, String) + Send + Sync + 'static) -> HttpOptions {
    let fetch = Fake(Box::new(move |message: &Value| {
        if message["method"] == "server/discover" {
            let result = json!({ "serverInfo": { "name": "fake", "version": "1" } });
            return (
                "application/json",
                json!({ "jsonrpc": "2.0", "id": message["id"], "result": result }).to_string(),
            );
        }
        answer(message)
    }));
    HttpOptions::new("http://192.0.2.1/mcp".to_owned(), Arc::new(fetch))
}

fn answer_line(id: &Value, text: &str) -> String {
    let result = json!({ "content": [{ "type": "text", "text": text }] });
    json!({ "jsonrpc": "2.0", "id": id, "result": result }).to_string()
}

const SSE: &str = "Text/Event-Stream; charset=utf-8";

#[tokio::test]
async fn sse_reading_crlf_data_without_a_space_over_several_lines_comments_and_other_fields() {
    let client = connected(fake(|message| {
        let line = answer_line(&message["id"], "joined");
        let (start, rest) = line.split_at(line.find(',').unwrap() + 1);
        let text = format!(
            ": a comment\r\nevent: message\r\nid: 7\r\nretry: 10\r\ndata:\r\n\r\ndata:   \r\n\r\ndata:{start}\r\ndata: {rest}\r\n\r\n"
        );
        (SSE, text)
    }))
    .await;
    assert_eq!(client.server_name(), "fake");
    assert_eq!(text_of(call(&client, json!({})).await), "joined");
}

#[tokio::test]
async fn sse_reading_what_follows_the_answer_is_not_read() {
    let mut with = fake(|message| {
        let (first, second) = (
            answer_line(&message["id"], "first"),
            answer_line(&message["id"], "second"),
        );
        (
            SSE,
            format!("data: {first}\n\ndata: {second}\n\ndata: {}\n\n", "x".repeat(5000)),
        )
    });
    with.max_message_bytes = 1000;
    let client = connected(with).await;
    assert_eq!(text_of(call(&client, json!({})).await), "first");
}

#[tokio::test]
async fn a_half_surrogate_in_an_answer_is_read_as_the_replacement_character() {
    let client = connected(fake(|message| {
        let line = answer_line(&message["id"], "HALF");
        ("application/json", line.replace("HALF", "a\\ud800b"))
    }))
    .await;
    assert_eq!(text_of(call(&client, json!({})).await), "a\u{fffd}b");
}

#[tokio::test]
async fn list_tools_over_http_the_pages_take_at_most_the_limit_of_a_list() {
    let limit = |with: &mut HttpOptions| with.max_list_bytes = 100_000;
    for sse in [false, true] {
        let (server, client) = open_with(json!({ "fatPages": 30000, "sse": sse }), limit).await;
        assert_eq!(
            list_error(&client).await,
            "the list of tools of the MCP server takes more than 100000 bytes over all its pages"
        );
        assert_eq!(server.sent("tools/list").len(), 4);
    }
    let (_server, client) = open_with(json!({ "tools": 40, "pageSize": 1 }), limit).await;
    assert_eq!(client.list_tools(WaitOptions::default()).await.unwrap().tools.len(), 40);
}

fn hidden_of(values: &[&str]) -> Arc<RwLock<Vec<String>>> {
    Arc::new(RwLock::new(values.iter().map(|v| (*v).to_owned()).collect()))
}

fn rpc_refusal(message: &Value, said: &str) -> (&'static str, String) {
    let error = json!({ "code": -32000, "message": said });
    (
        "application/json",
        json!({ "jsonrpc": "2.0", "id": message["id"], "error": error }).to_string(),
    )
}

#[tokio::test]
async fn a_hidden_text_is_hidden_before_a_server_text_is_clipped() {
    let property = format!("{}{SECRET}", "p".repeat(60));
    let tools = json!([{ "name": "get_issue", "inputSchema": { "type": "object", "properties": {
        property.clone(): { "type": "string", "x-mcp-header": "Bad Name" } } } }]);
    let given =
        json!({ "tools": tools, "serverInfo": { "name": format!("{}{SECRET}", "n".repeat(60)), "version": "1" } });
    let (_server, client) = open_with(given, |with| with.hidden = hidden_of(&[SECRET])).await;
    client.list_tools(WaitOptions::default()).await.unwrap();
    let args = json!({ property: "x" });
    let text = format!(
        "ksproxy cannot send this call: the MCP server wants the argument {}[hi… in a header, but the header name it gives is not 1 to 64 letters, digits, _ or -",
        "p".repeat(60)
    );
    assert_eq!(call_as(&client, "get_issue", args).await, rpc(-32602.0, &text));
    assert_eq!(client.server_name(), format!("{}[hi…", "n".repeat(60)));
    let said = format!("{}{SECRET} and the rest", "x".repeat(294));
    let fetch = Fake(Box::new(move |message| rpc_refusal(message, &said)));
    let mut with = HttpOptions::new("http://127.0.0.1:9/mcp".to_owned(), Arc::new(fetch));
    with.hidden = hidden_of(&[SECRET]);
    let expected = format!("the MCP server refused initialize: {}[hidd…", "x".repeat(294));
    assert_eq!(refused(with).await.message, expected);
}

#[tokio::test]
async fn a_token_that_holds_a_space_is_hidden_whole_in_a_server_error() {
    for token in ["ab12 SECRETWORDLONG", "SECRETWORDLONG ab12", " SECRETWORDLONG xy9"] {
        let said = format!("bad token: {token} end, and SECRETWORDLONG alone");
        let shown = "bad token: [hidden] end, and [hidden] alone";
        let bearer = format!("Bearer {token}");
        for hidden in [vec![], vec![token]] {
            let refusing = said.clone();
            let fetch = Fake(Box::new(move |message| rpc_refusal(message, &refusing)));
            let mut with = HttpOptions::new("http://127.0.0.1:9/mcp".to_owned(), Arc::new(fetch));
            with.headers = headers(&[("authorization", &bearer)]);
            with.hidden = hidden_of(&hidden);
            assert_eq!(
                refused(with).await.message,
                format!("the MCP server refused initialize: {shown}")
            );
            let calling = said.clone();
            let mut with = fake(move |message| rpc_refusal(message, &calling));
            with.headers = headers(&[("authorization", &bearer)]);
            with.hidden = hidden_of(&hidden);
            let client = connected(with).await;
            assert_eq!(call(&client, json!({})).await, rpc(-32000.0, shown));
        }
    }
}

/// The OAuth mode: the stand-in takes the bearer tokens of `good`; a token of `short` lacks a scope.
async fn guarded(good: &[&str], challenge: Value) -> McpHttp {
    let server = McpHttp::new(json!({ "oauth": { "challenge": challenge } })).await;
    server.tokens.lock().unwrap().good = good.iter().map(|t| (*t).to_owned()).collect();
    server
}

fn accept(server: &McpHttp, good: &[&str], short: &[&str]) {
    let mut tokens = server.tokens.lock().unwrap();
    tokens.good = good.iter().map(|t| (*t).to_owned()).collect();
    tokens.short = short.iter().map(|t| (*t).to_owned()).collect();
}

fn refusal(server: &McpHttp, code: f64, error: &str, scope: Option<&str>) -> Outcome {
    Outcome::Http(HttpError {
        status: Some(code),
        retry_after: None,
        challenge: Some(Challenge {
            error: Some(error.to_owned()),
            scope: scope.map(str::to_owned),
            resource_metadata: Some(format!("{}{METADATA_PATH}", server.base)),
        }),
    })
}

/// Headers that carry the token of `current`, and fail once `ended`.
fn bearer(current: &Arc<Mutex<&'static str>>, ended: &Arc<AtomicBool>) -> Headers {
    let (current, ended) = (current.clone(), ended.clone());
    Arc::new(move || {
        let header = format!("Bearer {}", current.lock().unwrap());
        let ended = ended.load(Ordering::SeqCst);
        Box::pin(async move {
            if ended {
                return Err(());
            }
            Ok(vec![("authorization".to_owned(), header)])
        })
    })
}

/// Remembers the header of each 401, takes `next` as the token and gives `again`.
fn renews(
    told: &Arc<Mutex<Vec<String>>>,
    current: &Arc<Mutex<&'static str>>,
    next: &'static str,
    again: bool,
) -> Option<OnUnauthorized> {
    let (told, current) = (told.clone(), current.clone());
    Some(Arc::new(move |sent: Option<String>| {
        told.lock().unwrap().push(sent.unwrap_or_default());
        *current.lock().unwrap() = next;
        Box::pin(async move { again })
    }))
}

fn authorizations(server: &McpHttp) -> Vec<String> {
    server
        .requests()
        .iter()
        .map(|request| request.header("authorization").unwrap_or_default().to_owned())
        .collect()
}

#[tokio::test]
async fn a_request_whose_headers_fail_is_not_sent_and_reaches_no_server() {
    let server = guarded(&["T1"], json!({})).await;
    let (current, ended) = (Arc::new(Mutex::new("T1")), Arc::new(AtomicBool::new(false)));
    let mut with = options(&server.url);
    with.headers = bearer(&current, &ended);
    let client = connected(with).await;
    let before = server.requests().len();
    ended.store(true, Ordering::SeqCst);
    assert_eq!(
        call(&client, json!({})).await,
        Outcome::Unreachable {
            reason: None,
            not_sent: true
        }
    );
    assert_eq!(server.requests().len(), before);
    ended.store(false, Ordering::SeqCst);
    server.stop().await;
    let Outcome::Unreachable { not_sent: false, .. } = call(&client, json!({})).await else {
        panic!("sent")
    };
}

#[tokio::test]
async fn a_401_whose_resend_cannot_make_its_header_keeps_the_first_401() {
    let server = guarded(&["T1"], json!({})).await;
    let (current, ended) = (Arc::new(Mutex::new("T1")), Arc::new(AtomicBool::new(false)));
    let mut with = options(&server.url);
    with.headers = bearer(&current, &ended);
    let ends = ended.clone();
    with.on_unauthorized = Some(Arc::new(move |_| {
        ends.store(true, Ordering::SeqCst);
        Box::pin(async { true })
    }));
    let client = connected(with).await;
    accept(&server, &[], &[]);
    assert_eq!(
        call(&client, json!({})).await,
        refusal(&server, 401.0, "invalid_token", None)
    );
    assert_eq!(server.calls().len(), 1);
}

#[tokio::test]
async fn on_unauthorized_is_told_the_header_sent_and_true_sends_the_request_once_more() {
    let server = guarded(&["T2"], json!({})).await;
    let (current, ended) = (Arc::new(Mutex::new("T1")), Arc::new(AtomicBool::new(false)));
    let told = Arc::new(Mutex::new(Vec::new()));
    let mut with = options(&server.url);
    with.headers = bearer(&current, &ended);
    with.on_unauthorized = renews(&told, &current, "T2", true);
    let _client = connected(with).await;
    assert_eq!(*told.lock().unwrap(), ["Bearer T1"]);
    assert_eq!(server.methods(), ["server/discover", "server/discover"]);
    assert_eq!(authorizations(&server), ["Bearer T1", "Bearer T2"]);

    accept(&server, &["T3"], &[]);
    told.lock().unwrap().clear();
    let mut with = options(&server.url);
    with.headers = bearer(&current, &ended);
    with.on_unauthorized = renews(&told, &current, "T3", true);
    let healed = connected(with).await;
    assert_eq!(text_of(call(&healed, json!({})).await), "called tool_1 with {}");
    accept(&server, &[], &[]);
    told.lock().unwrap().clear();
    assert_eq!(
        call(&healed, json!({})).await,
        refusal(&server, 401.0, "invalid_token", None)
    );
    assert_eq!(*told.lock().unwrap(), ["Bearer T3"]);
    assert_eq!(server.calls().len(), 3, "the healed call once, the refused call twice");
}

#[tokio::test]
async fn on_unauthorized_that_gives_false_or_fails_leaves_the_401_and_nothing_is_sent_again() {
    let server = guarded(&["T1"], json!({ "scope": "user:read" })).await;
    let told = Arc::new(AtomicUsize::new(0));
    let fails: [fn() -> bool; 2] = [|| false, || panic!("a mistake")];
    for gives in fails {
        accept(&server, &["T1"], &[]);
        told.store(0, Ordering::SeqCst);
        let counted = told.clone();
        let mut with = options(&server.url);
        with.headers = headers(&[("authorization", "Bearer T1")]);
        with.on_unauthorized = Some(Arc::new(move |_| {
            counted.fetch_add(1, Ordering::SeqCst);
            Box::pin(async move { gives() })
        }));
        let client = connected(with).await;
        accept(&server, &[], &[]);
        let before = server.calls().len();
        assert_eq!(
            call(&client, json!({})).await,
            refusal(&server, 401.0, "invalid_token", Some("user:read"))
        );
        assert_eq!(told.load(Ordering::SeqCst), 1);
        assert_eq!(server.calls().len() - before, 1);
    }
}

#[tokio::test]
async fn a_403_carries_its_challenge_and_calls_no_on_unauthorized_and_a_refused_connect_names_its_status() {
    let server = guarded(&["T1"], json!({ "scope": "dns.read dns.write" })).await;
    let (current, told) = (Arc::new(Mutex::new("T1")), Arc::new(Mutex::new(Vec::new())));
    let mut with = options(&server.url);
    with.headers = headers(&[("authorization", "Bearer T1")]);
    with.on_unauthorized = renews(&told, &current, "T1", true);
    let client = connected(with).await;
    accept(&server, &[], &["T1"]);
    assert_eq!(
        call(&client, json!({})).await,
        refusal(&server, 403.0, "insufficient_scope", Some("dns.read dns.write"))
    );
    assert!(told.lock().unwrap().is_empty());
    let mut with = options(&server.url);
    with.headers = headers(&[("authorization", "Bearer T9")]);
    let error = refused(with).await;
    assert_eq!(error.message, "the MCP server answered initialize with HTTP 401");
    assert_eq!(error.status, Some(401.0));
    let echoing = McpHttp::new(json!({ "echoAuth": true })).await;
    assert_eq!(refused(options(&echoing.url)).await.status, None);
}

#[tokio::test]
async fn a_caller_without_on_unauthorized_gets_a_401_at_once_sent_once() {
    let server = guarded(&["T1"], json!({ "resourceMetadata": null })).await;
    let mut with = options(&server.url);
    with.headers = headers(&[("authorization", "Bearer T1")]);
    let client = connected(with).await;
    accept(&server, &[], &[]);
    let expected = Outcome::Http(HttpError {
        status: Some(401.0),
        retry_after: None,
        challenge: Some(Challenge {
            error: Some("invalid_token".to_owned()),
            scope: None,
            resource_metadata: None,
        }),
    });
    assert_eq!(call(&client, json!({})).await, expected);
    assert_eq!(server.calls().len(), 1);
}

// The HTTP cases of test/mcp-activity.test.js.

type Seen = Arc<Mutex<Vec<Report>>>;
type Shape = (String, Option<String>, Option<Again>, Option<u16>, ReportKind);

fn recorder() -> (Seen, Option<ksp_mcpkind::activity::OnActivity>) {
    let seen = Seen::default();
    let told = seen.clone();
    (
        seen,
        Some(Arc::new(move |report: &Report| {
            told.lock().unwrap().push(report.clone())
        })),
    )
}

fn shape(seen: &Seen) -> Vec<Shape> {
    let seen = seen.lock().unwrap();
    let shaped = seen.iter().map(|report| {
        (
            report.step.clone(),
            report.tool.clone(),
            report.again,
            report.status,
            report.outcome.clone(),
        )
    });
    shaped.collect()
}

fn told(step: &str, status: Option<u16>, outcome: ReportKind) -> Shape {
    (step.to_owned(), None, None, status, outcome)
}

fn told_call(status: Option<u16>, outcome: ReportKind) -> Shape {
    (
        "tools/call".to_owned(),
        Some("tool_1".to_owned()),
        None,
        status,
        outcome,
    )
}

async fn recorded(given: Value, change: impl FnOnce(&mut HttpOptions)) -> (McpHttp, Client, Seen) {
    let (seen, on_activity) = recorder();
    let (server, client) = open_with(given, |with| {
        with.on_activity = on_activity;
        change(with);
    })
    .await;
    (server, client, seen)
}

#[tokio::test]
async fn reports_of_discover_each_page_a_call_and_a_health_check() {
    let (_server, client, seen) = recorded(json!({ "tools": 5, "pageSize": 2 }), |_| {}).await;
    assert_eq!(client.list_tools(WaitOptions::default()).await.unwrap().tools.len(), 5);
    call(&client, json!({})).await;
    health(&client).await;
    let page = |count| told("tools/list", Some(200), ReportKind::Tools(count));
    assert_eq!(
        shape(&seen),
        [
            told("server/discover", Some(200), ReportKind::Answered),
            page(2),
            page(2),
            page(1),
            told_call(Some(200), ReportKind::Answered),
            told("server/discover", Some(200), ReportKind::Answered),
        ]
    );
}

#[tokio::test]
async fn reports_of_an_older_era_initialize_and_delete() {
    let (server, client, seen) = recorded(json!({ "era": "legacy" }), |_| {}).await;
    assert_eq!(
        shape(&seen),
        [
            told("server/discover", Some(400), ReportKind::Http),
            told("initialize", Some(200), ReportKind::Answered),
        ]
    );
    client.close().await;
    assert_eq!(
        shape(&seen).pop().unwrap(),
        told("DELETE", Some(200), ReportKind::Answered)
    );
    assert_eq!(server.requests().last().unwrap().method, "DELETE");

    let (_server, client, seen) = recorded(json!({ "era": "legacy", "deleteAnswer": 500 }), |_| {}).await;
    client.close().await;
    assert_eq!(shape(&seen).pop().unwrap(), told("DELETE", Some(500), ReportKind::Http));
}

#[tokio::test]
async fn reports_of_a_renewed_session_and_a_resend() {
    let (_server, client, seen) = recorded(json!({ "era": "legacy", "expireAt": [1] }), |_| {}).await;
    client.list_tools(WaitOptions::default()).await.unwrap();
    let steps: Vec<_> = shape(&seen)
        .into_iter()
        .map(|(step, _, again, status, _)| (step, again, status))
        .collect();
    assert_eq!(
        steps[steps.len() - 3..],
        [
            ("tools/list".to_owned(), None, Some(404)),
            ("initialize".to_owned(), Some(Again::Renew), Some(200)),
            ("tools/list".to_owned(), Some(Again::Resend), Some(200)),
        ]
    );
}

#[tokio::test]
async fn reports_of_a_401_that_the_login_renews() {
    let server = McpHttp::new(json!({ "oauth": {} })).await;
    accept(&server, &["T1"], &[]);
    let current = Arc::new(Mutex::new("T1"));
    let (seen, on_activity) = recorder();
    let mut with = options(&server.url);
    with.headers = bearer(&current, &Arc::default());
    with.on_unauthorized = renews(&Arc::default(), &current, "T2", true);
    with.on_activity = on_activity;
    let client = connected(with).await;
    accept(&server, &["T2"], &[]);
    client.list_tools(WaitOptions::default()).await.unwrap();
    let mut last = shape(&seen);
    let second = last.pop().unwrap();
    assert_eq!(last.pop().unwrap(), told("tools/list", Some(401), ReportKind::Http));
    assert_eq!(
        second,
        (
            "tools/list".to_owned(),
            None,
            Some(Again::Resend),
            Some(200),
            ReportKind::Tools(3)
        )
    );
}

#[tokio::test]
async fn reports_of_an_http_error_a_json_rpc_error_cut_off_not_json_and_too_large() {
    let (_server, client, seen) = recorded(json!({}), |with| {
        with.max_message_bytes = 200_000;
        with.headers = auth();
    })
    .await;
    for stand_in in [
        json!({ "status": 503 }),
        json!({ "echoAuth": true }),
        json!({ "status": 202 }),
        json!({ "html": true }),
        json!({ "callLine": "endless" }),
    ] {
        call(&client, json!({ "standIn": stand_in })).await;
    }
    assert_eq!(
        shape(&seen)[1..],
        [
            told_call(Some(503), ReportKind::Http),
            told_call(Some(200), ReportKind::Rpc(Some(-32001.0))),
            told_call(Some(202), ReportKind::CutOff),
            told_call(Some(200), ReportKind::NotJson),
            told_call(Some(200), ReportKind::TooLarge),
        ]
    );
}

#[tokio::test]
async fn reports_of_a_request_that_got_no_response() {
    let (server, client, seen) = recorded(json!({}), |_| {}).await;
    server.stop().await;
    call(&client, json!({})).await;
    let reason = Some("the connection was refused".to_owned());
    assert_eq!(shape(&seen)[1..], [told_call(None, ReportKind::Unreachable(reason))]);
}

#[tokio::test]
async fn reports_of_a_wait_that_ends_at_its_limit_or_at_a_stop() {
    let (server, client, seen) = recorded(json!({ "slowCallMs": 60000 }), |_| {}).await;
    server.set("hang", json!(["server/discover"]));
    client.call_tool("tool_1", &Map::new(), within(150)).await;
    let waits = WaitOptions {
        stop: None,
        limit: Some(Duration::from_millis(150)),
    };
    client.health(waits).await;
    let (stopper, stopped) = stop();
    let waits = WaitOptions {
        stop: Some(stopped.clone()),
        limit: None,
    };
    let (_, ()) = tokio::join!(client.health(waits), async {
        wait_for("the health check to arrive", || {
            server.sent("server/discover").len() == 3
        })
        .await;
        stopper.send_replace(true);
    });
    let (stopper, stopped) = stop();
    let with = CallOptions {
        stop: Some(stopped),
        ..within(60000)
    };
    let no_arguments = Map::new();
    let (_, ()) = tokio::join!(client_call(&client, &no_arguments, with), async {
        wait_for("the call to arrive", || server.calls().len() == 2).await;
        stopper.send_replace(true);
    });
    assert_eq!(
        shape(&seen)[1..],
        [
            told_call(None, ReportKind::Timeout(150)),
            told("server/discover", None, ReportKind::Timeout(150)),
            told("server/discover", None, ReportKind::None),
            told_call(None, ReportKind::None),
        ]
    );

    let hung = McpHttp::new(json!({ "hang": ["server/discover"] })).await;
    let (seen, on_activity) = recorder();
    let mut with = options(&hung.url);
    with.limit = Duration::from_millis(200);
    with.on_activity = on_activity;
    assert!(refused(with).await.timed_out);
    assert_eq!(shape(&seen), [told("server/discover", None, ReportKind::Timeout(200))]);

    let (seen, on_activity) = recorder();
    let (stopper, stopped) = stop();
    let mut with = options(&hung.url);
    with.stop = Some(stopped);
    with.on_activity = on_activity;
    let (_, ()) = tokio::join!(refused(with), async {
        wait_for("the request to arrive", || hung.requests().len() == 2).await;
        stopper.send_replace(true);
    });
    assert_eq!(shape(&seen), [told("server/discover", None, ReportKind::None)]);
}

#[tokio::test]
async fn reports_of_a_delete_out_of_time_and_none_for_what_is_not_sent() {
    let (_server, client, seen) = recorded(json!({ "era": "legacy", "hang": ["DELETE"] }), |_| {}).await;
    client.close().await;
    assert_eq!(
        shape(&seen).pop().unwrap(),
        told("DELETE", None, ReportKind::Timeout(2000))
    );

    let (current, ended) = (Arc::new(Mutex::new("T1")), Arc::new(AtomicBool::new(false)));
    let headers = bearer(&current, &ended);
    let (_server, unmade, seen) = recorded(json!({ "era": "legacy" }), |with| with.headers = headers).await;
    let before = shape(&seen).len();
    ended.store(true, Ordering::SeqCst);
    call(&unmade, json!({})).await;
    unmade.close().await;
    assert_eq!(shape(&seen).len(), before, "nothing was sent, so nothing is reported");

    let tools = json!([{ "name": "tool_1", "inputSchema": { "type": "object", "properties": { "a": { "type": "string", "x-mcp-header": "A" } } } }]);
    let (_server, header, seen) = recorded(json!({ "tools": tools }), |_| {}).await;
    header.list_tools(WaitOptions::default()).await.unwrap();
    let reports = shape(&seen).len();
    call(&header, json!({ "a": "two\nlines" })).await;
    assert_eq!(
        shape(&seen).len(),
        reports,
        "a call that cannot be sent as it is reports nothing"
    );
}

#[tokio::test]
async fn reports_of_a_wait_that_ends_while_the_login_renews_and_of_a_close() {
    let server = McpHttp::new(json!({ "slowCallMs": 60000, "oauth": {} })).await;
    accept(&server, &["T1"], &[]);
    let (seen, on_activity) = recorder();
    let release = Arc::new(tokio::sync::Semaphore::new(0));
    let renewed = Arc::new(AtomicBool::new(false));
    let (gate, over) = (release.clone(), renewed.clone());
    let mut with = options(&server.url);
    with.headers = headers(&[("authorization", "Bearer T1")]);
    with.on_unauthorized = Some(Arc::new(move |_| {
        let (gate, over) = (gate.clone(), over.clone());
        Box::pin(async move {
            gate.acquire().await.ok();
            over.store(true, Ordering::SeqCst);
            true
        })
    }));
    with.on_activity = on_activity;
    let client = connected(with).await;
    accept(&server, &[], &[]);
    assert_eq!(
        client.call_tool("tool_1", &Map::new(), within(300)).await,
        Outcome::TimedOut
    );
    release.add_permits(1);
    wait_for("the renewal to end", || renewed.load(Ordering::SeqCst)).await;
    assert_eq!(shape(&seen).pop().unwrap(), told_call(Some(401), ReportKind::Http));

    accept(&server, &["T1"], &[]);
    let before = server.calls().len();
    let (_, _) = tokio::join!(call(&client, json!({})), async {
        wait_for("the call to arrive", || server.calls().len() > before).await;
        client.close().await
    });
    assert_eq!(shape(&seen).pop().unwrap(), told_call(None, ReportKind::None));
}

#[tokio::test]
async fn without_a_callback_nothing_is_built_and_requests_go_the_same() {
    let (_server, client) = open(json!({})).await;
    assert_eq!(client.list_tools(WaitOptions::default()).await.unwrap().tools.len(), 3);
}

#[tokio::test]
async fn the_time_of_a_report_starts_when_the_request_goes_out_not_when_its_headers_are_asked() {
    let slow: Headers = Arc::new(|| {
        Box::pin(async {
            tokio::time::sleep(Duration::from_millis(2000)).await;
            Ok(Vec::new())
        })
    });
    let (_server, _client, seen) = recorded(json!({}), |with| with.headers = slow).await;
    let ms = seen.lock().unwrap()[0].ms;
    assert!(ms < 1900, "{ms}");
}

/// The fixed reason of a server out of reach, as `fetch` of Node gives it.
#[tokio::test]
async fn a_server_out_of_reach_gives_a_reason_from_the_fixed_list() {
    use tokio::io::AsyncReadExt;
    let reason_of = async |url: String| {
        let error = refused(options(&url)).await.message;
        let start = "the MCP server could not be reached for server/discover";
        error
            .strip_prefix(start)
            .unwrap_or_else(|| panic!("{error}"))
            .to_owned()
    };
    let listening = async |read_first: bool| {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("a port");
        let url = format!("http://{}/mcp", listener.local_addr().expect("an address"));
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                if read_first {
                    let _some = socket.read(&mut [0; 1024]).await.unwrap_or(0);
                }
            }
        });
        url
    };
    let closed = {
        let probe = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("a port");
        format!("http://{}/mcp", probe.local_addr().expect("an address"))
    };
    assert_eq!(reason_of(closed).await, ": the connection was refused");
    assert_eq!(
        reason_of("http://nonexistent.invalid/mcp".to_owned()).await,
        ": the host name was not found"
    );
    for read_first in [false, true] {
        let url = listening(read_first).await;
        assert_eq!(
            reason_of(url).await,
            ": the connection was closed by the other side",
            "{read_first}"
        );
    }
}

/// What reaches the server from now on, as method and authorization.
fn since(server: &McpHttp, from: usize) -> Vec<(String, String)> {
    let requests = server.requests().split_off(from);
    requests
        .iter()
        .map(|request| {
            (
                request.method.clone(),
                request.header("authorization").unwrap_or_default().to_owned(),
            )
        })
        .collect()
}

#[tokio::test]
async fn a_renewal_of_the_session_under_way_at_close_sends_nothing_more_after_the_delete() {
    // The renewal is answered 401, and the login takes a while; the client is closed meanwhile.
    let server = guarded(&["T1", "T2"], json!({})).await;
    server.set("era", "legacy".into());
    server.set("expireAt", json!([1]));
    let (current, armed) = (Arc::new(Mutex::new("T1")), Arc::new(AtomicUsize::new(0)));
    let renewing = Arc::new(AtomicBool::new(false));
    let mut with = options(&server.url);
    let (token, count) = (current.clone(), armed.clone());
    with.headers = Arc::new(move || {
        // Once armed: the call, then the initialize of the renewal, whose token the server does not take.
        let left = count.load(Ordering::SeqCst);
        if left > 0 {
            count.store(left - 1, Ordering::SeqCst);
        }
        let header = if left == 1 {
            "Bearer T0".to_owned()
        } else {
            format!("Bearer {}", token.lock().unwrap())
        };
        Box::pin(async move { Ok(vec![("authorization".to_owned(), header)]) })
    });
    let (token, told) = (current.clone(), renewing.clone());
    with.on_unauthorized = Some(Arc::new(move |_| {
        let (token, told) = (token.clone(), told.clone());
        Box::pin(async move {
            told.store(true, Ordering::SeqCst);
            tokio::time::sleep(Duration::from_millis(400)).await;
            *token.lock().unwrap() = "T2";
            true
        })
    }));
    let client = connected(with).await;
    let from = server.requests().len();
    armed.store(2, Ordering::SeqCst);
    let (outcome, ()) = tokio::join!(call(&client, json!({})), async {
        wait_for("the renewal of the login", || renewing.load(Ordering::SeqCst)).await;
        client.close().await;
    });
    assert_eq!(outcome, Outcome::Ended(closed_by_us()));
    tokio::time::sleep(Duration::from_millis(700)).await;
    let sent = |method: &str, token: &str| (method.to_owned(), format!("Bearer {token}"));
    assert_eq!(
        since(&server, from),
        [sent("POST", "T1"), sent("POST", "T0"), sent("DELETE", "T1")]
    );
}

#[tokio::test]
async fn a_renewal_answered_after_close_sends_nothing_more_and_is_not_kept() {
    let (server, client) = open(json!({ "era": "legacy", "expireAt": [1], "slowRenewMs": 400 })).await;
    let from = server.requests().len();
    let (outcome, ()) = tokio::join!(call(&client, json!({})), async {
        wait_for("the renewal", || server.sent("initialize").len() == 2).await;
        client.close().await;
    });
    assert_eq!(outcome, Outcome::Ended(closed_by_us()));
    tokio::time::sleep(Duration::from_millis(700)).await;
    // The call, the initialize of the renewal, then the DELETE of the old session, and nothing after it.
    let requests = server.requests().split_off(from);
    assert_eq!(requests.len(), 3);
    assert_eq!(requests[2].method, "DELETE");
    assert_eq!(requests[2].header("mcp-session-id"), Some("session-1"));
}

#[tokio::test]
async fn a_line_over_the_limit_before_the_answer_in_the_same_piece_is_too_large() {
    let mut with = fake(|message| {
        let answer = answer_line(&message["id"], "after");
        (SSE, format!("data: {}\ndata: {answer}\n\n", "x".repeat(5000)))
    });
    with.max_message_bytes = 1000;
    let client = connected(with).await;
    assert_eq!(call(&client, json!({})).await, Outcome::TooLarge);
}

#[tokio::test]
async fn only_one_blank_after_data_is_left_out() {
    // The bytes of an answer count against the limit of a list of tools: all blanks but the first are of the answer.
    let line = |id: &Value| json!({ "jsonrpc": "2.0", "id": id, "result": { "tools": [] } }).to_string();
    let mut with = fake(move |message| (SSE, format!("data:{}{}\n\n", " ".repeat(11), line(&message["id"]))));
    with.max_list_bytes = line(&json!(2)).len() + 9;
    let client = connected(with).await;
    assert!(
        list_error(&client)
            .await
            .starts_with("the list of tools of the MCP server takes more than")
    );
}

#[tokio::test]
async fn a_call_whose_future_is_dropped_has_its_line_and_an_older_server_is_told() {
    for era in ["modern", "legacy"] {
        let (server, client, seen) = recorded(json!({ "era": era, "slowCallMs": 60000 }), |_| {}).await;
        let before = shape(&seen).len();
        tokio::select! {
            _ = call(&client, json!({})) => panic!("answered"),
            () = wait_for("the call to arrive", || server.calls().len() == 1) => {}
        }
        // Over HTTP 2026-07-28 the closed stream is the notice.
        assert_eq!(shape(&seen)[before..], [told_call(None, ReportKind::None)], "{era}");
        if era == "legacy" {
            wait_for("the cancel", || !server.cancels().is_empty()).await;
            assert_eq!(server.cancels()[0].1["params"]["requestId"], server.calls()[0].1["id"]);
        }
        client.close().await;
        assert_eq!(server.cancels().len(), usize::from(era == "legacy"));
        assert_eq!(shape(&seen).iter().filter(|one| one.0 == "tools/call").count(), 1);
    }
}

#[tokio::test]
async fn the_header_marks_of_a_list_go_with_the_next_list() {
    let (server, client) = open(json!({ "tools": marked() })).await;
    client.list_tools(WaitOptions::default()).await.unwrap();
    server.set(
        "tools",
        json!([{ "name": "get_issue", "inputSchema": { "type": "object" } }]),
    );
    client.list_tools(WaitOptions::default()).await.unwrap();
    text_of(call_as(&client, "get_issue", json!({ "region": "eu-1" })).await);
    assert!(!server.calls()[0].0.contains_key("mcp-param-region"));
}

#[tokio::test]
async fn a_request_made_while_the_session_is_renewed_waits_for_it() {
    let (server, client) = open(json!({ "era": "legacy", "expireAt": [1], "slowRenewMs": 400 })).await;
    let (first, second) = tokio::join!(call(&client, json!({})), async {
        wait_for("the renewal", || server.sent("initialize").len() == 2).await;
        call_as(&client, "tool_2", json!({})).await
    });
    assert_eq!(text_of(first), "called tool_1 with {}");
    assert_eq!(text_of(second), "called tool_2 with {}");
    let sessions: Vec<String> = server
        .calls()
        .iter()
        .filter(|(_, call)| call["params"]["name"] == "tool_2")
        .map(|(headers, _)| headers["mcp-session-id"].clone())
        .collect();
    assert_eq!(sessions, ["session-2"]);
}

#[tokio::test]
async fn a_call_of_a_closed_client_says_the_end_also_when_it_is_stopped() {
    let (server, client) = open(json!({})).await;
    client.close().await;
    let from = server.requests().len();
    let with = CallOptions {
        stop: Some(watch::channel(true).1),
        ..within(1000)
    };
    let outcome = client.call_tool("tool_1", &Map::new(), with).await;
    assert_eq!(outcome, Outcome::Ended(closed_by_us()));
    assert_eq!(server.requests().len(), from);
}

#[tokio::test]
async fn requests_of_the_server_are_answered_call_after_call() {
    let (server, client) = open(json!({ "era": "legacy", "sse": true })).await;
    let answers = || {
        let posts = server.posts().into_iter();
        posts.filter(|(_, message)| message["method"].is_null()).count()
    };
    for round in 1..=3 {
        text_of(call(&client, json!({ "standIn": { "requests": 5 } })).await);
        wait_for("the answers", || answers() == 5 * round).await;
    }
}

#[tokio::test]
async fn a_header_given_twice_is_sent_once_with_both_values() {
    let server = McpHttp::new(json!({})).await;
    let mut with = options(&server.url);
    with.headers = Arc::new(|| {
        let headers = [("x-team", "a"), ("X-Team", "b")];
        let headers = headers.map(|(name, value)| (name.to_owned(), value.to_owned()));
        Box::pin(async move { Ok(headers.to_vec()) })
    });
    let client = connected(with).await;
    text_of(call(&client, json!({})).await);
    assert_eq!(server.calls()[0].0["x-team"], "a, b");
}

/// A body whose connection breaks before any of it.
struct Broken;

impl Chunks for Broken {
    fn next(&mut self) -> Boxed<'_, Result<Option<Vec<u8>>, FetchError>> {
        Box::pin(async { Err(FetchError::default()) })
    }
}

/// Answers the connect as `fake` does, and every call with a body that breaks.
struct Breaks(Arc<dyn Fetch>);

impl Fetch for Breaks {
    fn fetch<'a>(&'a self, request: FetchRequest<'a>) -> Boxed<'a, Result<Reply, FetchError>> {
        let call = String::from_utf8_lossy(request.body.unwrap_or_default()).contains("tools/call");
        Box::pin(async move {
            let mut reply = self.0.fetch(request).await?;
            if call {
                reply.body = Box::new(Broken);
            }
            Ok(reply)
        })
    }
}

#[tokio::test]
async fn an_answer_whose_connection_breaks_has_ended_early() {
    let mut with = fake(|message| ("application/json", answer_line(&message["id"], "x")));
    with.fetch = Arc::new(Breaks(with.fetch.clone()));
    let client = connected(with).await;
    assert_eq!(call(&client, json!({})).await, Outcome::CutOff);
}

#[tokio::test]
async fn the_cancel_of_a_call_out_of_time_is_sent_before_the_answer_also_when_the_client_closes_at_once() {
    let (server, client) = open(json!({ "era": "legacy", "slowCallMs": 60000 })).await;
    let from = server.requests().len();
    assert_eq!(
        client.call_tool("tool_1", &Map::new(), within(200)).await,
        Outcome::TimedOut
    );
    client.close().await;
    assert_eq!(server.cancels().len(), 1);
    let sent: Vec<String> = server.requests()[from..].iter().map(|r| r.method.clone()).collect();
    assert_eq!(sent, ["POST", "POST", "DELETE"]);
}

#[tokio::test]
async fn a_server_that_never_answers_the_cancel_holds_the_answer_of_a_call_half_a_second_at_most() {
    let given = json!({ "era": "legacy", "slowCallMs": 60000, "hang": ["notifications/cancelled"] });
    let (server, client) = open(given).await;
    let started = Instant::now();
    let outcome = tokio::time::timeout(
        Duration::from_secs(20),
        client.call_tool("tool_1", &Map::new(), within(300)),
    )
    .await;
    assert_eq!(outcome.expect("the answer is held"), Outcome::TimedOut);
    // The limit of the call and the half second, with a second for a slow machine; the cancel itself is given up only
    // after 2 seconds.
    let took = started.elapsed();
    assert!(
        took >= Duration::from_millis(700),
        "the cancel was not waited for: {took:?}"
    );
    assert!(took < Duration::from_millis(1800), "{took:?}");
    wait_for("the cancel", || !server.cancels().is_empty()).await;
}

/// `NodeFetch`, but the request that `breaks` picks panics, as code of a caller of the client can.
struct Panics<F>(F);

impl<F: Fn(&Value) -> bool + Send + Sync> Fetch for Panics<F> {
    fn fetch<'a>(&'a self, request: FetchRequest<'a>) -> Boxed<'a, Result<Reply, FetchError>> {
        let message = ksp_base::js::parse(&String::from_utf8_lossy(request.body.unwrap_or_default()));
        assert!(
            !(self.0)(&message.unwrap_or_default()),
            "a panic of the test: no request"
        );
        NodeFetch.fetch(request)
    }
}

fn panics(breaks: impl Fn(&Value) -> bool + Send + Sync + 'static) -> Arc<dyn Fetch> {
    Arc::new(Panics(breaks))
}

// A renewal of Node that fails, however it fails, frees the next one (renew in mcp-client.js).
#[tokio::test]
async fn a_renewal_that_panics_leaves_the_next_request_to_renew_again() {
    let seen = Arc::new(AtomicUsize::new(0));
    let initialize = seen.clone();
    let (server, client) = open_with(json!({ "era": "legacy", "expireAt": [1] }), |with| {
        // The first initialize opens the client; the second is the renewal.
        with.fetch =
            panics(move |message| message["method"] == "initialize" && initialize.fetch_add(1, Ordering::SeqCst) == 1);
    })
    .await;
    assert_eq!(call(&client, json!({})).await, status(404.0, None));
    assert_eq!(text_of(call(&client, json!({})).await), "called tool_1 with {}");
    assert_eq!(
        server.sent("initialize").len(),
        2,
        "one that opened and one that renewed"
    );
}

// The places of MAX_ANSWERS = 8 are for answers on their way, and one that panicked is on its way no more.
#[tokio::test]
async fn an_answer_that_panics_gives_its_place_back() {
    let answers = Arc::new(AtomicUsize::new(0));
    let sent = answers.clone();
    let (server, client) = open_with(json!({ "sse": true, "pingClient": true }), |with| {
        with.fetch = panics(move |message| message["id"] == "ping-1" && sent.fetch_add(1, Ordering::SeqCst) < 8);
    })
    .await;
    for n in 1..=9 {
        assert_eq!(text_of(call(&client, json!({})).await), "called tool_1 with {}");
        wait_for("the answer to be tried", || answers.load(Ordering::SeqCst) == n).await;
    }
    wait_for("the ninth answer at the server", || {
        answer_to(&server, "ping-1").is_some()
    })
    .await;
}

// A callback that throws changes nothing (reporter in mcp-client.js).
#[tokio::test]
async fn a_report_that_panics_changes_no_call() {
    let (_server, client) = open_with(json!({}), |with| {
        with.on_activity = Some(Arc::new(|_: &Report| panic!("a panic of the test: no report")));
    })
    .await;
    assert_eq!(text_of(call(&client, json!({})).await), "called tool_1 with {}");
}

// The terminal of a process whose input holds one Ctrl-C, and the Ctrl-C that it passed on to the process.
#[derive(Default)]
struct Typed {
    interrupts: AtomicUsize,
}

struct OneCtrlC(bool);

impl Keys for OneCtrlC {
    fn next(&mut self) -> Boxed<'_, std::io::Result<Cleared>> {
        Box::pin(async move {
            if std::mem::replace(&mut self.0, true) {
                std::future::pending::<()>().await;
            }
            Ok(Cleared::from("\u{3}".to_owned()))
        })
    }
    fn end(&mut self) -> Vec<Cleared> {
        Vec::new()
    }
}

impl Console for Typed {
    fn is_terminal(&self) -> bool {
        true
    }
    fn raw(&self) -> std::io::Result<Box<dyn std::any::Any + Send>> {
        Ok(Box::new(()))
    }
    fn keys(&self) -> std::io::Result<Box<dyn Keys>> {
        Ok(Box::new(OneCtrlC(false)))
    }
    fn write(&self, _: &str) {}
    fn interrupt(&self) {
        self.interrupts.fetch_add(1, Ordering::SeqCst);
    }
    fn hung_up(&self) -> Boxed<'_, ()> {
        Box::pin(std::future::pending())
    }
}

#[tokio::test]
async fn the_headers_of_a_cancel_are_made_inside_the_scope_of_the_call() {
    let console = Arc::new(Typed::default());
    let terminal = Arc::new(Terminal::with(console.clone()));
    let asks = Arc::new(AtomicBool::new(false));
    let answered = Arc::new(Mutex::new(Vec::new()));
    let made: Headers = {
        let (terminal, asks, answered) = (terminal.clone(), asks.clone(), answered.clone());
        Arc::new(move || {
            let (terminal, asks, answered) = (terminal.clone(), asks.clone(), answered.clone());
            Box::pin(async move {
                // As a login that is renewed with a store that is locked: a question before the headers are there.
                if asks.load(Ordering::SeqCst) {
                    let (_keep, stop) = watch::channel(false);
                    let answer = terminal.ask_alone("passphrase: ", stop).await;
                    let cancelled = matches!(answer, ksp_base::traits::Typed::Cancelled);
                    answered.lock().unwrap().push(cancelled);
                }
                Ok(vec![("authorization".to_owned(), AUTH.to_owned())])
            })
        })
    };
    let given = json!({ "era": "legacy", "slowCallMs": 60000 });
    let (server, client) = open_with(given, |options| options.headers = made).await;
    let (stopper, stopped) = stop();
    let with = CallOptions {
        stop: Some(stopped),
        ..within(60000)
    };
    let no_arguments = Map::new();
    let work = Box::pin(async {
        let (pending, ()) = tokio::join!(client_call(&client, &no_arguments, with), async {
            wait_for("the call to arrive", || server.calls().len() == 1).await;
            asks.store(true, Ordering::SeqCst);
            stopper.send_replace(true);
        });
        assert_eq!(pending, Outcome::TimedOut);
        wait_for("the question of the cancel", || !answered.lock().unwrap().is_empty()).await;
    });
    terminal.ctrl_c_cancels(None, None, work).await;
    assert_eq!(*answered.lock().unwrap(), [true]);
    // The Ctrl-C cancelled the question and nothing else.
    assert_eq!(console.interrupts.load(Ordering::SeqCst), 0);
}

// Makes one call inside the scope of a reconnect. The headers of the second request of that call ask a question, as a
// login that is renewed with a locked store does; the first is the call itself. The request is sent by a task that the
// call began, so the Ctrl-C typed there cancels the question and nothing else only if that task counts for the scope.
async fn asked_in_the_second_request(given: Value) {
    let console = Arc::new(Typed::default());
    let terminal = Arc::new(Terminal::with(console.clone()));
    // Not counted before the call: connecting makes requests of its own.
    let requests = Arc::new(AtomicUsize::new(100));
    let answered = Arc::new(Mutex::new(Vec::new()));
    let made: Headers = {
        let (terminal, requests, answered) = (terminal.clone(), requests.clone(), answered.clone());
        Arc::new(move || {
            let (terminal, requests, answered) = (terminal.clone(), requests.clone(), answered.clone());
            Box::pin(async move {
                if requests.fetch_add(1, Ordering::SeqCst) == 1 {
                    let (_keep, stop) = watch::channel(false);
                    let answer = terminal.ask_alone("passphrase: ", stop).await;
                    let cancelled = matches!(answer, ksp_base::traits::Typed::Cancelled);
                    answered.lock().unwrap().push(cancelled);
                }
                Ok(vec![("authorization".to_owned(), AUTH.to_owned())])
            })
        })
    };
    let (_server, client) = open_with(given, |options| options.headers = made).await;
    requests.store(0, Ordering::SeqCst);
    let work = Box::pin(async {
        client.call_tool("tool_1", &Map::new(), within(20000)).await;
        wait_for("the question", || !answered.lock().unwrap().is_empty()).await;
    });
    terminal.ctrl_c_cancels(None, None, work).await;
    assert_eq!(*answered.lock().unwrap(), [true]);
    assert_eq!(console.interrupts.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn the_headers_of_an_answer_to_the_server_are_made_inside_the_scope_of_the_call() {
    asked_in_the_second_request(json!({ "era": "legacy", "sse": true, "pingClient": true })).await;
}

#[tokio::test]
async fn the_headers_of_a_session_renewal_are_made_inside_the_scope_of_the_call() {
    asked_in_the_second_request(json!({ "era": "legacy", "expireAt": [1] })).await;
}
