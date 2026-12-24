//! The cases of test/mcp-client.test.js: the client engine over stdio against the stand-in server.

mod common;

use common::*;
use ksp_base::traits::Stop;
use ksp_mcpkind::client::{
    CallOptions, Client, ConnectError, End, MAX_LIST_BYTES, MAX_TOOLS, Outcome, StdioOptions, WaitOptions,
    connect_stdio,
};
use ksp_mcpkind::client::{Report, ReportKind};
use serde_json::{Map, Value, json};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::watch;

const SECRET: &str = "mcp-S3CR3T-stderr-7c2d-unmistakable";

fn options(server: &StandIn) -> StdioOptions {
    StdioOptions {
        limit: Duration::from_secs(20),
        ..StdioOptions::new(server.argv.clone(), env(), server.dir.path())
    }
}

async fn open(given: Value) -> (StandIn, Client) {
    let server = StandIn::new(given);
    let client = connect_stdio(options(&server)).await.expect("a client");
    (server, client)
}

async fn refused(given: StdioOptions) -> ConnectError {
    match connect_stdio(given).await {
        Ok(_) => panic!("the server started"),
        Err(error) => error,
    }
}

fn within(ms: u64) -> CallOptions {
    CallOptions {
        timeout: Some(Duration::from_millis(ms)),
        ..CallOptions::default()
    }
}

fn object(value: Value) -> Map<String, Value> {
    value.as_object().cloned().unwrap_or_default()
}

async fn call(client: &Client, tool: &str, args: Value) -> Outcome {
    client.call_tool(tool, &object(args), within(20000)).await
}

/// The result and whether it was cut.
fn result(outcome: Outcome) -> (Value, bool) {
    match outcome {
        Outcome::Result { result, truncated, .. } => (result, truncated),
        other => panic!("no result: {other:?}"),
    }
}

