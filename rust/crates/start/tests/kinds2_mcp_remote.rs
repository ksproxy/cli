//! test/mcp-start.test.js, the cases with remote servers. The servers are on 127.0.0.1: the HTTP stand-in of
//! ksp-mcpkind, and a small one of this file where the answers or the paths are its own.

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

use std::sync::{Arc, Mutex};

use ksp_base::{js, paths};
use serde_json::{Value, json};

use mcp::*;
use mcp_http::McpHttp;
use said_support::*;

const GET: &str = "get_issue";

fn issue() -> Value {
    json!({"issue_key": "SHOP-1"})
}

fn got_issue() -> (bool, String) {
    done("called get_issue with {\"issue_key\":\"SHOP-1\"}")
}

#[tokio::test(flavor = "multi_thread")]
async fn a_remote_server_in_each_era_the_token_sent_in_a_header_only_and_hidden_in_every_answer() {
    let world = mcp_world();
    let modern = McpHttp::new(json!({"tools": tools()})).await;
    let legacy = McpHttp::new(json!({"tools": tools(), "era": "legacy", "sse": true})).await;
    let remote = |name: &str, server: &McpHttp| json!({"name": name, "url": server.url, "login": "token", "tokenEnv": SECRET_VAR, "allow": [GET]});
    inventory(&world, &json!({"mcp": [remote("rm", &modern), remote("rl", &legacy)]}));
    let started = start(&world);
    started.ready().await;
    let env = &world.env;
    let err = started.err.text();
    assert_eq!(
        openings_of(env, "rm"),
        [format!("{}, token from {SECRET_VAR}", modern.url)]
    );
    assert!(!rows(&err).iter().any(|row| row.starts_with("mcp rm OPENING")), "{err}");
    for name in ["rm", "rl"] {
        let up = format!("mcp UP {name}");
        let row = rows(&err).into_iter().find(|row| row.starts_with(&up));
        assert!(row.is_some_and(|row| row.ends_with(" 1 of 3 tools")), "{err}");
        assert_eq!(mcp_call(env, name, GET, issue()).await, got_issue());
        let refused = format!("REFUSED (mcp {name}): no rule allows delete_issue. Allowed: get_issue");
        assert_eq!(mcp_call(env, name, "delete_issue", issue()).await, (true, refused));
        // The whole header value is hidden, the word Bearer with the token.
        let echo = json!({"issue_key": "SHOP-1", "standIn": {"echoAuth": true}});
        let hidden = failed("the MCP server answered with an error: the credential [hidden] is refused");
        assert_eq!(mcp_call(env, name, GET, echo).await, hidden);
        let busy = json!({"issue_key": "SHOP-1", "standIn": {"status": 503, "retryAfter": "7"}});
        let later = failed("the MCP server answered HTTP 503, retry after 7 seconds");
        assert_eq!(mcp_call(env, name, GET, busy).await, later);
    }
    for server in [&modern, &legacy] {
        let posts = server.posts();
        assert!(!posts.is_empty());
        for (headers, message) in &posts {
            assert_eq!(headers.get("authorization"), Some(&format!("Bearer {SECRET}")));
            if message["method"] == "tools/call" {
                assert_ne!(
                    message["params"]["name"], "delete_issue",
                    "a refused call never reaches the server"
                );
            }
        }
    }
    let requests = legacy.requests();
    assert!(requests.iter().any(|r| r.header("mcp-session-id") == Some("session-1")));

    let (out, err) = stop(started).await;
    let requests = legacy.requests();
    assert!(
        requests.iter().any(|r| r.method == "DELETE"),
        "the legacy session is ended at close"
    );
    assert!(!format!("{out}{err}").contains(SECRET), "not in the terminal");
    assert!(!audit(env).contains(SECRET), "not in the log");
    for (name, text) in files_under(&paths::state_dir(env).expect("the state")) {
        assert!(!text.contains(SECRET), "{name}");
    }
}

// The stand-in listens on 127.0.0.1; 0.0.0.0 reaches it by a name that is not one of the loopback names, so that
// nothing leaves this machine. The JavaScript writes [::ffff:127.0.0.1], which a machine without IPv6 cannot reach.
#[tokio::test(flavor = "multi_thread")]
async fn a_remote_server_over_plain_http_to_another_host_start_says_nothing_about_it() {
    let world = mcp_world();
    let server = McpHttp::new(json!({"tools": tools()})).await;
    let url = server.url.replace("//127.0.0.1:", "//0.0.0.0:");
    let slow_rule = json!({"tool": "add_comment", "arguments": {"body": "regex((a+)+)"}});
    inventory(
        &world,
        &json!({"mcp": [{"name": "far", "url": url, "allow": [GET, slow_rule]},
            {"name": "near", "url": server.url, "allow": [GET]}]}),
    );
    let started = start(&world);
    started.ready().await;
    let err = started.err.text();
    let lines = rows(&err);
    let at = |row: &str| lines.iter().position(|line| line == row);
    let slow = "mcp WARN far allow[1].arguments.body: this pattern can be very slow on some inputs";
    let ruled = at(slow).expect("the warning");
    let opened = openings_of(&world.env, "far");
    let ends = |text: &String| text.starts_with("http://0.0.0.0:") && text.ends_with("/mcp, no login");
    assert!(opened.len() == 1 && opened.iter().all(ends), "{opened:?}");
    assert!(at("mcp UP far 2 of 3 tools").is_some_and(|up| up > ruled), "{err}");
    assert!(at("mcp UP near 1 of 3 tools").is_some(), "{err}");
    assert!(!err.contains("plain http"), "{err}");
    assert_eq!(mcp_call(&world.env, "far", GET, issue()).await, got_issue());
    stop(started).await;
}

