//! test/mcp-start.test.js, the cases whose servers are commands: a start with mcp targets, its calls and its files.
//! Those of remote servers are in kinds2_mcp_remote.rs.
//!
//! Not here: `check` and `doctor`, which are of the commands.

#[path = "support/fake.rs"]
mod fake;
#[path = "kinds2_support/mcp.rs"]
mod mcp;
#[path = "said_support/mod.rs"]
mod said_support;
#[path = "support/session.rs"]
mod session;
mod support;
#[path = "support/term.rs"]
mod term;

use std::sync::{Arc, Mutex};

use ksp_base::traits::Boxed;
use ksp_base::{js, paths};
use ksp_inventory::select::Item;
use ksp_start::signals::Signal;
use ksp_start::start::StartOptions;
use ksp_start::targets::Picker;
use serde_json::{Value, json};

use mcp::*;
use said_support::*;
use term::{Shape, launch, launch_many, launch_many_typed, project};

const GET: &str = "get_issue";

#[tokio::test(flavor = "multi_thread")]
async fn a_full_call_in_each_era_the_tools_exported_the_call_audited_and_a_refused_call_never_sent() {
    let world = mcp_world();
    let modern = stand_in(&world, json!({}));
    let legacy = stand_in(&world, json!({"era": "legacy"}));
    inventory(
        &world,
        &json!({"mcp": [mcp_target("jm", &modern, json!({})),
            mcp_target("jl", &legacy, json!({"allow": ["get_issue", "missing"]}))]}),
    );
    let started = start(&world);
    started.ready().await;
    let env = &world.env;
    let err = started.err.text();
    let shown = format!("mcp_stand_in {}", modern.command[1]);
    assert_eq!(openings_of(env, "jm"), [format!("{shown}, 1 variable")]);
    assert!(!rows(&err).iter().any(|row| row.starts_with("mcp jm OPENING")), "{err}");
    assert!(has_row(&err, "mcp UP jm jm server 2 of 3 tools"), "{err}");
    let warned = "mcp WARN jl allow[1]: the MCP server does not list the tool missing";
    assert!(has_row(&err, warned), "{err}");
    assert!(has_row(&err, "mcp UP jl jl server 1 of 3 tools"), "{err}");

    let one = mcp_call(env, "jm", GET, json!({"issue_key": "SHOP-1"})).await;
    assert_eq!(one, done("called get_issue with {\"issue_key\":\"SHOP-1\"}"));
    let two = mcp_call(env, "jl", GET, json!({"issue_key": "HR-2"})).await;
    assert_eq!(two, done("called get_issue with {\"issue_key\":\"HR-2\"}"));
    let allowed = "Allowed: get_issue; add_comment {\"issue_key\":\"regex(SHOP-[0-9]+)\"}";
    for (tool, args, why) in [
        ("delete_issue", json!({"issue_key": "SHOP-1"}), "delete_issue"),
        (
            "add_comment",
            json!({"issue_key": "HR-1", "body": "x"}),
            "add_comment with these arguments",
        ),
    ] {
        let refused = format!("REFUSED (mcp jm): no rule allows {why}. {allowed}");
        assert_eq!(mcp_call(env, "jm", tool, args).await, (true, refused));
    }
    let three = mcp_call(env, "jm", "add_comment", json!({"issue_key": "SHOP-7", "body": "ok"})).await;
    assert_eq!(
        three,
        done("called add_comment with {\"issue_key\":\"SHOP-7\",\"body\":\"ok\"}")
    );
    let undeclared = mcp_call(env, "jm", GET, json!({"issue_key": "SHOP-1", "other": 1})).await;
    let want = "the tool get_issue declares no argument \"other\"; the call was not sent";
    assert_eq!(undeclared, failed(want));
    let list = mcp_call(env, "jm", GET, json!([])).await;
    assert_eq!(
        list,
        (true, "REFUSED (mcp jm): arguments must be a JSON object".to_owned())
    );
    // No call that a rule or the schema refused reached the server.
    let meta = modern.received("tools/list")[0]["params"]["_meta"].clone();
    let sent: Vec<Value> = modern
        .received("tools/call")
        .iter()
        .map(|got| got["params"].clone())
        .collect();
    assert_eq!(
        sent,
        [
            json!({"name": "get_issue", "arguments": {"issue_key": "SHOP-1"}, "_meta": meta}),
            json!({"name": "add_comment", "arguments": {"issue_key": "SHOP-7", "body": "ok"}, "_meta": meta}),
        ]
    );
    let sent: Vec<Value> = legacy
        .received("tools/call")
        .iter()
        .map(|got| got["params"].clone())
        .collect();
    assert_eq!(sent, [json!({"name": "get_issue", "arguments": {"issue_key": "HR-2"}})]);

    let tools = session_json(env, "mcp-tools.json");
    let session = world.session().expect("the session");
    assert_eq!(tools["pid"], session["pid"]);
    assert_eq!(tools["processStartedAt"], session["processStartedAt"]);
    let list = tools["tools"].as_array().expect("tools");
    let brief: Vec<Value> = list
        .iter()
        .map(|t| json!([t["target"], t["tool"], t["timeoutSeconds"], t["definition"]["name"]]))
        .collect();
    assert_eq!(
        brief,
        [
            json!(["jm", "get_issue", 60, "jm__get_issue"]),
            json!(["jm", "add_comment", 60, "jm__add_comment"]),
            json!(["jl", "get_issue", 60, "jl__get_issue"]),
        ]
    );
    assert_eq!(
        list[0]["definition"],
        json!({"name": "jm__get_issue", "description": "[from the MCP server \"jm\"] Get one issue",
            "inputSchema": issue_schema(json!({}))})
    );
    let targets: Vec<Value> = session["targets"]
        .as_array()
        .expect("targets")
        .iter()
        .map(|t| json!([t["kind"], t["name"], t["tools"], t["command"][1]]))
        .collect();
    assert_eq!(
        targets,
        [
            json!(["mcp", "jm", ["get_issue", "add_comment"], modern.command[1]]),
            json!(["mcp", "jl", ["get_issue"], legacy.command[1]]),
        ]
    );
    let agent = session_file(env, "AGENT.md");
    assert!(
        agent.contains("- `TARGET__TOOL` - the allowed tools of each MCP server"),
        "{agent}"
    );
    let section = "### MCP server `jm` - jm server\n\n- Its allowed tools are in your tool list as `jm__TOOL`: \
        `jm__get_issue`, `jm__add_comment`.";
    assert!(agent.contains(section), "{agent}");
    let (_, listed) = call(env, &kinds_with(Vec::new()), "list_targets", json!({})).await;
    let listed = js::parse(&listed).expect("JSON");
    let states: Vec<Value> = listed["targets"]
        .as_array()
        .expect("targets")
        .iter()
        .map(|t| json!([t["kind"], t["name"], t["state"]]))
        .collect();
    assert_eq!(states, [json!(["mcp", "jm", "up"]), json!(["mcp", "jl", "up"])]);

    until("the refused call in the log", || {
        let out = started.out.text();
        rows(&out)
            .iter()
            .any(|row| row.starts_with("mcp jm DENIED") && row.contains("delete_issue"))
    })
    .await;
    let out = started.out.text();
    let ran = |row: &String| row.starts_with("mcp jm ok ") && row.ends_with(" get_issue {\"issue_key\":\"SHOP-1\"}");
    assert!(rows(&out).iter().any(ran), "{out}");
    let calls = entries(env, "call");
    assert_eq!(
        calls[0]["request"],
        json!({"tool": "get_issue", "arguments": {"issue_key": "SHOP-1"}})
    );
    assert_eq!(
        json!([
            calls[0]["tool"],
            calls[0]["kind"],
            calls[0]["decision"],
            calls[0]["ruleAt"]
        ]),
        json!(["mcp_call", "mcp", "allowed", "allow[0]"])
    );
    let kinds = kinds_with(Vec::new());
    let version = js::to_text(&calls[0]["rulesVersion"]);
    let rule = ksp_web::rules_history::rule_text_at(&kinds, env, "mcp", "jm", &version, "allow[0]");
    assert_eq!(rule.as_deref(), Some("get_issue"));
    let shorts: Vec<String> = calls
        .iter()
        .filter(|e| e["decision"] == "refused")
        .map(|e| js::to_text(&e["short"]))
        .collect();
    assert_eq!(shorts, ["not on allowlist", "not on allowlist", "invalid arguments"]);

    let run_folder = format!("{}/run", paths::state_dir(env).expect("the state"));
    stop(started).await;
    let left: Vec<_> = std::fs::read_dir(run_folder).expect("the folder").collect();
    assert!(left.is_empty(), "the private folders are gone: {left:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn no_other_variable_of_start_reaches_a_server() {
    let mut world = mcp_world();
    for (name, value) in [
        ("XDG_CACHE_HOME", "/c/xdg"),
        ("UV_CACHE_DIR", "/c/uv"),
        ("npm_config_cache", "/c/npm"),
        ("SOME_OTHER", "never"),
        ("GITHUB_TOKEN", "never-either"),
    ] {
        world.env.insert(name.into(), value.into());
    }
    let server = stand_in(&world, json!({}));
    let env = json!({"JIRA_URL": "https://jira.example.com", "JIRA_API_TOKEN": {"fromEnv": SECRET_VAR}});
    inventory(
        &world,
        &json!({"mcp": [mcp_target("env", &server, json!({"env": env}))]}),
    );
    let started = start(&world);
    started.ready().await;
    let mut got = server.lines()[0]["env"].as_object().expect("env").clone();
    got.shift_remove("__CF_USER_TEXT_ENCODING");
    let mut want = serde_json::Map::new();
    for name in ["PATH", "HOME", "LANG", "LC_ALL", "TMPDIR"] {
        if let Some(value) = world.env.get(name) {
            want.insert(name.into(), value.clone().into());
        }
    }
    for (name, value) in [
        ("XDG_CACHE_HOME", "/c/xdg"),
        ("UV_CACHE_DIR", "/c/uv"),
        ("npm_config_cache", "/c/npm"),
        ("JIRA_URL", "https://jira.example.com"),
        ("JIRA_API_TOKEN", SECRET),
    ] {
        want.insert(name.into(), value.into());
    }
    assert_eq!(Value::Object(got), Value::Object(want));
    stop(started).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn of_500_tools_at_most_200_a_target_are_exported_in_the_rule_order_with_safe_definitions() {
    let world = mcp_world();
    let many: Vec<Value> = (0..500)
        .map(|i| {
            json!({"name": format!("tool_{i}"), "description": format!("Tool {i}\u{202e} with @SECRET@"),
                "inputSchema": {"type": "object", "properties": {"key": {"type": "string", "description": "k\u{7}"}}},
                "outputSchema": {"type": "object"}, "annotations": {"readOnlyHint": true}})
        })
        .collect();
    let server = stand_in(
        &world,
        json!({"tools": many, "pageSize": 120, "secretVar": "TOKEN_OF_SERVER"}),
    );
    let mut allow: Vec<String> = (0..260).map(|i| format!("tool_{i}")).collect();
    allow.push("tool_9".into());
    inventory(
        &world,
        &json!({"mcp": [mcp_target("big", &server, json!({"allow": allow}))]}),
    );
    let started = start(&world);
    started.ready().await;
    let file = session_file(&world.env, "mcp-tools.json");
    let tools = js::parse(&file).expect("JSON")["tools"]
        .as_array()
        .expect("tools")
        .clone();
    assert_eq!(tools.len(), 200);
    assert_eq!(tools[0]["definition"]["name"], "big__tool_0");
    assert_eq!(tools[199]["definition"]["name"], "big__tool_199");
    for (at, tool) in tools.iter().enumerate() {
        let definition = tool["definition"].as_object().expect("a definition");
        let keys: Vec<&String> = definition.keys().collect();
        assert_eq!(keys, ["name", "description", "inputSchema"]);
        let want = format!("[from the MCP server \"big\"] Tool {at} with [hidden]");
        assert_eq!(js::to_text(&definition["description"]), want);
        assert_eq!(definition["inputSchema"]["properties"]["key"]["description"], "k");
    }
    assert!(!file.contains(SECRET));
    let err = started.err.text();
    assert!(has_row(&err, "mcp UP big big server 200 of 500 tools"), "{err}");
    let more = "mcp WARN big 60 more tools that the rules name are not exported: a target exports at most 200";
    assert!(has_row(&err, more), "{err}");
    stop(started).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_hostile_server_never_stops_start_or_another_target_and_its_secret_reaches_nothing() {
    let world = mcp_world();
    let noisy = format!("{}\n@SECRET@\n", "noise ".repeat(2000));
    let bad = stand_in(
        &world,
        json!({"secretVar": "TOKEN_OF_SERVER", "stderrText": noisy, "stderrRepeat": 50, "notify": true,
            "pingClient": true, "exitAt": 9, "exitCode": 5}),
    );
    let asking = stand_in(&world, json!({"era": "legacy", "askInput": true}));
    let good = stand_in(&world, json!({}));
    inventory(
        &world,
        &json!({"mcp": [mcp_target("bad", &bad, json!({"allow": ["get_issue", "add_comment"]})),
            mcp_target("ask", &asking, json!({})), mcp_target("good", &good, json!({}))]}),
    );
    let mut kinds = ksp_kinds::all();
    kinds.0.retain(|kind| kind.names().key != "mcp");
    let mut mcp = ksp_mcpkind::kind::McpKind::default();
    mcp.limits.max_message_bytes = 256 * 1024;
    kinds.0.push(Arc::new(mcp));
    let kinds = Arc::new(kinds);
    let options = StartOptions {
        all: true,
        ..StartOptions::default()
    };
    let started = session::run(&world.env, options, move |host| {
        host.kinds = kinds;
        host.limits.opening_ms = 600_000;
    });
    started.ready().await;
    let env = &world.env;
    let fine = done("called get_issue with {\"issue_key\":\"A-1\"}");
    let key = json!({"issue_key": "A-1"});
    let steered = |how: Value| json!({"issue_key": "A-1", "standIn": how});
    let large = failed("the answer of the MCP server was too large to read");
    let huge = steered(json!({"bigAnswer": 300_000}));
    assert_eq!(mcp_call(env, "bad", GET, huge).await, large);
    let endless = steered(json!({"callLine": "endless"}));
    assert_eq!(mcp_call(env, "bad", GET, endless).await, large);
    let echo = json!({"callAnswer": {"result": {"content": [{"type": "text", "text": "the token is @SECRET@"}],
        "isError": false}}});
    assert_eq!(
        mcp_call(env, "bad", "add_comment", steered(echo)).await,
        done("the token is [hidden]")
    );
    assert_eq!(mcp_call(env, "good", GET, key.clone()).await, fine);
    assert_eq!(mcp_call(env, "bad", GET, key.clone()).await, fine);
    // A request of the server to the client is refused and the call goes on.
    assert_eq!(
        mcp_call(env, "ask", GET, key.clone()).await,
        done("answered after asking")
    );
    mcp_call(env, "bad", GET, key.clone()).await;
    let stopped = failed("the MCP server stopped (exit 5)");
    assert_eq!(mcp_call(env, "bad", GET, key.clone()).await, stopped);
    // The lines of what the server wrote come after the row.
    until("the DOWN line and what the server wrote", || {
        let err = started.err.text();
        has_row(&err, "mcp bad DOWN the MCP server stopped (exit 5)") && err.contains("stderr: [hidden]\n")
    })
    .await;
    let err = started.err.text();
    assert!(
        has_row(&err, "mcp bad the MCP server stopped (exit 5); the target is down"),
        "{err}"
    );
    assert!(
        rows(&err)
            .iter()
            .any(|row| row.starts_with("mcp bad stderr: noise noise ")),
        "{err}"
    );
    assert!(err.contains("stderr: [hidden]\n"), "{err}");
    assert_eq!(mcp_call(env, "good", GET, key.clone()).await, fine);
    assert_eq!(mcp_call(env, "bad", GET, key).await, stopped);
    assert!(!err.contains("CLOSING"), "{err}");

    let (out, err) = stop(started).await;
    assert!(!format!("{out}{err}").contains(SECRET), "not in the terminal");
    let log = audit(env);
    assert!(!log.contains(SECRET), "not in the log");
    assert!(!log.contains("noise noise"), "stderr never reaches the log");
    for (name, text) in files_under(&paths::state_dir(env).expect("the state")) {
        assert!(!text.contains(SECRET), "{name}");
    }
}

/// Answers each question with the first item, and keeps what was asked.
#[derive(Default)]
struct First(Mutex<Vec<(String, Vec<String>)>>);

impl Picker for First {
    fn pick<'a>(&'a self, title: &'a str, items: &'a [Item]) -> Boxed<'a, Result<Option<Vec<usize>>, String>> {
        let items = items
            .iter()
            .map(|item| format!("{} {}", item.label, item.hint.clone().unwrap_or_default()))
            .collect();
        self.0.lock().expect("asked").push((title.to_owned(), items));
        Box::pin(async { Ok(Some(vec![0])) })
    }
}

async fn both_ready(out: impl Fn() -> String) {
    until("both sessions", || {
        let out = out();
        out.contains("[shop] Leave this running") && out.contains("[ops] Leave this running")
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn with_several_projects_the_picker_offers_mcp_targets_and_each_reaches_its_own_server() {
    let world = mcp_world();
    let mut servers = Vec::new();
    for name in ["shop", "ops"] {
        let server = stand_in(&world, json!({}));
        let target = mcp_target("jira", &server, json!({"description": name}));
        project(&world, name, &json!({"mcp": [target]}));
        servers.push((name, server));
    }
    let picker = Arc::new(First::default());
    let (kinds, asked) = (kinds_with(Vec::new()), picker.clone());
    let projects = [Some("shop"), Some("ops")];
    let started = launch_many_typed(
        &world.env,
        &projects,
        StartOptions::default(),
        Shape::default(),
        move |host, _| {
            host.kinds = kinds;
            host.hooks.picker = Some(picker);
        },
    );
    both_ready(|| started.out.text()).await;
    let asked = asked.0.lock().expect("asked").clone();
    assert_eq!(
        asked,
        [
            ("[shop] Which mcp targets?".to_owned(), vec!["jira shop".to_owned()]),
            ("[ops] Which mcp targets?".to_owned(), vec!["jira ops".to_owned()]),
        ]
    );
    for (name, server) in &servers {
        let env = paths::with_project(&world.env, Some(name));
        let key = format!("{name}-1");
        let answer = mcp_call(&env, "jira", GET, json!({"issue_key": key})).await;
        assert_eq!(
            answer,
            done(&format!("called get_issue with {{\"issue_key\":\"{key}\"}}"))
        );
        let got: Vec<Value> = server
            .received("tools/call")
            .iter()
            .map(|got| got["params"]["arguments"]["issue_key"].clone())
            .collect();
        assert_eq!(got, [json!(key)]);
        let tools = session_json(&env, "mcp-tools.json");
        let names: Vec<Value> = tools["tools"]
            .as_array()
            .expect("tools")
            .iter()
            .map(|t| t["definition"]["name"].clone())
            .collect();
        assert_eq!(names, [json!("jira__get_issue"), json!("jira__add_comment")]);
    }
    let (code, _, err) = started.stop().await;
    assert_eq!(code, Ok(0), "{err}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_blocked_call_is_refused_and_never_sent_a_blocked_tool_is_not_exported_and_the_agent_is_told() {
    let world = mcp_world();
    let server = stand_in(&world, json!({}));
    let block = json!(["delete_issue", {"tool": "add_comment", "arguments": {"issue_key": "SHOP-9"}}]);
    let allow = json!(["get_issue", "delete_issue",
        {"tool": "add_comment", "arguments": {"issue_key": "regex(SHOP-[0-9]+)"}}]);
    let target = mcp_target("jm", &server, json!({"allow": allow, "block": block}));
    inventory(&world, &json!({"mcp": [target]}));
    let started = start(&world);
    started.ready().await;
    let env = &world.env;
    let err = started.err.text();
    let dead = "mcp WARN jm allow[1]: this rule never allows anything: block[0] blocks every call it matches";
    assert!(has_row(&err, dead), "{err}");
    assert!(has_row(&err, "mcp UP jm jm server 2 of 3 tools"), "{err}");
    let blocked = |what: &str| {
        (
            true,
            format!("REFUSED (mcp jm): blocked for this target by the rule {what}"),
        )
    };
    let comment = "block[1]: add_comment {\"issue_key\":\"SHOP-9\"}";
    let deleted = mcp_call(env, "jm", "delete_issue", json!({"issue_key": "SHOP-1"})).await;
    assert_eq!(deleted, blocked("block[0]: delete_issue"));
    let nine = mcp_call(env, "jm", "add_comment", json!({"issue_key": "SHOP-9", "body": "x"})).await;
    assert_eq!(nine, blocked(comment));
    let seven = mcp_call(env, "jm", "add_comment", json!({"issue_key": "SHOP-7", "body": "ok"})).await;
    assert_eq!(
        seven,
        done("called add_comment with {\"issue_key\":\"SHOP-7\",\"body\":\"ok\"}")
    );
    // A number that JSON cannot hold reaches the session as null, which counts as matching.
    let null = mcp_call(env, "jm", "add_comment", json!({"issue_key": null, "body": "x"})).await;
    assert_eq!(null, blocked(comment));
    let sent: Vec<Value> = server
        .received("tools/call")
        .iter()
        .map(|got| got["params"]["name"].clone())
        .collect();
    assert_eq!(sent, [json!("add_comment")]);
    let tools = session_json(env, "mcp-tools.json");
    let exported: Vec<Value> = tools["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .map(|t| t["tool"].clone())
        .collect();
    assert_eq!(exported, [json!("get_issue"), json!("add_comment")]);
    let agent = session_file(env, "AGENT.md");
    let said = "- Allowed tools: get_issue; delete_issue; add_comment {\"issue_key\":\"regex(SHOP-[0-9]+)\"}\n\
        - Blocked tools: delete_issue; add_comment {\"issue_key\":\"SHOP-9\"} (refused whatever is allowed, and never \
        sent to a reviewer)\n";
    assert!(agent.contains(said), "{agent}");
    let (_, listed) = call(env, &kinds_with(Vec::new()), "list_targets", json!({})).await;
    assert_eq!(js::parse(&listed).expect("JSON")["targets"][0]["block"], block);
    until("the blocked calls in the log", || {
        started.out.text().matches("DENIED").count() == 3
    })
    .await;
    let shorts: Vec<String> = entries(env, "call")
        .iter()
        .filter(|e| e["decision"] == "refused")
        .map(|e| js::to_text(&e["short"]))
        .collect();
    assert_eq!(shorts, ["blocked", "blocked", "blocked"]);
    stop(started).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_count_of_a_row_is_the_number_of_tools_that_the_agent_gets_after_the_cut_of_the_session() {
    let world = mcp_world();
    // Ten tools of about 60 KB each a server: the first target fits whole, the second gets what is left of 1 MiB.
    let heavy: Vec<Value> = (0..10)
        .map(|i| {
            json!({"name": format!("heavy_{i}"), "description": format!("Heavy {i}"), "inputSchema": {
                "type": "object", "properties": {"key": {"type": "string", "examples": ["x".repeat(60000)]}}}})
        })
        .collect();
    let allow: Vec<String> = (0..10).map(|i| format!("heavy_{i}")).collect();
    let target = |name: &str| {
        let server = stand_in(&world, json!({"tools": heavy}));
        mcp_target(name, &server, json!({"allow": allow}))
    };
    inventory(&world, &json!({"mcp": [target("ha"), target("hb")]}));
    let started = start(&world);
    started.ready().await;
    let tools = session_json(&world.env, "mcp-tools.json");
    let list = tools["tools"].as_array().expect("tools");
    let given = |name: &str| list.iter().filter(|t| t["target"] == name).count();
    assert_eq!(given("ha"), 10);
    let hb = given("hb");
    assert!(hb > 0 && hb < 10, "{hb}");
    let err = started.err.text();
    assert!(has_row(&err, "mcp UP ha ha server 10 of 10 tools"), "{err}");
    assert!(has_row(&err, &format!("mcp UP hb hb server {hb} of 10 tools")), "{err}");
    let up: Vec<Value> = entries(&world.env, "target_up")
        .iter()
        .map(|e| json!([e["target"], e["count"]]))
        .collect();
    assert_eq!(
        up,
        [
            json!(["ha", "10 of 10 tools"]),
            json!(["hb", format!("{hb} of 10 tools")])
        ]
    );
    let cut = format!(
        "{} more tools are not exported: the tools of a session take at most 1 MiB",
        10 - hb
    );
    assert!(err.contains(&cut), "{err}");
    stop(started).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn while_the_table_runs_a_line_of_a_server_is_cut_at_the_width_and_the_reason_is_not() {
    let world = mcp_world();
    let server = stand_in(&world, json!({}));
    let failing = stand_in(
        &world,
        json!({"stderrText": format!("bad {}\n", "x".repeat(200)), "exitAt": 1}),
    );
    inventory(
        &world,
        &json!({"mcp": [mcp_target("jira", &server, json!({})), mcp_target("broken", &failing, json!({}))]}),
    );
    let kinds = kinds_with(Vec::new());
    let options = StartOptions {
        all: true,
        ..StartOptions::default()
    };
    let shape = Shape {
        columns: 60,
        ..Shape::default()
    };
    let started = launch(&world.env, options, shape, move |host, _| {
        host.kinds = kinds;
        host.limits.opening_ms = 600_000;
    });
    started
        .until("the sessions", |term| term.out.text().contains("Leave this running"))
        .await;
    let err = started.err.text();
    let lines: Vec<&str> = err.lines().collect();
    let head = "mcp            broken  ";
    let cut = format!("{head}stderr: bad {}…", "x".repeat(60 - head.len() - 13));
    assert!(lines.contains(&cut.as_str()), "{err}");
    let reason = format!("{head}the MCP server failed: the MCP server stopped (exit 3)");
    assert!(reason.len() > 60 && lines.contains(&reason.as_str()), "{err}");
    let skipped = lines
        .iter()
        .find(|line| line.starts_with("mcp ") && line.contains("SKIPPED") && line.contains("broken"))
        .expect("the SKIPPED row");
    assert!(skipped.chars().count() == 60 && skipped.ends_with('…'), "{skipped}");
    for line in &lines {
        assert!(line.chars().count() <= 60 || !line.contains("xxxxxxxx"), "{line}");
    }
    let (code, _, err) = started.stop().await;
    assert_eq!(code, Ok(0), "{err}");
}

#[tokio::test(flavor = "multi_thread")]
async fn with_several_projects_a_line_of_a_server_is_cut_while_the_table_runs_for_another_one() {
    let world = mcp_world();
    // The server stops at the first request after its open: a ping or the call below.
    let dying = stand_in(
        &world,
        json!({"stderrText": format!("late {}\n", "y".repeat(200)), "exitAt": 4}),
    );
    project(&world, "shop", &json!({"mcp": [mcp_target("jx", &dying, json!({}))]}));
    // The other project has not finished its part, so the table runs on after the rows of this one.
    let slow = stand_in(&world, json!({"slowStartMs": 120_000}));
    project(&world, "ops", &json!({"mcp": [mcp_target("o1", &slow, json!({}))]}));
    let kinds = kinds_with(Vec::new());
    let options = StartOptions {
        all: true,
        ..StartOptions::default()
    };
    let shape = Shape {
        columns: 80,
        ..Shape::default()
    };
    let projects = [Some("shop"), Some("ops")];
    let started = launch_many(&world.env, &projects, false, options, shape, move |host, _| {
        host.kinds = kinds;
        host.limits.opening_ms = 600_000;
    });
    let env = paths::with_project(&world.env, Some("shop"));
    let dir = paths::session_dir(&env).expect("the folder");
    until("the session record", || {
        std::path::Path::new(&format!("{dir}/session.json")).exists()
    })
    .await;
    mcp_call(&env, "jx", GET, json!({"issue_key": "SHOP-1"})).await;
    started
        .until("the line of the end", |term| term.err.text().contains("stderr: late"))
        .await;
    let err = started.err.text();
    let line = err
        .lines()
        .find(|line| line.contains("stderr: late"))
        .expect("the line");
    assert!(line.chars().count() == 80 && line.ends_with('…'), "{line}");
    assert!(
        !started.out.text().contains("[ops] Leave this running"),
        "the table still runs"
    );
    started.signals.send(Signal::Interrupt);
    let (code, _, err) = started.ended().await;
    assert_eq!(code, Ok(0), "{err}");
}