async fn first_text(client: &Client, tool: &str, args: Value) -> String {
    result(call(client, tool, args).await).0["content"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn rpc(code: Option<f64>, message: &str) -> Outcome {
    Outcome::Rpc {
        code,
        message: message.to_owned(),
    }
}

fn exited(code: i32) -> End {
    End {
        code: Some(code),
        signal: None,
    }
}

fn signalled(signal: &str) -> End {
    End {
        code: None,
        signal: Some(signal.to_owned()),
    }
}

async fn ping(client: &Client) -> &'static str {
    client.health(WaitOptions::default()).await.state
}

async fn list_error(client: &Client) -> String {
    match client.list_tools(WaitOptions::default()).await {
        Ok(_) => panic!("a list"),
        Err(error) => error.message,
    }
}

async fn tool_names(client: &Client) -> (Vec<String>, bool) {
    let listed = client.list_tools(WaitOptions::default()).await.expect("a list");
    let names = listed
        .tools
        .iter()
        .map(|tool| tool["name"].as_str().unwrap().to_owned())
        .collect();
    (names, listed.capped)
}

fn a_stop() -> (watch::Sender<bool>, Stop) {
    watch::channel(false)
}

#[tokio::test]
async fn modern_initialize_is_refused_and_server_discover_finds_the_era() {
    let server = StandIn::new(json!({ "serverInfo": { "name": "shop-tools", "version": "2.0.0" } }));
    let client = connect_stdio(StdioOptions::new(server.argv.clone(), env(), server.dir.path()))
        .await
        .unwrap();
    assert_eq!(client.era(), "2026-07-28");
    assert_eq!((client.server_name(), client.server_version()), ("shop-tools", "2.0.0"));
    let listed = client.list_tools(WaitOptions::default()).await.unwrap();
    assert!(!listed.capped);
    let tool = |n: u32| {
        json!({ "name": format!("tool_{n}"), "description": format!("Tool number {n}"),
            "inputSchema": { "type": "object", "properties": { "key": { "type": "string" } } } })
    };
    assert_eq!(listed.tools, [tool(1), tool(2), tool(3)]);
    let options = CallOptions {
        max_bytes: 1000,
        ..within(10000)
    };
    let (got, truncated) = result(
        client
            .call_tool("tool_2", &object(json!({ "key": "SHOP-1" })), options)
            .await,
    );
    let content = text_result("called tool_2 with {\"key\":\"SHOP-1\"}");
    assert_eq!(
        got,
        json!({ "content": content, "isError": false, "resultType": "complete" })
    );
    assert!(!truncated);
    assert_eq!(ping(&client).await, "up");
    assert_eq!(client.close().await, exited(0));

    let got = server.got();
    assert_eq!(
        server.methods(),
        [
            "initialize",
            "server/discover",
            "tools/list",
            "tools/call",
            "server/discover"
        ]
    );
    let info = json!({ "name": "ksproxy", "version": env!("CARGO_PKG_VERSION") });
    assert_eq!(
        got[0]["params"],
        json!({ "protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": info })
    );
    assert_eq!(
        got[1]["params"]["_meta"],
        json!({ "io.modelcontextprotocol/protocolVersion": "2026-07-28", "io.modelcontextprotocol/clientInfo": info,
            "io.modelcontextprotocol/clientCapabilities": {} })
    );
    for message in &got[1..] {
        assert_eq!(
            message["params"]["_meta"]["io.modelcontextprotocol/protocolVersion"],
            "2026-07-28"
        );
    }
    assert_eq!(got[3]["params"]["arguments"], json!({ "key": "SHOP-1" }));
    let ids: Vec<&Value> = got.iter().map(|m| &m["id"]).collect();
    assert_eq!(ids, [&json!(1), &json!(2), &json!(3), &json!(4), &json!(5)]);
}

#[tokio::test]
async fn modern_each_error_to_initialize_leads_to_server_discover() {
    for error in ["method-not-found", "unsupported-version"] {
        let (server, client) = open(json!({ "initializeError": error })).await;
        assert_eq!(client.era(), "2026-07-28", "{error}");
        assert_eq!(server.methods(), ["initialize", "server/discover"], "{error}");
    }
}

#[tokio::test]
async fn legacy_initialize_gives_the_era_and_nothing_unknown_is_sent() {
    let (server, client) = open(json!({ "era": "legacy", "unknownMethod": "exit" })).await;
    assert_eq!(client.era(), "2025-11-25");
    assert_eq!((client.server_name(), client.server_version()), ("stand-in", "1.0.0"));
    assert_eq!(tool_names(&client).await.0.len(), 3);
    let (got, truncated) = result(call(&client, "tool_1", json!({})).await);
    assert_eq!(
        got,
        json!({ "content": text_result("called tool_1 with {}"), "isError": false })
    );
    assert!(!truncated);
    assert_eq!(ping(&client).await, "up");
    client.close().await;
    assert_eq!(
        server.methods(),
        [
            "initialize",
            "notifications/initialized",
            "tools/list",
            "tools/call",
            "ping"
        ]
    );
    let got = server.got();
    assert!(got[1].get("id").is_none());
    assert!(got.iter().all(|m| m["params"].get("_meta").is_none()));
}

#[tokio::test]
async fn legacy_the_era_is_the_answered_version_and_server_info_is_cleaned_and_clipped() {
    let info = json!({ "name": format!("shop\u{1b}[31m-tools\u{7}{}", "n".repeat(100)), "version": 7 });
    let (_server, client) = open(json!({ "era": "legacy", "version": "2025-06-18", "serverInfo": info })).await;
    assert_eq!(client.era(), "2025-06-18");
    assert_eq!(client.server_name().chars().count(), 64);
    assert!(
        client.server_name().starts_with("shop-toolsnnn"),
        "{}",
        client.server_name()
    );
    assert_eq!(client.server_version(), "");
    let (_server, bare) = open(json!({ "era": "legacy", "serverInfo": "none" })).await;
    assert_eq!((bare.server_name(), bare.server_version()), ("", ""));
}

#[tokio::test]
async fn the_start_fails_for_a_line_that_is_not_json_no_version_or_no_era() {
    for (given, expected) in [
        (
            json!({ "initializeError": "not-json" }),
            "the MCP server sent a line that is not JSON in answer to initialize",
        ),
        (
            json!({ "era": "legacy", "initialize": "no-version" }),
            "the MCP server answered initialize without a protocol version",
        ),
        (
            json!({ "era": "legacy", "initialize": "refuse" }),
            "the MCP server refused server/discover: Server not initialized",
        ),
    ] {
        let server = StandIn::new(given);
        assert_eq!(refused(options(&server)).await.message, expected);
        gone(server.pid().expect("it started")).await;
    }
}

#[tokio::test]
async fn list_tools_reads_every_page_and_passes_each_cursor_back() {
    let (server, client) = open(json!({ "tools": 7, "pageSize": 3 })).await;
    let (names, capped) = tool_names(&client).await;
    assert_eq!(names, (1..=7).map(|n| format!("tool_{n}")).collect::<Vec<_>>());
    assert!(!capped);
    let cursors: Vec<Value> = server
        .sent("tools/list")
        .iter()
        .map(|m| m["params"]["cursor"].clone())
        .collect();
    assert_eq!(cursors, [json!(null), json!("3"), json!("6")]);
}

#[tokio::test]
async fn list_tools_stops_at_max_tools_and_says_when_there_were_more() {
    let (_server, client) = open(json!({ "tools": 2001, "pageSize": 1000 })).await;
    let (names, capped) = tool_names(&client).await;
    assert_eq!(
        (names.len(), names.last().map(String::as_str), capped),
        (MAX_TOOLS, Some("tool_2000"), true)
    );
    let (_server, exact) = open(json!({ "tools": 2000, "pageSize": 1000 })).await;
    let (names, capped) = tool_names(&exact).await;
    assert_eq!((names.len(), capped), (MAX_TOOLS, false));
}

#[tokio::test]
async fn an_empty_page_or_a_cursor_that_is_no_string_ends_the_list() {
    let legacy = |answer: Value| json!({ "era": "legacy", "listAnswer": answer });
    let (_server, empty) = open(legacy(json!({ "result": { "tools": [], "nextCursor": "again" } }))).await;
    assert_eq!(tool_names(&empty).await, (Vec::new(), false));
    let (_server, odd) = open(legacy(
        json!({ "result": { "tools": [{ "name": "a" }], "nextCursor": 5 } }),
    ))
    .await;
    assert_eq!(tool_names(&odd).await, (vec!["a".to_owned()], false));
    let (_server, none) = open(legacy(json!({ "result": { "tools": "many" } }))).await;
    assert_eq!(
        list_error(&none).await,
        "the MCP server answered tools/list without a list of tools"
    );
    let broke = legacy(json!({ "error": { "code": -32603, "message": "it \u{1b}[31mbroke" } }));
    let (_server, refused) = open(broke).await;
    assert_eq!(
        list_error(&refused).await,
        "the MCP server refused tools/list: it broke"
    );
}

#[tokio::test]
async fn a_request_from_the_server_is_answered_and_the_call_goes_on() {
    let given = json!({ "era": "legacy", "askInput": "sampling/createMessage", "pingClient": true });
    let (server, client) = open(given).await;
    assert_eq!(first_text(&client, "tool_1", json!({})).await, "answered after asking");
    let answers: Vec<Value> = server.got().into_iter().filter(|m| m.get("method").is_none()).collect();
    let by_id = |id: &str| answers.iter().find(|m| m["id"] == id).cloned().unwrap();
    assert_eq!(
        by_id("ping-1"),
        json!({ "jsonrpc": "2.0", "id": "ping-1", "result": {} })
    );
    let refusal = by_id("ask-1");
    assert_eq!(refusal["error"]["code"], -32601);
    assert_eq!(
        refusal["error"]["message"],
        "ksproxy does not support requests from an MCP server"
    );
    assert!(server.sent("notifications/cancelled").is_empty());
}

#[tokio::test]
async fn input_required_comes_only_from_a_modern_result_of_that_type() {
    let (_server, client) = open(json!({ "askInput": true })).await;
    assert_eq!(call(&client, "tool_1", json!({})).await, Outcome::InputRequired);
    let answer = json!({ "result": { "resultType": "input_required", "content": [] } });
    let (_server, legacy) = open(json!({ "era": "legacy", "callAnswer": answer })).await;
    let got = result(call(&legacy, "tool_1", json!({})).await);
    assert_eq!(got, (json!({ "resultType": "input_required", "content": [] }), false));
}

#[tokio::test]
async fn notifications_and_what_is_no_message_are_read_and_dropped() {
    let (_server, client) = open(json!({ "notify": true, "image": true, "isError": true })).await;
    let (got, truncated) = result(call(&client, "tool_3", json!({ "key": 1 })).await);
    let data = ksp_base::js::base64_encode(b"not a picture");
    assert_eq!(
        got["content"],
        json!([{ "type": "text", "text": "called tool_3 with {\"key\":1}" }, { "type": "image", "data": data, "mimeType": "image/png" }])
    );
    assert_eq!((got["isError"].clone(), truncated), (json!(true), false));
    assert_eq!(ping(&client).await, "up");
}

#[tokio::test]
async fn errors_are_passed_on_and_an_answer_without_a_result_is_one() {
    let (_server, client) = open(json!({ "rpcError": "no such issue" })).await;
    assert_eq!(
        call(&client, "tool_1", json!({})).await,
        rpc(Some(-32602.0), "no such issue")
    );
    let (_server, odd) = open(json!({ "callAnswer": { "error": { "code": "x", "message": 5 } } })).await;
    assert_eq!(call(&odd, "tool_1", json!({})).await, rpc(None, ""));
    for answer in [
        json!({}),
        json!({ "result": 5 }),
        json!({ "result": [1] }),
        json!({ "error": null }),
    ] {
        let (_server, empty) = open(json!({ "callAnswer": answer })).await;
        let expected = rpc(Some(-32603.0), "the MCP server sent an answer without a result");
        assert_eq!(call(&empty, "tool_1", json!({})).await, expected, "{answer}");
    }
}

#[tokio::test]
async fn max_bytes_cuts_the_text_at_a_character_and_leaves_every_later_part_out() {
    let (_server, client) = open(json!({ "bigAnswer": 5000 })).await;
    let cut_at = |max_bytes: usize| CallOptions {
        max_bytes,
        ..within(20000)
    };
    let (got, truncated) = result(client.call_tool("tool_1", &Map::new(), cut_at(1000)).await);
    assert_eq!(
        (got["content"][0]["text"].as_str().unwrap(), truncated),
        ("x".repeat(1000).as_str(), true)
    );
    let (got, truncated) = result(call(&client, "tool_1", json!({})).await);
    assert_eq!(
        (got["content"][0]["text"].as_str().unwrap().len(), truncated),
        (5000, false)
    );

    let content = json!([
        { "type": "text", "text": "abc" },
        { "type": "image", "data": "AAAA", "mimeType": "image/png" },
        { "type": "text", "text": "défg" },
        { "type": "resource", "resource": { "uri": "file:///a.txt", "text": "hij" } },
        { "type": "resource", "resource": { "uri": "file:///b.bin", "blob": "AAAA" } },
        { "type": "resource", "resource": "odd" },
        { "type": "text", "text": 7 },
        5,
    ]);
    let answer = json!({ "result": { "content": content, "structuredContent": { "a": 1 } } });
    let (_server, parts) = open(json!({ "era": "legacy", "callAnswer": answer })).await;
    let parts = &parts;
    let shared = async |max_bytes: usize| result(parts.call_tool("tool_1", &Map::new(), cut_at(max_bytes)).await);
    let (got, truncated) = shared(5).await;
    let kept = json!([content[0], content[1], { "type": "text", "text": "d" }]);
    assert_eq!(
        (got, truncated),
        (json!({ "content": kept, "structuredContent": { "a": 1 } }), true)
    );
    // The cut is the end of the answer, where the core drops a piece of a secret it cut: no part comes after it.
    let (got, truncated) = shared(9).await;
    let resource = json!({ "type": "resource", "resource": { "uri": "file:///a.txt", "text": "h" } });
    assert_eq!(
        (got["content"].clone(), truncated),
        (json!([content[0], content[1], content[2], resource]), true)
    );
    let (got, truncated) = shared(8).await;
    assert_eq!(
        (got["content"].clone(), truncated),
        (json!([content[0], content[1], content[2]]), true)
    );
    let (got, truncated) = shared(11).await;
    assert_eq!((got["content"].clone(), truncated), (content.clone(), false));
    let answer = json!({ "result": { "structuredContent": { "a": 1 } } });
    let (_server, bare) = open(json!({ "era": "legacy", "callAnswer": answer })).await;
    let got = result(bare.call_tool("tool_1", &Map::new(), cut_at(1)).await);
    assert_eq!(got, (json!({ "structuredContent": { "a": 1 } }), false));
}

async fn cancelled(server: &StandIn, count: usize) -> Vec<Value> {
    wait_for("the cancel", || {
        let cancels = server.sent("notifications/cancelled");
        (cancels.len() >= count).then_some(cancels)
    })
    .await
}

#[tokio::test]
async fn a_line_over_the_limit_is_skipped_and_the_call_in_flight_is_too_large() {
    let server = StandIn::new(json!({}));
    let client = connect_stdio(StdioOptions {
        max_message_bytes: 200_000,
        ..options(&server)
    })
    .await
    .unwrap();
    let outcome = call(&client, "tool_1", json!({ "standIn": { "callLine": "endless" } })).await;
    assert_eq!(outcome, Outcome::TooLarge);
    let first = server.sent("tools/call")[0]["id"].clone();
    assert_eq!(cancelled(&server, 1).await[0]["params"]["requestId"], first);
    assert_eq!(first_text(&client, "tool_2", json!({})).await, "called tool_2 with {}");
}

#[tokio::test]
async fn an_oversize_line_nobody_waits_for_is_dropped_and_a_list_over_the_limit_fails() {
    let server = StandIn::new(json!({ "floodOnPing": 300_000, "era": "legacy" }));
    let client = connect_stdio(StdioOptions {
        max_message_bytes: 200_000,
        ..options(&server)
    })
    .await
    .unwrap();
    assert_eq!(ping(&client).await, "up");
    assert!(!result(call(&client, "tool_1", json!({})).await).1);
    let server = StandIn::new(json!({ "listAnswer": "endless" }));
    let lists = connect_stdio(StdioOptions {
        max_message_bytes: 200_000,
        ..options(&server)
    })
    .await
    .unwrap();
    assert_eq!(
        list_error(&lists).await,
        "the answer of the MCP server to tools/list is larger than 200000 bytes"
    );
}

#[tokio::test]
async fn a_line_that_is_not_json_ends_the_call_and_the_next_one_works() {
    let (server, client) = open(json!({})).await;
    let outcome = call(&client, "tool_1", json!({ "standIn": { "callLine": "not-json" } })).await;
    assert_eq!(
        outcome,
        rpc(Some(-32700.0), "the MCP server sent a line that is not JSON")
    );
    cancelled(&server, 1).await;
    assert!(!result(call(&client, "tool_2", json!({})).await).1);
}

#[tokio::test]
async fn calls_run_one_at_a_time_and_a_ping_does_not_wait() {
    let (server, client) = open(json!({ "slowCallMs": 700 })).await;
    let client = Arc::new(client);
    let start = |tool: &'static str, options: CallOptions| {
        let client = client.clone();
        tokio::spawn(async move { client.call_tool(tool, &Map::new(), options).await })
    };
    let first = start("tool_1", within(20000));
    wait_for("the first call", || {
        (server.sent("tools/call").len() == 1).then_some(())
    })
    .await;
    let second = start("tool_2", within(20000));
    tokio::time::sleep(Duration::from_millis(20)).await;
    let late = start("tool_3", within(50));
    let (send, stop) = a_stop();
    let dropped = start(
        "tool_3",
        CallOptions {
            stop: Some(stop),
            ..within(20000)
        },
    );
    tokio::time::sleep(Duration::from_millis(20)).await;
    send.send(true).unwrap();
    assert_eq!(ping(&client).await, "up");
    assert_eq!(server.sent("tools/call").len(), 1);
    assert_eq!(late.await.unwrap(), Outcome::TimedOut);
    assert_eq!(dropped.await.unwrap(), Outcome::TimedOut);
    assert_eq!(
        result(first.await.unwrap()).0["content"][0]["text"],
        "called tool_1 with {}"
    );
    assert_eq!(
        result(second.await.unwrap()).0["content"][0]["text"],
        "called tool_2 with {}"
    );
    let lines = server.lines();
    let at = |find: &dyn Fn(&Value) -> bool| lines.iter().position(find).unwrap();
    let calls = server.sent("tools/call");
    assert!(at(&|e| e["answered"] == calls[0]["id"]) < at(&|e| e["got"]["id"] == calls[1]["id"]));
    let names: Vec<&Value> = calls.iter().map(|m| &m["params"]["name"]).collect();
    assert_eq!(names, [&json!("tool_1"), &json!("tool_2")]);
    assert!(server.sent("notifications/cancelled").is_empty());
}

