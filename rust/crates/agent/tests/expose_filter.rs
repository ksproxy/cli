//! test/expose-filter.test.js: what a caller of `ksproxy expose` gets, with `only` in the tool list, `list_targets` and
//! the calls; and the key file of a listener, which no target may reach.

use ksp_agent::expose::{Only, exposed_of, parse_expose};
use ksp_agent::mcp::{Backend, How, OneProject, handle_message, listed_tools};
use ksp_agent::tools::{
    BrokerContext, CallContext, OpenState, OpenTarget, Review, View, answer_call, call_tool, direct_tools,
    tool_definitions,
};
use ksp_base::checks::InventoryError;
use ksp_base::traits::Opened;
use ksp_base::{Env, js, session};
use serde_json::{Value, json};
use std::sync::Arc;

mod common;
use common::{Link, World, approved, diff_kinds};

fn only(words: &str) -> Only {
    let entries = parse_expose(&diff_kinds(), &[words]).expect("entries");
    exposed_of(Some(&entries), None).expect("something")
}

fn some() -> Only {
    only("default/fake/dev,default/fake/work,default/fakeb/cache,default/mcp/jira")
}

fn target(kind: &str, name: &str) -> Value {
    json!({"kind": kind, "name": name, "description": name, "allow": "any", "state": "up"})
}

fn targets() -> Vec<Value> {
    let mut slow = target("fake", "slow1");
    slow["state"] = "connecting".into();
    let mut sessions = target("fakeb", "sessions");
    sessions["state"] = "down".into();
    vec![
        target("fake", "dev"),
        target("fake", "web1"),
        slow,
        target("fake", "work"),
        target("fakeb", "cache"),
        sessions,
        target("mcp", "jira"),
        target("mcp", "vault"),
    ]
}

fn world(name: &str) -> World {
    let world = World::new(name);
    let pid = i32::try_from(std::process::id()).expect("a pid");
    let started = session::process_start_time(pid);
    let mut written = World::session_value(targets().into());
    written["processStartedAt"] = started.into();
    world.write_session(&written);
    let direct = |target: &str| {
        json!({"target": target, "tool": "get_issue", "timeoutSeconds": 60, "definition":
            {"name": format!("{target}__get_issue"), "description": "Get one issue", "inputSchema": {"type": "object"}}})
    };
    let file = json!({"version": 1, "pid": written["pid"], "processStartedAt": started, "tools": [direct("jira"), direct("vault")]});
    world.dir.write("st/session/mcp-tools.json", js::stringify(&file));
    world.output("out\n", "");
    world
}

fn inventory() -> Value {
    let mut inventory = serde_json::Map::new();
    for target in targets() {
        let kind = target["kind"].as_str().expect("a kind").to_owned();
        let list = inventory.entry(kind).or_insert_with(|| json!([]));
        list.as_array_mut()
            .expect("a list")
            .push(json!({"name": target["name"]}));
    }
    inventory.into()
}

fn names(definitions: &[Value]) -> Vec<String> {
    definitions.iter().map(|tool| js::to_text(&tool["name"])).collect()
}

const NO_KEY: fn(&Env) -> Option<String> = |_| None;

async fn call(world: &World, only: Option<Only>, name: &str, args: Value) -> (String, bool) {
    let kinds = diff_kinds();
    let link = Link::default();
    let stderr = |line: &str| world.say(line);
    let mut ctx = CallContext::new(&kinds, &link, &world.env, &stderr, &NO_KEY);
    ctx.only = only;
    ctx.origin = json!({"from": "192.0.2.30", "client": "agent"}).as_object().cloned();
    let answer = call_tool(name, &args, &ctx).await;
    (answer.text, answer.is_error)
}

fn last(world: &World) -> Value {
    world.audit().pop().expect("an entry")
}

