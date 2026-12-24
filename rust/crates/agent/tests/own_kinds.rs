//! The agent's side of an own kind: the cases of test/own-tools.test.js. `answerCall` takes the kinds that `start`
//! holds, as for any brokered kind (tests/tools_broker.rs).

use ksp_agent::agent_md::agent_md_text;
use ksp_agent::all_projects::AllProjects;
use ksp_agent::expose::Only;
use ksp_agent::mcp::{Backend, How, listed_tools};
use ksp_agent::tools::{CallContext, call_tool, listed_targets, target_state, tool_definitions};
use ksp_base::broker::Answer;
use ksp_base::checks::InventoryError;
use ksp_base::traits::Kinds;
use ksp_base::{Object, js, own};
use serde_json::{Value, json};
use std::sync::Arc;

mod common;
use common::{Link, TOOL_TEXT, World, making_own, recorded_kinds};

const NO_KEY: fn(&ksp_base::Env) -> Option<String> = |_| None;
const TEXT: &str = "Read the orders of the shop.";

fn kinds() -> Kinds {
    making_own(recorded_kinds())
}

// The kinds of an inventory that defines `shop` with this text.
fn of_inventory(text: Option<&str>) -> Kinds {
    let definition = text.map_or_else(|| json!({}), |text| json!({"description": text}));
    own::raw_kinds(&kinds(), &json!({"kinds": {"shop": definition}}))
}

fn names(tools: &[Value]) -> Vec<&str> {
    tools.iter().filter_map(|tool| tool["name"].as_str()).collect()
}

fn description<'a>(tools: &'a [Value], name: &str) -> &'a str {
    let tool = tools.iter().find(|tool| tool["name"] == name).expect("the tool");
    tool["description"].as_str().expect("a text")
}

fn only(seen: fn(&str, &str) -> bool) -> Only {
    Arc::new(seen)
}

#[test]
fn the_tool_of_an_own_kind_is_listed_when_the_inventory_has_a_target_of_it_with_the_owners_text() {
    let kinds = of_inventory(Some(TEXT));
    let inventory = json!({"shop": [{"name": "shop-eu"}]});
    let tools = tool_definitions(&kinds, Some(&inventory), &[], None);
    assert_eq!(description(&tools, "shop_exec"), TEXT);
    assert_eq!(names(&tools).last(), Some(&"shop_exec"));
    let none = tool_definitions(&kinds, Some(&json!({"shop": []})), &[], None);
    assert!(!names(&none).contains(&"shop_exec"));

    let seen = only(|kind, name| kind == "shop" && name == "shop-eu");
    let tools = tool_definitions(&kinds, Some(&inventory), &[], Some(&seen));
    assert_eq!(names(&tools), ["list_targets", "shop_exec"]);
    let tools = tool_definitions(&kinds, Some(&inventory), &[], Some(&only(|_, _| false)));
    assert_eq!(names(&tools), ["list_targets"]);
}

fn record(state: &str) -> Value {
    json!({"kind": "shop", "name": "shop-eu", "description": "eu", "allow": ["orders list"], "program": "/bin/echo",
        "args": [], "env": [], "state": state})
}

fn session_of_shop(state: &str) -> Value {
    let mut session = World::session_value(json!([record(state)]));
    session["kinds"] = json!([{"name": "shop", "label": "shop", "description": TEXT}]);
    session
}

// What a load gives: the kinds and the targets of the file, as `Inventory::kinds` and `Inventory::targets`.
fn load(file: &str) -> Result<(Kinds, Object), InventoryError> {
    let text = std::fs::read_to_string(file).map_err(|e| InventoryError(e.to_string()))?;
    let raw = js::parse(&text).map_err(|_| InventoryError("not valid".to_owned()))?;
    let targets = raw["targets"].as_object().cloned().unwrap_or_default();
    Ok((own::raw_kinds(&kinds(), &raw), targets))
}

// Node keeps the checked kinds with the inventory that it loaded: what the file holds by then is not looked at.
#[test]
fn the_own_kinds_of_the_list_are_those_of_the_load_and_the_file_is_not_read_again() {
    let world = World::new("own-once");
    world
        .dir
        .write("cfg/inventory.json", inventory_file(Some("Of the file.")));
    let load = |_: &str| {
        let targets = json!({"shop": [{"name": "shop-eu"}]});
        let targets = targets.as_object().cloned().unwrap_or_default();
        Ok((of_inventory(Some("Of the load.")), targets))
    };
    let tools = listed_tools(&kinds(), &world.env, &load, None).unwrap();
    assert_eq!(description(&tools, "shop_exec"), "Of the load.");
    let (kinds, link) = (kinds(), Link::default());
    let all = AllProjects::new(&kinds, &link, &world.env, &load, &|_| {}, &NO_KEY);
    assert_eq!(description(&all.tool_list(), "shop_exec"), "Of the load.");
}