// A call whose future is dropped gives up its place: one that waits is never sent, and one that was sent is cancelled
// and holds back nothing.
#[tokio::test]
async fn a_dropped_call_is_cancelled_and_gives_up_its_place() {
    let (server, client) = open(json!({ "slowCallMs": 400 })).await;
    let args = Map::new();
    let short = |ms: u64, tool: &'static str| {
        tokio::time::timeout(Duration::from_millis(ms), client.call_tool(tool, &args, within(20000)))
    };
    // tool_1 is sent and dropped while tool_2, behind it, is dropped before its turn.
    let (first, second, third) = tokio::join!(biased; short(150, "tool_1"), short(20, "tool_2"), async {
        tokio::time::sleep(Duration::from_millis(50)).await;
        client.call_tool("tool_3", &args, within(20000)).await
    });
    assert!(first.is_err() && second.is_err());
    assert_eq!(result(third).0["content"][0]["text"], "called tool_3 with {}");
    let first = server.sent("tools/call")[0]["id"].clone();
    assert_eq!(cancelled(&server, 1).await[0]["params"]["requestId"], first);
    let names: Vec<Value> = server
        .sent("tools/call")
        .iter()
        .map(|m| m["params"]["name"].clone())
        .collect();
    assert_eq!(names, [json!("tool_1"), json!("tool_3")]);
    assert_eq!(cancelled(&server, 1).await.len(), 1);
}