#[test]
fn a_tool_of_a_kind_is_listed_only_when_a_target_of_it_is_exposed() {
    let kinds = diff_kinds();
    let listed =
        |inventory: Option<&Value>, only: Option<&Only>| names(&tool_definitions(&kinds, inventory, &[], only));
    let inventory = inventory();
    // The mcp stand-in is listed, unlike `mcp_call` of Node.
    assert_eq!(
        listed(Some(&inventory), Some(&some())),
        ["list_targets", "mcp_call", "fake_exec", "fakeb_exec"]
    );
    assert_eq!(
        listed(Some(&inventory), Some(&only("default/fakeb"))),
        ["list_targets", "fakeb_exec"]
    );
    assert_eq!(listed(Some(&json!({})), Some(&some())), ["list_targets"]);
    assert_eq!(listed(None, Some(&some())), ["list_targets"]);
}

#[test]
fn the_direct_tools_are_those_of_the_exposed_mcp_targets() {
    let world = world("expose-direct");
    let kinds = diff_kinds();
    let direct = |only: Option<&Only>| {
        direct_tools(&kinds, &world.env, only)
            .iter()
            .map(|item| item.target.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(direct(Some(&some())), ["jira"]);
    assert_eq!(direct(None), ["jira", "vault"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn list_targets_shows_the_exposed_targets_only() {
    let world = world("expose-list");
    let shown = |text: &str| -> Vec<String> {
        let list = js::parse(text).expect("JSON");
        let targets = list["targets"].as_array().expect("targets");
        targets
            .iter()
            .map(|t| format!("{}/{}", js::to_text(&t["kind"]), js::to_text(&t["name"])))
            .collect()
    };
    let (text, _) = call(&world, Some(some()), "list_targets", json!({})).await;
    assert_eq!(shown(&text), ["fake/dev", "fake/work", "fakeb/cache", "mcp/jira"]);
    let (text, _) = call(&world, None, "list_targets", json!({})).await;
    assert_eq!(shown(&text).len(), targets().len());
    let nothing: Only = Arc::new(|_, _| false);
    let (text, _) = call(&world, Some(nothing), "list_targets", json!({})).await;
    assert!(shown(&text).is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_target_that_is_not_exposed_gets_the_answer_of_an_unknown_name() {
    let world = world("expose-hidden");
    let hidden = [
        (
            "fake_exec",
            json!({"target": "web1", "command": "ls"}),
            "unknown fake target \"web1\". Open targets: dev, work",
        ),
        (
            "fake_exec",
            json!({"target": "slow1", "command": "ls"}),
            "unknown fake target \"slow1\". Open targets: dev, work",
        ),
        (
            "fakeb_exec",
            json!({"target": "sessions", "command": "ls"}),
            "unknown brokered target \"sessions\". Open targets: cache",
        ),
        (
            "mcp_call",
            json!({"target": "vault", "tool": "get_issue", "arguments": {}}),
            "unknown MCP server \"vault\". Open targets: jira",
        ),
    ];
    for (tool, args, text) in hidden {
        let name = args["target"].clone();
        assert_eq!(
            call(&world, Some(some()), tool, args.clone()).await,
            (text.to_owned(), true),
            "{tool}"
        );
        let entry = last(&world);
        for (key, want) in [
            ("decision", "refused"),
            ("short", "not exposed"),
            ("reason", "this target is not exposed"),
            ("from", "192.0.2.30"),
            ("client", "agent"),
        ] {
            assert_eq!(entry[key], want, "{tool} {key}");
        }
        assert_eq!(entry["target"], name);
        // Wrong arguments are answered as for a name that no target has.
        let detail = if tool == "mcp_call" { "tool" } else { "command" };
        for (key, wrong) in [("timeout_seconds", json!(0)), (detail, json!(5))] {
            let mut odd = args.clone();
            odd[key] = wrong;
            let hidden = call(&world, Some(some()), tool, odd.clone()).await;
            odd["target"] = "nope".into();
            let unknown = call(&world, Some(some()), tool, odd).await;
            assert_eq!(
                hidden,
                (unknown.0.replace("nope", name.as_str().unwrap()), unknown.1),
                "{tool} {key}"
            );
        }
    }
    let (text, _) = call(
        &world,
        Some(some()),
        "fake_exec",
        json!({"target": "nope", "command": "ls"}),
    )
    .await;
    assert_eq!(text, "unknown fake target \"nope\". Open targets: dev, work");
    assert_eq!(last(&world)["short"], "unknown target");
    // Without `only` every target answers as before.
    let (text, _) = call(&world, None, "fake_exec", json!({"target": "nope", "command": "ls"})).await;
    assert_eq!(
        text,
        "unknown fake target \"nope\". Open targets: dev, web1, slow1, work"
    );
    // The view of the caller shows the names.
    let kinds = diff_kinds();
    let link = Link::default();
    let mut ctx = CallContext::new(&kinds, &link, &world.env, &|_| {}, &NO_KEY);
    ctx.only = Some(some());
    ctx.view = View {
        prefix: Some("default/".into()),
        gone: None,
    };
    let answer = call_tool("fake_exec", &json!({"target": "web1", "command": "ls"}), &ctx).await;
    assert_eq!(
        answer.text,
        "unknown fake target \"default/web1\". Open targets: default/dev, default/work"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_direct_tool_of_a_target_that_is_not_exposed_is_an_unknown_tool_and_logged() {
    let world = world("expose-tool");
    for args in [json!({}), json!("not an object")] {
        let answer = call(&world, Some(some()), "vault__get_issue", args).await;
        assert_eq!(answer, ("unknown tool: vault__get_issue".to_owned(), true));
        let entry = last(&world);
        assert_eq!(
            (
                entry["decision"].as_str(),
                entry["short"].as_str(),
                entry["target"].as_str()
            ),
            (Some("refused"), Some("not exposed"), Some("vault"))
        );
    }
    let (text, _) = call(&world, Some(some()), "jira__get_issue", json!({})).await;
    assert!(!text.contains("unknown"), "{text}");
    assert_eq!(last(&world)["target"], "jira");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_backend_of_one_project_passes_what_is_exposed_to_its_list_and_calls() {
    let world = world("expose-backend");
    let kinds = diff_kinds();
    let link = Link::default();
    // An inventory that cannot be read: what is certain, and nothing of a hidden target.
    let broken = |_: &str| Err(InventoryError("not JSON".to_owned()));
    world.dir.write("cfg/inventory.json", "not JSON");
    let listed = |only: Option<&Only>| names(&listed_tools(&kinds, &world.env, &broken, only).expect("a list"));
    assert!(listed(Some(&some())).contains(&"jira__get_issue".to_owned()));
    assert!(!listed(Some(&some())).contains(&"vault__get_issue".to_owned()));
    assert!(listed(None).contains(&"vault__get_issue".to_owned()));
    let backend = OneProject {
        kinds: &kinds,
        link: &link,
        env: &world.env,
        load_inventory: &broken,
        stderr: &|_| {},
        key_file: &NO_KEY,
        only: Some(some()),
    };
    assert_eq!(names(&backend.tools().expect("a list")), listed(Some(&some())));
    let message = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": "fake_exec", "arguments": {"target": "web1", "command": "ls"}}});
    let response = handle_message(&message, &backend, How::default(), false)
        .await
        .expect("a response");
    assert_eq!(
        response["result"]["content"][0]["text"],
        "unknown fake target \"web1\". Open targets: dev, work"
    );
}

// What is replaced in an answer is what the session holds, whatever the caller sees.
#[tokio::test(flavor = "multi_thread")]
async fn the_folders_of_a_target_that_is_not_exposed_are_still_replaced_in_an_answer() {
    let world = World::new("expose-scrub");
    let mut hidden = target("fake", "web1");
    hidden["dirs"] = json!(["/made-up/hidden-repo"]);
    world.session(json!([target("fake", "dev"), hidden]));
    world.output("see /made-up/hidden-repo/notes\n", "");
    let args = json!({"target": "dev", "command": "ls"});
    let (text, _) = call(&world, Some(some()), "fake_exec", args).await;
    assert!(text.contains("see <d>/notes"), "{text}");
}

// src/tools.js, withListenerKey and holdsListenerKey.
#[tokio::test(flavor = "multi_thread")]
async fn the_key_file_of_a_listener_is_off_limits_to_every_target() {
    let world = World::new("expose-key");
    let folder = world.dir.at("home/work");
    let key = format!("{folder}/key.pem");
    world.dir.write("home/work/key.pem", "made up");
    let mut local = target("local", "work");
    local["cwd"] = folder.clone().into();
    local["protected"] = json!([]);
    let mut brokered = target("fakeb", "cache");
    brokered["protected"] = json!(["/made-up/other"]);
    brokered["shows_protected"] = 1.into();
    world.session(json!([local, brokered]));
    let kinds = diff_kinds();
    let link = Link::default();
    let held = key.clone();
    let with_key = move |_: &Env| Some(held.clone());
    let ctx = CallContext::new(&kinds, &link, &world.env, &|_| {}, &with_key);
    let answer = call_tool("local_exec", &json!({"target": "work", "command": "ls"}), &ctx).await;
    assert_eq!(
        answer.text,
        format!(
            "REFUSED (local work): {}",
            ksp_base::local_folder::FOLDER_HOLDS_PROTECTED
        )
    );
    assert_eq!(last(&world)["short"], "folder not allowed");
    // Without a listener the call is not stopped there.
    let ctx = CallContext::new(&kinds, &link, &world.env, &|_| {}, &NO_KEY);
    let answer = call_tool("local_exec", &json!({"target": "work", "command": "ls"}), &ctx).await;
    assert!(!answer.text.contains("keeps from local targets"), "{}", answer.text);

    // A kind that runs its program here asks its rules and makes its command with the file among the protected ones.
    let mut run_here = target("fake", "dev");
    run_here["protected"] = json!(["/made-up/other"]);
    run_here["shows_protected"] = 1.into();
    world.session(json!([run_here]));
    let ctx = CallContext::new(&kinds, &link, &world.env, &|_| {}, &with_key);
    let args = json!({"target": "dev", "command": "ls"});
    let answer = call_tool("fake_exec", &args, &ctx).await;
    assert_eq!(
        answer.text,
        format!("exit code: 0\n--- stdout ---\n/made-up/other,{key}")
    );
    let args = json!({"target": "dev", "command": format!("cat {key}")});
    let answer = call_tool("fake_exec", &args, &ctx).await;
    assert!(answer.is_error, "{}", answer.text);
    assert_eq!(last(&world)["decision"], "refused");

    // Inside `start`, a brokered kind gets the file among the protected ones of its target.
    for (listens, want) in [
        (true, format!("/made-up/other,{key}")),
        (false, "/made-up/other".to_owned()),
    ] {
        let open = Arc::new(OpenTarget {
            target: brokered.as_object().expect("a target").clone(),
            secrets: Env::default(),
            opened: Arc::new(Opened::default()),
            running: None,
            cut: None,
        });
        let review: Box<Review> = Box::new(|_| Box::pin(async { approved() }));
        let stop = tokio::sync::watch::channel(false).0;
        let session = World::session_value(json!([brokered]));
        let held = key.clone();
        let key_file = move |_: &Env| listens.then(|| held.clone());
        let ctx = BrokerContext {
            kinds: &kinds,
            session: &session,
            env: &world.env,
            signal: stop.subscribe(),
            review: &*review,
            stderr: &|_| {},
            platform: ksp_base::paths::PLATFORM,
            key_file: &key_file,
        };
        let request = json!({"kind": "fakeb", "name": "cache", "input": "get", "timeoutSeconds": 5});
        let answer = answer_call(&request, |_| Some(OpenState::Open(open.clone())), &ctx).await;
        assert_eq!(
            answer.text,
            format!("exit code: null\n--- stdout ---\n{want}"),
            "{listens}"
        );
        // Its rules are asked with the same list.
        let request = json!({"kind": "fakeb", "name": "cache", "input": format!("get {key}"), "timeoutSeconds": 5});
        let answer = answer_call(&request, |_| Some(OpenState::Open(open.clone())), &ctx).await;
        assert_eq!(last(&world)["decision"] == "refused", listens, "{}", answer.text);
    }
}