fn inventory_file(text: Option<&str>) -> String {
    let definition = text.map_or_else(|| json!({}), |text| json!({"description": text}));
    js::stringify(&json!({"kinds": {"shop": definition}, "targets": {"shop": [{"name": "shop-eu"}]}}))
}

#[test]
fn the_list_of_ksproxy_mcp_takes_the_own_kinds_of_the_inventory_file() {
    let world = World::new("own-file");
    world.dir.write("cfg/inventory.json", inventory_file(Some(TEXT)));
    let tools = listed_tools(&kinds(), &world.env, &load, None).unwrap();
    assert_eq!(description(&tools, "shop_exec"), TEXT);
}

#[test]
fn a_file_that_cannot_be_read_lists_every_tool_and_the_own_kinds_of_the_session_that_runs() {
    let world = World::new("own-broken");
    world.dir.write("cfg/inventory.json", "{");
    let tools = listed_tools(&kinds(), &world.env, &load, None).unwrap();
    assert!(!names(&tools).contains(&"shop_exec"));
    world.write_session(&session_of_shop("up"));
    let tools = listed_tools(&kinds(), &world.env, &load, None).unwrap();
    assert_eq!(description(&tools, "shop_exec"), TEXT);
    assert!(names(&tools).contains(&"ssh_exec"));
}

async fn called(world: &World, link: &Link, args: Value, only: Option<Only>) -> Answer {
    let (kinds, say) = (kinds(), |line: &str| world.say(line));
    let mut context = CallContext::new(&kinds, link, &world.env, &say, &NO_KEY);
    context.only = only;
    call_tool("shop_exec", &args, &context).await
}

fn list_call() -> Value {
    json!({"target": "shop-eu", "command": "orders list"})
}

fn not_heard() -> Link {
    Link::unheard()
}

const NO_ANSWER: &str = "REFUSED (shop shop-eu): the session did not answer";