#[tokio::test]
async fn at_the_time_limit_the_call_is_timed_out_and_cancelled() {
    let (server, client) = open(json!({ "slowCallMs": 60000 })).await;
    assert_eq!(
        client.call_tool("tool_1", &Map::new(), within(500)).await,
        Outcome::TimedOut
    );
    let call = server.sent("tools/call")[0]["id"].clone();
    let reason = "ksproxy stopped waiting for the answer";
    assert_eq!(
        cancelled(&server, 1).await[0],
        json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": call, "reason": reason } })
    );
}

#[tokio::test]
async fn a_stop_ends_a_call_as_timed_out_and_a_stop_already_there_sends_nothing() {
    let (server, client) = open(json!({ "slowCallMs": 60000, "era": "legacy" })).await;
    let client = Arc::new(client);
    let (send, stop) = a_stop();
    let running = {
        let (client, options) = (
            client.clone(),
            CallOptions {
                stop: Some(stop.clone()),
                ..within(60000)
            },
        );
        tokio::spawn(async move { client.call_tool("tool_1", &Map::new(), options).await })
    };
    wait_for("the call", || (server.sent("tools/call").len() == 1).then_some(())).await;
    send.send(true).unwrap();
    assert_eq!(running.await.unwrap(), Outcome::TimedOut);
    cancelled(&server, 1).await;
    let stopped = CallOptions {
        stop: Some(stop.clone()),
        ..CallOptions::default()
    };
    assert_eq!(
        client.call_tool("tool_2", &Map::new(), stopped).await,
        Outcome::TimedOut
    );
    let wait = || WaitOptions {
        stop: Some(stop.clone()),
        limit: None,
    };
    assert_eq!(client.health(wait()).await.state, "down");
    let error = client.list_tools(wait()).await.err().unwrap();
    assert_eq!(error.message, "the wait for tools/list was stopped");
    assert_eq!(server.sent("tools/call").len(), 1);
    assert!(server.sent("ping").is_empty());
}

#[tokio::test]
async fn a_ping_answered_with_an_error_shows_the_server_is_there() {
    let (_server, client) = open(json!({ "pingError": true, "era": "legacy" })).await;
    let health = client
        .health(WaitOptions {
            stop: None,
            limit: Some(Duration::from_secs(10)),
        })
        .await;
    assert_eq!((health.state, health.step, health.status), ("up", "ping", None));
}

#[tokio::test]
async fn the_limit_ends_a_slow_start_and_stops_the_program() {
    let server = StandIn::new(json!({ "slowStartMs": 60000 }));
    let error = refused(StdioOptions {
        limit: Duration::from_secs(3),
        ..options(&server)
    })
    .await;
    assert_eq!(error.message, "the MCP server was not ready within 3 seconds");
    assert!(error.timed_out);
    gone(server.pid().expect("it started")).await;
}

#[tokio::test]
async fn a_stop_ends_the_wait_at_start_and_one_already_there_starts_nothing() {
    let server = StandIn::new(json!({ "slowStartMs": 60000 }));
    let (send, stop) = a_stop();
    let starting = tokio::spawn(connect_stdio(StdioOptions {
        stop: Some(stop.clone()),
        ..options(&server)
    }));
    let pid = wait_for("the stand-in", || server.pid()).await;
    assert!(alive(pid));
    send.send(true).unwrap();
    let error = starting.await.unwrap().err().unwrap();
    assert_eq!(error.message, "the start of the MCP server was stopped");
    gone(pid).await;
    let never = StandIn::new(json!({}));
    let error = refused(StdioOptions {
        stop: Some(stop),
        ..options(&never)
    })
    .await;
    assert_eq!(error.message, "the start of the MCP server was stopped");
    assert!(never.lines().is_empty());
}

// A start that is dropped half way leaves no program behind.
#[tokio::test]
async fn a_dropped_start_and_a_dropped_client_end_the_program() {
    let server = StandIn::new(json!({ "slowStartMs": 60000 }));
    let starting = tokio::spawn(connect_stdio(options(&server)));
    let pid = wait_for("the stand-in", || server.pid()).await;
    starting.abort();
    gone(pid).await;
    let (server, client) = open(json!({ "onStdinEnd": "stay", "child": true })).await;
    let child = server.event("child").unwrap()["pid"].as_i64().unwrap() as i32;
    drop(client);
    gone(server.pid().unwrap()).await;
    gone(child).await;
}

#[tokio::test]
async fn a_program_that_cannot_be_started_gives_a_plain_error() {
    let folder = Folder::new();
    let start = |argv: Vec<String>, cwd: String| refused(StdioOptions::new(argv, env(), cwd));
    let missing = folder.file("no-such-server");
    let error = start(vec![missing.clone()], folder.path()).await;
    assert_eq!(
        error.message,
        format!("could not start the MCP server: spawn {missing} ENOENT")
    );
    let error = start(vec![stand_in_program()], folder.file("gone")).await;
    assert_eq!(
        error.message,
        format!("could not start the MCP server: spawn {} ENOENT", stand_in_program())
    );
    let error = start(vec!["bad\0name".to_owned()], folder.path()).await;
    assert!(
        error.message.starts_with("could not start the MCP server: "),
        "{}",
        error.message
    );
}

#[tokio::test]
async fn a_server_that_exits_during_the_start_fails_it_with_its_exit_code() {
    let server = StandIn::new(json!({ "exitAt": 1, "stderrText": "missing JIRA_URL\n" }));
    let error = refused(options(&server)).await;
    assert_eq!(error.message, "the MCP server stopped (exit 3)");
    assert_eq!(error.stderr_tail(5), ["missing JIRA_URL"]);
}

fn ends_of(client: &Client) -> Arc<Mutex<Vec<End>>> {
    let ends = Arc::new(Mutex::new(Vec::new()));
    let told = ends.clone();
    client.on_end(Box::new(move |end: &End| told.lock().unwrap().push(end.clone())));
    ends
}

async fn ended(ends: &Arc<Mutex<Vec<End>>>) -> Vec<End> {
    wait_for("onEnd", || {
        let ends = ends.lock().unwrap().clone();
        (!ends.is_empty()).then_some(ends)
    })
    .await
}