/// A server of the modern era on 127.0.0.1: it serves /mcp and paths under /m/, where the answer of a call is what
/// `steer` says, and it says the path of any other request.
async fn small(tools: Value, steer: Arc<Mutex<Value>>) -> http::Server {
    http::Server::new(move |request, steps| {
        let say = |status: u16, kind: &str, body: &str| {
            for step in http::reply(status, &[("content-type", kind)], body) {
                steps.send(step).ok();
            }
        };
        if !request.path.starts_with("/mcp") && !request.path.starts_with("/m/") {
            return say(200, "text/plain", &format!("you asked {}", request.path));
        }
        let message = js::parse(&request.body).unwrap_or(Value::Null);
        if message.get("id").is_none() {
            return say(202, "text/plain", "");
        }
        let id = message["id"].clone();
        let answer = |key: &str, mut value: Value| {
            if key == "result" {
                value["resultType"] = "complete".into();
            }
            let mut body = json!({"jsonrpc": "2.0", "id": id});
            body[key] = value;
            say(200, "application/json", &js::stringify(&body));
        };
        match message["method"].as_str().unwrap_or_default() {
            "server/discover" => answer(
                "result",
                json!({"supportedVersions": ["2026-07-28"], "capabilities": {"tools": {}},
                    "serverInfo": {"name": "small", "version": "1.0.0"}}),
            ),
            "tools/list" => answer("result", json!({"tools": tools})),
            "tools/call" => {
                let steer = steer.lock().expect("steer").clone();
                if let Some(text) = steer["rpcError"].as_str() {
                    answer("error", json!({"code": -32602, "message": text}));
                } else if let Some(given) = steer["callAnswer"].get("result") {
                    answer("result", given.clone());
                } else {
                    let called = format!("called {}", js::to_text(&message["params"]["name"]));
                    answer("result", json!({"content": [{"type": "text", "text": called}]}));
                }
            }
            _ => answer("error", json!({"code": -32601, "message": "Method not found"})),
        }
    })
    .await
}