#[tokio::test(flavor = "multi_thread")]
async fn a_call_of_an_own_kind_goes_to_the_session_that_runs_it_and_is_logged_with_its_label() {
    let world = World::new("own-call");
    world.write_session(&session_of_shop("up"));
    let link = not_heard();
    let got = called(&world, &link, list_call(), None).await;
    assert_eq!((got.text.as_str(), got.is_error), (NO_ANSWER, true));
    let entry = &world.audit()[0];
    let fields = ["tool", "kind", "target", "command", "short"].map(|key| entry[key].clone());
    let expected = ["shop_exec", "shop", "shop-eu", "orders list", "session did not answer"];
    assert_eq!(fields, expected.map(Value::from));
    assert_eq!(link.calls.lock().unwrap()[0]["request"]["kind"], "shop");

    let got = called(&world, &link, json!({"target": "x", "command": "a"}), None).await;
    assert_eq!(got.text, "unknown shop target \"x\". Open targets: shop-eu");
    let got = called(&world, &link, json!({"target": "shop-eu"}), None).await;
    assert_eq!(got.text, "invalid arguments: command must be a string");
    let got = called(&world, &link, json!([]), None).await;
    assert_eq!(got.text, "invalid arguments: expected an object");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_of_a_target_that_is_being_connected_again_is_refused() {
    let world = World::new("own-again");
    world.write_session(&session_of_shop("connecting"));
    let got = called(&world, &not_heard(), list_call(), None).await;
    assert_eq!(
        got.text,
        "REFUSED (shop shop-eu): this target is being connected again by the owner; try again in a moment"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_without_the_kind_knows_no_tool_of_it_and_no_session_says_how_to_start_one() {
    let world = World::new("own-none");
    let link = not_heard();
    let none = called(&world, &link, list_call(), None).await;
    assert!(
        none.is_error && none.text.starts_with("No active session."),
        "{}",
        none.text
    );
    let mut wrong = session_of_shop("up");
    wrong["kinds"] = "shop".into();
    for session in [World::session_value(json!([])), wrong] {
        world.write_session(&session);
        let got = called(&world, &link, list_call(), None).await;
        assert_eq!((got.text.as_str(), got.is_error), ("unknown tool: shop_exec", true));
    }
    assert!(world.audit().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_caller_of_expose_that_sees_no_target_of_an_own_kind_gets_an_unknown_tool_and_the_log_says_so() {
    let world = World::new("own-only");
    world.write_session(&session_of_shop("up"));
    let link = not_heard();
    let cases = [
        (list_call(), "not exposed"),
        (json!({"target": "x", "command": "a"}), "unknown target"),
        (Value::Null, "invalid arguments"),
    ];
    for (args, short) in cases {
        let got = called(&world, &link, args, Some(only(|_, _| false))).await;
        assert_eq!((got.text.as_str(), got.is_error), ("unknown tool: shop_exec", true));
        assert_eq!(world.audit().last().unwrap()["short"], short);
    }
    assert!(link.calls.lock().unwrap().is_empty());
    let got = called(&world, &link, list_call(), Some(only(|kind, _| kind == "shop"))).await;
    assert_eq!(got.text, NO_ANSWER);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_own_target_has_its_recorded_state_while_start_answers_and_its_kinds_come_from_the_session() {
    let world = World::new("own-state");
    let session = session_of_shop("up");
    let session = session.as_object().unwrap();
    let shown = listed_targets(&kinds(), session, &world.env, &|_| {}, None, None)
        .await
        .unwrap();
    let fields = ["kind", "name", "state"].map(|key| shown[0][key].clone());
    assert_eq!(fields, ["shop", "shop-eu", "down"].map(Value::from));
    let with_own = of_inventory(None);
    let state = target_state(&with_own, &record("up"), &world.env).await;
    assert_eq!(state, Some("down".into()));
    let state = target_state(&kinds(), &record("up"), &world.env).await;
    assert_eq!(state, Some("error".into()));
}

#[test]
fn agent_md_has_the_section_the_tool_line_and_the_cut_hint_of_an_own_kind() {
    let session = json!({"kinds": [{"name": "shop", "label": "shop", "description": "Orders.\nNo writes."}],
        "targets": [record("up")]});
    // `ksproxy start` gives its own kinds, the others those of ksproxy: the text is the same.
    for kinds in [kinds(), of_inventory(Some("Another text."))] {
        let text = agent_md_text(&kinds, &session);
        let line = "- `shop_exec { target, command, timeout_seconds? }` - Orders. No writes.\n";
        assert_eq!(text.matches(line).count(), 1, "{text}");
        assert!(text.contains("### shop target `shop-eu`"), "{text}");
        assert!(text.contains("  - `shop_exec`: a narrower command or option"), "{text}");
        assert!(!text.contains("command_exec"), "{text}");
    }
}

// A project with its inventory file; None is the default one.
fn project(world: &World, name: Option<&str>, file: &str) {
    match name {
        None => world.dir.write("cfg/inventory.json", file),
        Some(name) => world.dir.write(&format!("cfg/projects/{name}.json"), file),
    }
}

#[test]
fn the_server_of_every_project_lists_one_tool_for_a_name_with_each_text_when_two_projects_differ() {
    let world = World::new("own-all");
    let (kinds, link) = (kinds(), Link::default());
    let all = AllProjects::new(&kinds, &link, &world.env, &load, &|_| {}, &NO_KEY);
    project(&world, None, &inventory_file(Some(TEXT)));
    project(&world, Some("p1"), &inventory_file(Some(TEXT)));
    let tools = all.tool_list();
    assert_eq!(names(&tools).iter().filter(|n| **n == "shop_exec").count(), 1);
    assert_eq!(description(&tools, "shop_exec"), TEXT);
    let tool = tools.iter().find(|t| t["name"] == "shop_exec").unwrap();
    let target = &tool["inputSchema"]["properties"]["target"]["description"];
    assert_eq!(target, "Target as PROJECT/TARGET, as list_targets names it");

    project(&world, None, &inventory_file(Some("A.")));
    project(&world, Some("p1"), &inventory_file(Some("B.")));
    assert_eq!(description(&all.tool_list(), "shop_exec"), "default: A. p1: B.");
    project(&world, Some("p1"), &inventory_file(None));
    let both = format!("default: A. p1: {TOOL_TEXT}");
    assert_eq!(description(&all.tool_list(), "shop_exec"), both);

    // A file that cannot be read lists every tool, and the own kinds of the good files stay.
    project(&world, Some("p1"), "{");
    let tools = all.tool_list();
    assert_eq!(description(&tools, "shop_exec"), "A.");
    assert!(names(&tools).contains(&"kubectl"));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_server_of_every_project_takes_the_own_kinds_of_a_session_and_routes_by_the_name() {
    let world = World::new("own-route");
    project(&world, None, "{");
    world.write_session(&session_of_shop("up"));
    let (kinds, link) = (kinds(), not_heard());
    let all = AllProjects::new(&kinds, &link, &world.env, &load, &|_| {}, &NO_KEY);
    assert_eq!(description(&all.tool_list(), "shop_exec"), TEXT);
    let args = json!({"target": "default/shop-eu", "command": "orders list"});
    let got = all.call("shop_exec", &args, How::default()).await;
    assert_eq!(got.text, "REFUSED (shop default/shop-eu): the session did not answer");
    let got = all.call("warehouse_exec", &args, How::default()).await;
    assert_eq!(
        (got.text.as_str(), got.is_error),
        ("unknown tool: warehouse_exec", true)
    );
    let got = all
        .call("shop_exec", &json!({"target": "shop-eu"}), How::default())
        .await;
    assert!(got.text.starts_with("invalid target:"), "{}", got.text);
}