#[tokio::test]
async fn a_server_that_exits_during_a_call_ends_it_and_all_that_follows_sees_the_end() {
    let (_server, client) = open(json!({ "era": "legacy", "exitAt": 2 })).await;
    let ends = ends_of(&client);
    assert_eq!(call(&client, "tool_1", json!({})).await, Outcome::Ended(exited(3)));
    assert_eq!(ended(&ends).await, [exited(3)]);
    assert_eq!(call(&client, "tool_1", json!({})).await, Outcome::Ended(exited(3)));
    assert_eq!(ping(&client).await, "down");
    assert_eq!(list_error(&client).await, "the MCP server stopped (exit 3)");
    assert_eq!(ended(&ends_of(&client)).await, [exited(3)]);
    assert_eq!(client.close().await, exited(3));
}

#[tokio::test]
async fn a_server_that_exits_between_calls_is_seen_by_on_end_and_by_the_next_call() {
    let (_server, client) = open(json!({ "era": "legacy", "exitAfter": 2 })).await;
    let ends = ends_of(&client);
    assert!(!result(call(&client, "tool_1", json!({})).await).1);
    assert_eq!(ended(&ends).await, [exited(3)]);
    assert_eq!(call(&client, "tool_1", json!({})).await, Outcome::Ended(exited(3)));
}

#[tokio::test]
async fn a_write_to_a_server_that_exited_or_closed_its_stdin_never_fails_loud() {
    let (_server, client) = open(json!({ "era": "legacy", "exitAfter": 1 })).await;
    assert_eq!(ended(&ends_of(&client)).await, [exited(3)]);
    let (server, deaf) = open(json!({ "deaf": true })).await;
    assert_eq!(deaf.era(), "2025-11-25");
    // The next write finds no reader, and the server is killed: the answer to it may be the end.
    assert_eq!(ended(&ends_of(&deaf)).await, [signalled("SIGKILL")]);
    assert!(!alive(server.pid().unwrap()));
    assert_eq!(list_error(&deaf).await, "the MCP server stopped (signal SIGKILL)");
}

async fn tail_with(client: &Client, count: usize, wanted: impl Fn(&[String]) -> bool) -> Vec<String> {
    wait_for("the stderr lines", || {
        Some(client.stderr_tail(count)).filter(|lines| wanted(lines))
    })
    .await
}

#[tokio::test]
async fn stderr_tail_gives_the_last_lines_without_controls_and_none_reaches_an_answer() {
    let text = format!(
        "starting\n\u{1b}[31merror:\u{1b}[0m bad\ttoken {SECRET}\r\n\u{1b}]0;title\u{7}bell\u{7} and \u{202e}flip\n\n"
    );
    let (_server, client) = open(json!({ "stderrText": text })).await;
    let lines = tail_with(&client, 2, |tail| tail.len() == 2 && tail[1].contains("flip")).await;
    assert_eq!(
        lines,
        [format!("error: bad token {SECRET}"), "bell and flip".to_owned()]
    );
    assert!(client.stderr_tail(0).is_empty());
    assert_eq!(
        client.stderr_tail(20),
        ["starting".to_owned(), lines[0].clone(), lines[1].clone()]
    );
    let (got, _) = result(call(&client, "tool_1", json!({})).await);
    assert!(!ksp_base::js::stringify(&got).contains(SECRET));
}

#[tokio::test]
async fn stderr_is_kept_in_a_ring_of_64_kib() {
    let given = json!({ "stderrText": format!("{}\n", "a".repeat(99)), "stderrRepeat": 1500 });
    let (_server, client) = open(given).await;
    // 1,500 lines of 100 bytes: the newest 65,536 bytes are the end of one line (35 bytes) and 655 whole lines.
    let whole = |tail: &[String]| tail.len() == 656 && tail[655].len() == 99;
    let tail = tail_with(&client, 2000, whole).await;
    assert_eq!(tail[0], "a".repeat(35));
    assert!(tail[1..].iter().all(|line| *line == "a".repeat(99)));
}

/// The stderr lines of a stand-in that writes `given` and exits at initialize.
async fn failed_tail(given: Value, hidden: &[&str]) -> Vec<String> {
    let server = StandIn::new(given);
    let hidden = Arc::new(std::sync::RwLock::new(hidden.iter().map(|&h| h.to_owned()).collect()));
    refused(StdioOptions {
        hidden,
        ..options(&server)
    })
    .await
    .stderr_tail(5)
}

async fn tail_of(text: &str, hidden: &[&str]) -> Vec<String> {
    failed_tail(json!({ "exitAt": 1, "stderrText": text }), hidden).await
}

/// stderr whose ring of 65,536 bytes starts `cut` bytes into `written`, then a long line of a.
fn ring_text(written: &str, cut: usize) -> (String, String) {
    let filler = 65536 + 10 + cut - (10 + written.len() + 2);
    let last = "a".repeat(filler);
    (format!("{}{written}\n{last}\n", "b".repeat(10)), last)
}

#[tokio::test]
async fn stderr_tail_hides_a_secret_over_lines_and_drops_one_that_was_cut() {
    let secret = "line-one-of-shop-key\nline-two-of-shop-key";
    let written = "line-one-of-shop-key\\nline-two-of-shop-key";
    let hidden = [secret, written];
    assert_eq!(
        tail_of(&format!("bad key: {secret}\nnext\n"), &hidden).await,
        ["bad key: [hidden]", "next"]
    );
    let crlf = "bad key: line-one-of-shop-key\r\nline-two-of-shop-key\r\nnext\r\n";
    assert_eq!(tail_of(crlf, &hidden).await, ["bad key: [hidden]", "next"]);
    let escaped = "bad key: line-one-of-\u{1b}[0mshop-key\nline-two-of-shop-key\n";
    assert_eq!(tail_of(escaped, &hidden).await, ["bad key: [hidden]"]);
    // The ring cuts 15 bytes into the secret, past its first line end.
    let (text, last) = ring_text(secret, 15);
    assert_eq!(tail_of(&text, &hidden).await, [last]);
    // A secret with an escape inside it, cut 15 bytes before its end: cleaning joins the piece, which then goes.
    let (text, last) = ring_text("shop-token-01\u{1b}[0m23456789", 25 - 15);
    assert_eq!(tail_of(&text, &["shop-token-0123456789"]).await, [last]);
    let windows = "line-one-of-shop-key\r\nline-two-of-shop-key";
    let (text, last) = ring_text(windows, 5);
    assert_eq!(tail_of(&text, &[windows]).await, [last]);
    // A character of two bytes cut in two by the ring is looked past.
    let accented = "line-one-é-of-shop\nline-two-of-shop-key";
    let (text, last) = ring_text(accented, "line-one-".len() + 1);
    assert_eq!(tail_of(&text, &[accented]).await, [last]);
    // A server that stops while it writes a secret leaves its start at the end of stderr.
    assert_eq!(
        tail_of("first\nkey: line-one-of-shop-key\nline-tw", &hidden).await,
        ["first", "key: "]
    );
    // A server that stops inside a character of two bytes of a secret.
    let mut bytes = b"first\nt=shop-t".to_vec();
    bytes.push("ö".as_bytes()[0]);
    let given = json!({ "stderrBase64": ksp_base::js::base64_encode(&bytes) });
    assert_eq!(failed_tail(given, &["shop-tökén-0123456789"]).await, ["first", "t="]);
}