// A path secret (http and mcp) and a query secret (mcp) in the address of a target: start, list_targets and a call show
// them nowhere.
#[tokio::test(flavor = "multi_thread")]
async fn a_secret_in_the_path_or_the_query_of_an_address_reaches_no_file_log_terminal_or_answer() {
    let (path_marker, query_marker) = ("ghp_MARKERpath123456", "MARKERquery1234567");
    let world = mcp_world();
    let server = small(tools(), Arc::default()).await;
    let base = &server.base;
    let url = format!("{base}/m/{path_marker}/mcp?code={query_marker}&tools=all");
    inventory(
        &world,
        &json!({"mcp": [{"name": "rm", "url": url, "allow": [GET]}],
            "http": [{"name": "hh", "baseUrl": format!("{base}/h/{path_marker}"), "description": "an http service",
                "allow": ["GET /ping"]}]}),
    );
    let started = start(&world);
    started.ready().await;
    let env = &world.env;
    let kinds = kinds_with(Vec::new());
    let (_, listed) = call(env, &kinds, "list_targets", json!({})).await;
    let mut shown = vec![listed, mcp_call(env, "rm", GET, issue()).await.1];
    let args = json!({"target": "hh", "method": "GET", "path": "/ping"});
    let (bad, reply) = call(env, &kinds, "http_request", args).await;
    assert!(!bad, "{reply}");
    shown.push(reply);
    let seen: Vec<String> = server.got().iter().map(|r| r.path.clone()).collect();
    let pinged = format!("/h/{path_marker}/ping");
    assert!(seen.contains(&pinged), "the http call is sent as written: {seen:?}");
    assert!(
        seen.iter().any(|path| path.contains(query_marker)),
        "the mcp query is sent as written"
    );
    // The files while the session runs, and again after the stop.
    let state = paths::state_dir(env).expect("the state");
    let files = files_under(&state);
    for name in ["AGENT.md", "mcp-tools.json"] {
        assert!(files.iter().any(|(file, _)| file.ends_with(name)), "{name}");
    }
    shown.extend(files.into_iter().map(|(_, text)| text));
    let (out, err) = stop(started).await;
    shown.extend([out, err, audit(env)]);
    shown.extend(files_under(&state).into_iter().map(|(_, text)| text));
    for text in &shown {
        for marker in [path_marker, query_marker] {
            assert!(!text.contains(marker), "{marker} in: {text:.200}");
        }
    }
    assert!(
        shown.iter().any(|text| text.contains("/[hidden]")),
        "the path is shown hidden"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_secret_its_json_form_and_the_base64_of_basic_auth_across_a_clip_edge_reach_no_answer_or_description() {
    // A quote and a backslash, so that JSON writes the secret otherwise.
    let quoted = "Qu0t3d\"mcp\\start-value-0123";
    let written = js::stringify(&quoted.into());
    let escaped = written[1..written.len() - 1].to_owned();
    let user = "someone@example.com";
    let basic = js::base64_encode(format!("{user}:{quoted}").as_bytes());
    let forms = [quoted, escaped.as_str(), basic.as_str()];
    // A clip keeps 999 characters and adds an ellipsis: `before` characters of a form fall before the cut.
    let pad = |before: usize| "x".repeat(999 - before);
    let link = |before: usize, form: &str| {
        let uri = format!("https://shop.example.com/?q={}{form}", &pad(before)[28..]);
        json!({"result": {"content": [{"type": "resource_link", "uri": uri}]}})
    };
    let described = |form: &str| format!("{}{form} end", "d".repeat(995));

    let mut world = mcp_world();
    world.env.insert("MCP_TEST_QUOTED".into(), quoted.into());
    world.env.insert("MCP_TEST_USER".into(), user.into());
    let local = stand_in(
        &world,
        json!({"secretVar": "TOKEN_OF_SERVER", "tools": [
            {"name": GET, "description": described("@SECRET@"), "inputSchema": issue_schema(json!({}))},
            {"name": "add_comment", "description": described(&escaped),
                "inputSchema": issue_schema(json!({"body": {"type": "string"}}))}]}),
    );
    let steer = Arc::new(Mutex::new(Value::Null));
    let remote_tools = json!([{"name": GET, "description": described(&basic), "inputSchema": issue_schema(json!({}))}]);
    let remote = small(remote_tools, steer.clone()).await;
    inventory(
        &world,
        &json!({"mcp": [
            mcp_target("loc", &local, json!({"env": {"TOKEN_OF_SERVER": {"fromEnv": "MCP_TEST_QUOTED"}}})),
            {"name": "rem", "url": format!("{}/mcp", remote.base), "login": "basic", "userEnv": "MCP_TEST_USER",
                "tokenEnv": "MCP_TEST_QUOTED", "allow": [GET]}]}),
    );
    let started = start(&world);
    started.ready().await;
    let env = &world.env;
    let mut answers = Vec::new();
    // The local server writes the secret where the call asks, so the agent moves the cut along it.
    for before in [4, 12] {
        let error = json!({"issue_key": "A-1", "standIn": {"rpcError": format!("{}@SECRET@ end", pad(before))}});
        answers.push(mcp_call(env, "loc", GET, error).await.1);
        let linked = json!({"issue_key": "A-1", "standIn": {"callAnswer": link(before, "@SECRET@")}});
        answers.push(mcp_call(env, "loc", GET, linked).await.1);
    }
    // The remote server does the same with each of the three forms.
    for form in forms {
        for before in [4, 12] {
            for how in [
                json!({"rpcError": format!("{}{form} end", pad(before))}),
                json!({"callAnswer": link(before, form)}),
            ] {
                *steer.lock().expect("steer") = how;
                answers.push(mcp_call(env, "rem", GET, json!({"issue_key": "A-1"})).await.1);
            }
        }
    }
    assert_eq!(answers.len(), 16);
    for answer in &answers {
        let end: String = answer.chars().skip(answer.chars().count().saturating_sub(50)).collect();
        for form in forms {
            assert!(!answer.contains(&form[..4]), "{end}");
        }
        assert!(answer.contains("[hid"), "{end}");
    }
    let tools = session_json(env, "mcp-tools.json");
    let descriptions: Vec<String> = tools["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .map(|t| js::to_text(&t["definition"]["description"]))
        .collect();
    let want = |name: &str| format!("[from the MCP server \"{name}\"] {}[hid…", "d".repeat(995));
    assert_eq!(descriptions, [want("loc"), want("loc"), want("rem")]);
    let (out, err) = stop(started).await;
    for form in forms {
        assert!(!format!("{out}{err}").contains(&form[..4]), "not in the terminal");
        assert!(!audit(env).contains(&form[..4]), "not in the log");
    }
}