#[tokio::test]
async fn close_a_server_that_exits_when_stdin_closes_is_not_signalled() {
    let (server, client) = open(json!({})).await;
    let client = Arc::new(client);
    let closing = {
        let client = client.clone();
        tokio::spawn(async move { client.close().await })
    };
    assert_eq!(client.close().await, exited(0));
    assert_eq!(closing.await.unwrap(), exited(0));
    assert_eq!(call(&client, "tool_1", json!({})).await, Outcome::Ended(exited(0)));
    assert!(server.event("stdin-end").is_some());
    assert!(server.event("signal").is_none());
}

#[tokio::test]
async fn close_a_server_that_stays_gets_sigterm_after_2_seconds() {
    let (server, client) = open(json!({ "onStdinEnd": "stay" })).await;
    let started = Instant::now();
    assert_eq!(client.close().await, signalled("SIGTERM"));
    assert!(
        started.elapsed() >= Duration::from_millis(1900),
        "{:?}",
        started.elapsed()
    );
    assert!(server.event("signal").is_some());
}

#[tokio::test]
async fn close_a_server_that_ignores_sigterm_is_killed_with_its_group() {
    let given = json!({ "onStdinEnd": "stay", "onTerm": "ignore", "child": true, "slowCallMs": 60000 });
    let (server, client) = open(given).await;
    let client = Arc::new(client);
    let child = server.event("child").unwrap()["pid"].as_i64().unwrap() as i32;
    let running = {
        let client = client.clone();
        tokio::spawn(async move { client.call_tool("tool_1", &Map::new(), within(60000)).await })
    };
    wait_for("the call", || (server.sent("tools/call").len() == 1).then_some(())).await;
    let started = Instant::now();
    let closing = {
        let client = client.clone();
        tokio::spawn(async move { client.close().await })
    };
    wait_for("SIGTERM", || server.event("signal")).await;
    assert!(
        alive(server.pid().unwrap()),
        "the stand-in is still running when it is killed"
    );
    assert_eq!(closing.await.unwrap(), signalled("SIGKILL"));
    assert!(
        started.elapsed() >= Duration::from_millis(3900),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(running.await.unwrap(), Outcome::Ended(signalled("SIGKILL")));
    gone(child).await;
}

#[tokio::test]
async fn a_program_left_in_the_group_that_keeps_stdout_open_does_not_hold_the_end_back() {
    let (server, client) = open(json!({ "child": true })).await;
    let child = server.event("child").unwrap()["pid"].as_i64().unwrap() as i32;
    assert_eq!(client.close().await, exited(0));
    gone(child).await;
}

#[tokio::test]
async fn the_program_gets_exactly_the_environment_and_the_folder_it_was_given() {
    let server = StandIn::new(json!({}));
    let env: ksp_base::Env = [("ONLY_HERE", "yes"), ("JIRA_API_KEY_FOR_TEST", SECRET)]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
    let _client = connect_stdio(StdioOptions {
        env,
        ..options(&server)
    })
    .await
    .unwrap();
    let start = server.event("start").unwrap();
    assert_eq!(start["cwd"], server.dir.path());
    // macOS may add __CF_USER_TEXT_ENCODING, and the coverage run a profile name; neither comes from ksproxy.
    let mut keys: Vec<&String> = start["env"].as_object().unwrap().keys().collect();
    keys.retain(|key| *key != "__CF_USER_TEXT_ENCODING" && *key != "LLVM_PROFILE_FILE");
    keys.sort();
    assert_eq!(keys, ["JIRA_API_KEY_FOR_TEST", "ONLY_HERE"]);
    assert_eq!(start["env"]["JIRA_API_KEY_FOR_TEST"], SECRET);
}

#[tokio::test]
async fn each_page_counts_as_received_and_all_pages_take_at_most_max_list_bytes() {
    let (_server, fat) = open(json!({ "era": "legacy", "fatPages": 8 * 1024 * 1024 })).await;
    let expected =
        format!("the list of tools of the MCP server takes more than {MAX_LIST_BYTES} bytes over all its pages");
    assert_eq!(list_error(&fat).await, expected);
    let server = StandIn::new(json!({ "tools": 40, "pageSize": 1 }));
    let small = connect_stdio(StdioOptions {
        max_list_bytes: 2000,
        ..options(&server)
    })
    .await
    .unwrap();
    assert_eq!(
        list_error(&small).await,
        "the list of tools of the MCP server takes more than 2000 bytes over all its pages"
    );
    let pages = server.sent("tools/list").len();
    assert!(pages > 1 && pages < 40, "{pages} pages");
    let server = StandIn::new(json!({ "tools": 40, "pageSize": 1 }));
    let fits = connect_stdio(StdioOptions {
        max_list_bytes: 20000,
        ..options(&server)
    })
    .await
    .unwrap();
    assert_eq!(tool_names(&fits).await.0.len(), 40);
}

#[tokio::test]
async fn a_server_that_asks_without_reading_cannot_grow_the_backlog() {
    let folder = Folder::new();
    let resume = folder.file("resume");
    let (_server, client) = open(json!({ "era": "legacy" })).await;
    let count = 40000;
    let long = || within(120_000);
    let ask = object(json!({ "standIn": { "askFlood": count, "resume": resume } }));
    let (got, _) = result(client.call_tool("tool_1", &ask, long()).await);
    assert_eq!(got["content"][0]["text"], format!("asked {count} times"));
    // The call above was answered after every request, so each request was read and answered or dropped by now.
    std::fs::write(&resume, "").unwrap();
    let asked = object(json!({ "standIn": { "countAnswers": true } }));
    let (got, _) = result(client.call_tool("tool_1", &asked, long()).await);
    let text = got["content"][0]["text"].as_str().unwrap();
    let read: usize = text
        .trim_start_matches("read ")
        .trim_end_matches(" answers")
        .parse()
        .unwrap();
    let line = r#"{"jsonrpc":"2.0","id":"flood","error":{"code":-32601,"message":"ksproxy does not support requests from an MCP server"}}"#.len() + 1;
    // What waited on ksproxy's side (1 MiB), what the pipe and the stand-in's own buffer hold, and one more line.
    assert!(
        read > 0 && read * line <= 1024 * 1024 + 512 * 1024,
        "{read} answers of {line} bytes"
    );
    assert!(read < count, "answers were dropped");
}

#[tokio::test]
async fn a_hidden_text_is_hidden_before_the_engine_clips_a_server_text() {
    let secret = "S3cr3t\tmcp-engine-value-0451";
    let hidden = Arc::new(std::sync::RwLock::new(vec![secret.to_owned()]));
    // The error text keeps 299 units of the message: 5 of the secret would fall before that cut.
    let message = format!("{}{secret} and the rest", "x".repeat(294));
    let given = json!({
        "era": "legacy", "listAnswer": { "error": { "code": -32000, "message": message } },
        "serverInfo": { "name": format!("{}{secret}", "n".repeat(60)), "version": secret },
    });
    let server = StandIn::new(given);
    let client = connect_stdio(StdioOptions {
        hidden: hidden.clone(),
        ..options(&server)
    })
    .await
    .unwrap();
    let expected = format!("the MCP server refused tools/list: {}[hidd…", "x".repeat(294));
    assert_eq!(list_error(&client).await, expected);
    assert_eq!(client.server_name(), format!("{}[hi…", "n".repeat(60)));
    assert_eq!(client.server_version(), "[hidden]");
    // A secret that holds a tab is hidden before the tab becomes a space.
    let server = StandIn::new(json!({ "secretVar": "TOKEN_OF_TEST", "stderrText": "token @SECRET@ seen\n" }));
    let mut env = env();
    env.insert("TOKEN_OF_TEST".to_owned(), secret.to_owned());
    let noisy = connect_stdio(StdioOptions {
        env,
        hidden,
        ..options(&server)
    })
    .await
    .unwrap();
    let line = tail_with(&noisy, 1, |tail| !tail.is_empty()).await;
    assert_eq!(line, ["token [hidden] seen"]);
}

// test/mcp-activity.test.js, the cases over stdio.

type Seen = Arc<Mutex<Vec<Report>>>;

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

/// The reports without the time, which varies.
fn shape(seen: &Seen) -> Vec<(String, Option<String>, Option<u16>, ReportKind)> {
    let seen = seen.lock().unwrap();
    seen.iter()
        .map(|r| (r.step.clone(), r.tool.clone(), r.status, r.outcome.clone()))
        .collect()
}

fn report(step: &str, tool: Option<&str>, outcome: ReportKind) -> (String, Option<String>, Option<u16>, ReportKind) {
    (step.to_owned(), tool.map(str::to_owned), None, outcome)
}

async fn recorded(given: Value, change: impl FnOnce(&mut StdioOptions)) -> (StandIn, Client, Seen) {
    let server = StandIn::new(given);
    let (seen, on_activity) = recorder();
    let mut with = StdioOptions {
        on_activity,
        ..options(&server)
    };
    change(&mut with);
    let client = connect_stdio(with).await.expect("a client");
    (server, client, seen)
}

#[tokio::test]
async fn activity_each_request_is_reported_with_no_http_status() {
    let (_server, client, seen) = recorded(json!({}), |_| {}).await;
    tool_names(&client).await;
    call(&client, "tool_1", json!({})).await;
    ping(&client).await;
    assert_eq!(
        shape(&seen),
        [
            report("initialize", None, ReportKind::Rpc(Some(-32601.0))),
            report("server/discover", None, ReportKind::Answered),
            report("tools/list", None, ReportKind::Tools(3)),
            report("tools/call", Some("tool_1"), ReportKind::Answered),
            report("server/discover", None, ReportKind::Answered),
        ]
    );
    let (_server, _client, older) = recorded(json!({ "era": "legacy" }), |_| {}).await;
    assert_eq!(shape(&older), [report("initialize", None, ReportKind::Answered)]);
}

#[tokio::test]
async fn activity_too_large_out_of_time_stopped_and_ended() {
    let last = |seen: &Seen| shape(seen).pop().unwrap();
    let (_server, big, seen) = recorded(json!({}), |with| with.max_message_bytes = 200_000).await;
    call(&big, "tool_1", json!({ "standIn": { "callLine": "endless" } })).await;
    assert_eq!(last(&seen), report("tools/call", Some("tool_1"), ReportKind::TooLarge));
    let (server, slow, seen) = recorded(json!({ "slowCallMs": 60000 }), |_| {}).await;
    slow.call_tool("tool_1", &Map::new(), within(150)).await;
    assert_eq!(
        last(&seen),
        report("tools/call", Some("tool_1"), ReportKind::Timeout(150))
    );
    let (send, stop) = a_stop();
    let args = Map::new();
    let (outcome, ()) = tokio::join!(
        slow.call_tool(
            "tool_1",
            &args,
            CallOptions {
                stop: Some(stop),
                ..within(60000)
            }
        ),
        async {
            wait_for("the call", || (server.sent("tools/call").len() == 2).then_some(())).await;
            send.send(true).unwrap();
        }
    );
    assert_eq!(outcome, Outcome::TimedOut);
    assert_eq!(last(&seen), report("tools/call", Some("tool_1"), ReportKind::None));
    let (_server, ends, seen) = recorded(json!({ "exitAt": 3 }), |_| {}).await;
    call(&ends, "tool_1", json!({})).await;
    assert_eq!(last(&seen), report("tools/call", Some("tool_1"), ReportKind::None));
}

#[tokio::test]
async fn activity_a_slow_start_is_a_timeout_and_a_request_never_sent_reports_nothing() {
    let server = StandIn::new(json!({ "slowStartMs": 60000 }));
    let (seen, on_activity) = recorder();
    let error = refused(StdioOptions {
        limit: Duration::from_millis(200),
        on_activity,
        ..options(&server)
    })
    .await;
    assert_eq!(error.message, "the MCP server was not ready within 0.2 seconds");
    assert_eq!(shape(&seen), [report("initialize", None, ReportKind::Timeout(200))]);

    let (server, client, seen) = recorded(json!({ "slowCallMs": 60000 }), |_| {}).await;
    let client = Arc::new(client);
    let first = {
        let client = client.clone();
        tokio::spawn(async move { client.call_tool("tool_1", &Map::new(), within(60000)).await })
    };
    wait_for("the call", || (server.sent("tools/call").len() == 1).then_some(())).await;
    assert_eq!(
        client.call_tool("tool_2", &Map::new(), within(100)).await,
        Outcome::TimedOut
    );
    let count = seen.lock().unwrap().len();
    client.close().await;
    first.await.unwrap();
    // The queued call, never sent, reported nothing; the one in flight reports its end.
    assert_eq!(seen.lock().unwrap().len(), count + 1);
}

// Every line of a server is hostile: ids of every type, wrong types everywhere, many at once.
#[tokio::test]
async fn hostile_lines_change_nothing_about_the_answer_of_a_call() {
    let (server, client) = open(json!({ "era": "legacy" })).await;
    let mut lines = String::new();
    let ids = [
        r#""3""#,
        "-1",
        "0",
        "3.5",
        "1e300",
        "18446744073709551616",
        "null",
        "true",
        "[3]",
        r#"{"id":3}"#,
        "-0",
        "999999",
        r#""""#,
    ];
    for id in ids {
        lines.push_str(&format!(
            "{{\"jsonrpc\":\"2.0\",\"id\":{id},\"result\":{{\"content\":\"forged\"}}}}\n"
        ));
        lines.push_str(&format!("{{\"id\":{id},\"error\":{{\"message\":\"forged\"}}}}\n"));
    }
    for line in [
        r#"{"method":5,"id":999999}"#,
        r#"{"method":"ping","id":null}"#,
        r#"{"method":"ping","id":[1]}"#,
        r#"{"method":"ping","id":{}}"#,
        r#"{"method":{"a":1}}"#,
        r#"{"id":999,"result":null}"#,
        "[]",
        "\"text\"",
        "-1",
        "false",
        "{}",
        "  ",
        "\u{feff}",
        r#"{"__proto__":{"id":3},"result":{}}"#,
    ] {
        lines.push_str(line);
        lines.push('\n');
    }
    lines.push_str(&"{\"method\":\"notifications/message\"}\n".repeat(20_000));
    // Requests of the server with ids of both types are answered, each with its own id.
    lines.push_str("{\"method\":\"roots/list\",\"id\":\"a\"}\n{\"method\":\"ping\",\"id\":2.5}\n");
    assert_eq!(
        first_text(&client, "tool_1", json!({ "standIn": { "raw": lines } }))
            .await
            .split(' ')
            .next(),
        Some("called")
    );
    let answers = wait_for("both answers", || {
        let answers: Vec<Value> = server.got().into_iter().filter(|m| m.get("method").is_none()).collect();
        (answers.len() >= 2).then_some(answers)
    })
    .await;
    assert_eq!(answers.len(), 2);
    assert_eq!(
        (answers[0]["id"].clone(), answers[1]["id"].clone()),
        (json!("a"), json!(2.5))
    );
    // A line that is deeper than ksproxy reads, or no JSON at all, ends the call in flight and nothing else.
    for raw in [format!("{}\n", "[".repeat(100_000)), "{\"id\":\u{1}}\n".to_owned()] {
        let outcome = call(&client, "tool_1", json!({ "standIn": { "raw": raw } })).await;
        assert_eq!(
            outcome,
            rpc(Some(-32700.0), "the MCP server sent a line that is not JSON")
        );
        assert!(!result(call(&client, "tool_2", json!({})).await).1);
    }
}

// Many servers are JavaScript and cut a text in the middle of a character: JSON.stringify writes the half as an escape,
// which is read as U+FFFD, as ksproxy would write it. The call must not wait for its time limit.
#[tokio::test]
async fn half_a_surrogate_pair_in_a_line_is_read_as_a_replacement_character() {
    let (_server, client) = open(json!({ "era": "legacy" })).await;
    // The first call has the id 2; this line answers it before the stand-in does.
    let text = r#"cut \ud83d, \udc00 alone, whole \ud83d\ude00, written \\ud800"#;
    let raw = format!("{{\"id\":2,\"result\":{{\"content\":[{{\"type\":\"text\",\"text\":\"{text}\"}}]}}}}\n");
    let got = first_text(&client, "tool_1", json!({ "standIn": { "raw": raw } })).await;
    assert_eq!(got, "cut \u{fffd}, \u{fffd} alone, whole 😀, written \\ud800");
}

#[tokio::test]
async fn the_lines_of_the_requests_open_when_the_server_dies_are_in_the_order_they_were_made() {
    // Only a health check does not wait its turn, so two requests can be open at once. A wrong order would come from
    // a map: many runs, so that it cannot pass by luck.
    for _ in 0..12 {
        let server = StandIn::new(json!({ "era": "legacy", "slowCallMs": 60000, "exitAt": 3 }));
        let seen: Arc<Mutex<Vec<String>>> = Arc::default();
        let into = seen.clone();
        let mut with = options(&server);
        with.on_activity = Some(Arc::new(move |report: &Report| {
            into.lock().unwrap().push(report.step.clone())
        }));
        let client = connect_stdio(with).await.expect("a client");
        let before = seen.lock().unwrap().len();
        tokio::join!(call(&client, "tool_1", json!({})), ping(&client));
        assert_eq!(seen.lock().unwrap()[before..], ["tools/call", "ping"]);
        client.close().await;
    }
}

#[tokio::test]
async fn a_protocol_version_that_is_no_date_is_none() {
    for version in ["latest", "2025-11-2x", "2025/11/25", "2025-11-250"] {
        let server = StandIn::new(json!({ "era": "legacy", "version": version }));
        let error = refused(options(&server)).await;
        assert_eq!(
            error.message, "the MCP server answered initialize without a protocol version",
            "{version}"
        );
    }
}

#[tokio::test]
async fn a_stream_that_another_program_keeps_open_holds_the_end_for_a_moment_only() {
    // The program of the server's group keeps its stdout and its stderr open for 60 seconds.
    let (_server, client) = open(json!({ "era": "legacy", "child": true, "exitAt": 2 })).await;
    let started = Instant::now();
    assert_eq!(call(&client, "tool_1", json!({})).await, Outcome::Ended(exited(3)));
    assert!(started.elapsed() < Duration::from_secs(15), "{:?}", started.elapsed());
}

// A callback that throws changes nothing (reporter in mcp-client.js): the server is heard as before.
#[tokio::test]
async fn a_report_that_panics_leaves_the_server_heard() {
    let server = StandIn::new(json!({}));
    let client = connect_stdio(StdioOptions {
        on_activity: Some(Arc::new(|_: &Report| panic!("a panic of the test: no report"))),
        ..options(&server)
    })
    .await
    .expect("a client");
    assert_eq!(first_text(&client, "tool_1", json!({})).await, "called tool_1 with {}");
    assert_eq!(first_text(&client, "tool_2", json!({})).await, "called tool_2 with {}");
    client.close().await;
}

/// A ksproxy of its own with a list of its programs (`started::open_list`), which this test program is when the test
/// below starts it. Nothing without its variable.
#[tokio::test]
async fn a_ksproxy_with_a_stdio_server() {
    let Ok(folder) = std::env::var("KSP_TEST_LIST") else {
        return;
    };
    let mut own = ksp_base::Env::from_process();
    own.insert("KSPROXY_STATE_DIR".into(), folder.clone());
    let _list = ksp_base::started::open_list(&own).expect("a list");
    let listed = || -> Vec<(String, bool, i64)> {
        let files = std::fs::read_dir(format!("{folder}/started"))
            .into_iter()
            .flatten()
            .flatten();
        files
            .flat_map(|file| {
                let kept = ksp_base::js::parse(&std::fs::read_to_string(file.path()).expect("the list")).expect("JSON");
                kept["programs"].as_array().cloned().unwrap_or_default()
            })
            .map(|one| {
                let program = one["program"].as_str().expect("a program").to_owned();
                (program, one["group"] == true, one["pid"].as_i64().expect("a pid"))
            })
            .collect()
    };
    let (server, client) = open(json!({})).await;
    let name = std::path::Path::new(&server.argv[0])
        .file_name()
        .expect("a name")
        .to_string_lossy()
        .into_owned();
    let pid = i64::from(server.pid().expect("it started"));
    assert_eq!(listed(), [(name, true, pid)]);
    client.close().await;
    assert_eq!(listed(), []);
    println!("listed and forgotten");
}

// test/started.test.js, the MCP half of "a stream of a service tunnel and a stdio MCP server are listed while they run".
#[tokio::test]
async fn a_stdio_server_is_in_the_list_of_programs_while_it_runs() {
    let folder = Folder::new();
    let mut env = ksp_base::Env::from_process();
    env.insert("KSP_TEST_LIST".into(), folder.path().to_owned());
    let own = std::env::current_exe().expect("this program");
    let words = ["--exact", "a_ksproxy_with_a_stdio_server", "--nocapture"];
    let ran = ksp_base::exec::run(
        own.to_str().expect("UTF-8"),
        &words,
        ksp_base::exec::Options::new(&env),
    )
    .await;
    let said = String::from_utf8_lossy(&ran.stdout);
    assert_eq!(ran.exit_code, Some(0), "{said}");
    assert!(said.contains("listed and forgotten"), "{said}");
}
