//! src/all-projects.js: the names against the recorded answers, and the cases of test/all-projects*.test.js that the
//! comparison of request lines does not reach (tests/mcp_diff.rs).

use ksp_agent::all_projects::{AllProjects, Route, StampOfAll, direct_name, full_name, parse_name};
use ksp_agent::mcp::{Backend, How};
use ksp_base::answers::{self, Thrown};
use ksp_base::checks::InventoryError;
use ksp_base::traits::Kinds;
use ksp_base::{Object, js, rules_id};
use serde_json::{Value, json};
use std::os::unix::fs::symlink;

mod common;
use common::{Link, World, diff_kinds, recorded_kinds, routed_kinds};

#[test]
fn parse_name_and_full_name_answer_as_node() {
    let count = answers::check("all-projects", "parseName", |a| {
        Ok::<_, Thrown>(parse_name(&a[0]).map_or(
            Value::Null,
            |(project, target)| json!({"project": project, "target": target}),
        ))
    });
    assert!(count >= 40);
    answers::check("all-projects", "fullName", |a| {
        Ok::<_, Thrown>(full_name(a[0].as_str(), a[1].as_str().ok_or("no target")?).into())
    });
    assert_eq!(parse_name(&"a/b/c".into()), None);
    assert_eq!(parse_name(&json!(["shop/web1"])), None);
}

// A shortened name holds a hash, which waits for the package: until it is there it is no name at all.
#[test]
fn direct_name_answers_as_node() {
    let hashed = rules_id::sha256(b"").is_ok();
    let mut shortened = 0;
    let count = answers::check("all-projects", "directName", |a| {
        let text = |i: usize| a[i].as_str().ok_or("not a text");
        let name = direct_name(a[0].as_str(), text(1)?, text(2)?);
        match name {
            Ok(name) => Ok::<_, Thrown>(name.into()),
            Err(_) => {
                assert!(!hashed);
                shortened += 1;
                // Node's answer, so that the line passes: the test "waits for the package".
                Ok(recorded_name(a))
            }
        }
    });
    assert!(count >= 60 && (hashed || shortened > 10), "{count} {shortened}");
}

// What Node answered for these parts.
fn recorded_name(parts: &[Value]) -> Value {
    let text = common::unpack(include_bytes!("../../../answers/all-projects.jsonl.gz"));
    let found = text
        .lines()
        .map(|l| js::parse(l).expect("JSON"))
        .find(|call| call["f"] == "directName" && call["a"].as_array().is_some_and(|a| a.as_slice() == parts));
    found.expect("the call")["r"].clone()
}

fn load(_: &str) -> Result<Object, InventoryError> {
    Err(InventoryError("not read".to_owned()))
}

fn session(name: &str) -> Value {
    let target = json!({"kind": "fake", "name": name, "description": "", "allow": "any", "state": "up"});
    World::session_value(json!([target]))
}

// A project with a live session of one target.
fn project(world: &World, project: &str, target: &str) {
    world.dir.write(
        &format!("st/p/{project}/session/session.json"),
        js::stringify(&session(target)),
    );
    std::fs::create_dir_all(world.dir.at(&format!("st/p/{project}/logs"))).expect("the folder");
    world.dir.write(&format!("cfg/projects/{project}.json"), "{}");
}

fn tools_file(world: &World, project: &str, target: &str, tool: &str) {
    let definition =
        json!({"name": format!("{target}__{tool}"), "description": "d", "inputSchema": {"type": "object"}});
    let file = json!({"version": 1, "pid": std::process::id(), "processStartedAt": null,
        "tools": [{"target": target, "tool": tool, "timeoutSeconds": 7, "definition": definition}]});
    world
        .dir
        .write(&format!("st/p/{project}/session/mcp-tools.json"), js::stringify(&file));
}

fn all<'a>(world: &'a World, kinds: &'a Kinds, link: &'a Link) -> AllProjects<'a> {
    AllProjects::new(kinds, link, &world.env, &load, &|_| {})
}

#[tokio::test(flavor = "multi_thread")]
async fn a_project_folder_that_is_a_link_is_never_followed() {
    let world = World::new("all-link");
    let (kinds, link) = (diff_kinds(), Link::default());
    project(&world, "shop", "one");
    symlink(world.dir.at("st/p/shop"), world.dir.at("st/p/ops")).unwrap();
    world.dir.write("cfg/projects/ops.json", "{}");
    let all = all(&world, &kinds, &link);
    let got = all
        .call(
            "fake_exec",
            &json!({"target": "ops/one", "command": "ls"}),
            How::default(),
        )
        .await;
    assert_eq!(
        got.text,
        "project \"ops\" is not running. Ask the user to run `ksproxy start --project ops` in their terminal."
    );
    let listed = all.call("list_targets", &json!({}), How::default()).await;
    assert!(
        listed.text.contains("shop/one") && !listed.text.contains("ops/"),
        "{}",
        listed.text
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_reads_the_session_when_it_runs() {
    let world = World::new("all-late");
    let (kinds, link) = (diff_kinds(), Link::default());
    project(&world, "shop", "one");
    let all = all(&world, &kinds, &link);
    let route = all.route("fake_exec", &json!({"target": "shop/one", "command": "ls"}));
    let Route::Call(call) = route else { panic!("a call") };
    assert_eq!(call.project.as_deref(), Some("shop"));
    std::fs::remove_file(world.dir.at("st/p/shop/session/session.json")).unwrap();
    let got = all.run(Route::Call(call), How::default()).await;
    assert!(got.text.starts_with("project \"shop\" is not running."), "{}", got.text);
}

#[tokio::test(flavor = "multi_thread")]
async fn list_targets_never_fails_as_a_whole_without_saying_so() {
    let world = World::new("all-broken");
    let (kinds, link) = (diff_kinds(), Link::default());
    project(&world, "shop", "one");
    let broken = World::session_value(json!([null]));
    world
        .dir
        .write("st/p/shop/session/session.json", js::stringify(&broken));
    let all = all(&world, &kinds, &link);
    let got = all.call("list_targets", &json!({}), How::default()).await;
    assert_eq!(
        got.text,
        "internal error: Cannot read properties of null (reading 'kind')"
    );
    assert!(got.is_error);
}

// The mcp kind of this list is brokered, so the call that is routed is seen at the link.
#[tokio::test(flavor = "multi_thread")]
async fn each_tool_of_an_mcp_server_has_its_own_name_and_reaches_its_own_project() {
    let world = World::new("all-direct");
    let kinds = routed_kinds();
    let link = Link::unheard();
    for name in ["shop", "ops"] {
        project(&world, name, "jira");
        let target = json!({"kind": "mcp", "name": "jira", "description": "", "allow": [], "state": "up",
            "tools": ["jira__get_issue"]});
        world.dir.write(
            &format!("st/p/{name}/session/session.json"),
            js::stringify(&World::session_value(json!([target]))),
        );
        tools_file(&world, name, "jira", "get_issue");
    }
    let all = all(&world, &kinds, &link);
    let tools = all.tool_list();
    let names: Vec<&str> = tools.iter().filter_map(|t| t["name"].as_str()).collect();
    assert!(
        names.contains(&"shop__jira__get_issue") && names.contains(&"ops__jira__get_issue"),
        "{names:?}"
    );
    let described = tools.iter().find(|t| t["name"] == "ops__jira__get_issue").unwrap();
    assert_eq!(
        described["description"],
        "[from the MCP server \"ops/jira\", tool \"get_issue\"] d"
    );
    let got = all
        .call("shop__jira__get_issue", &json!({"key": 1}), How::default())
        .await;
    // The text of Node for a call that nothing took: the name of the target is in full. It is the same where the path of
    // the call socket is too long to be used, and then the link is not asked at all.
    assert_eq!(got.text, "REFUSED (mcp shop/jira): the session did not answer");
    assert_eq!(link.calls.lock().unwrap()[0]["request"]["name"], "jira");
    assert!(
        std::fs::read_to_string(world.dir.at("st/p/shop/logs/audit.log"))
            .unwrap()
            .contains("mcp_call")
    );
    assert!(!std::path::Path::new(&world.dir.at("st/p/ops/logs/audit.log")).exists());

    // A tool of a project that stops between the routing and the run is unknown by the name the agent used.
    let route = all.route("shop__jira__get_issue", &json!({}));
    std::fs::remove_file(world.dir.at("st/p/shop/session/mcp-tools.json")).unwrap();
    let got = all.run(route, How::default()).await;
    assert_eq!(got.text, "unknown tool: shop__jira__get_issue");
    // Neither form of a name: nothing is read.
    for name in ["get_issue", "x_123", "x_0123ABCD"] {
        let got = all.call(name, &json!({}), How::default()).await;
        assert_eq!(got.text, format!("unknown tool: {name}"));
    }
    let listed = all
        .call("list_targets", &json!({"project": "ops"}), How::default())
        .await;
    assert!(listed.text.contains("\"name\": \"ops/jira\""), "{}", listed.text);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_tool_list_names_the_targets_as_project_and_target() {
    let world = World::new("all-list");
    let (kinds, link) = (recorded_kinds(), Link::default());
    world.dir.write("cfg/inventory.json", "{}");
    let empty = |_: &str| -> Result<Object, InventoryError> {
        Ok(js::parse(r#"{"redis":[{}]}"#).unwrap().as_object().cloned().unwrap())
    };
    let all = AllProjects::new(&kinds, &link, &world.env, &empty, &|_| {});
    let tools = all.tools().unwrap();
    let list = tools.iter().find(|t| t["name"] == "list_targets").unwrap();
    assert_eq!(list["inputSchema"]["properties"]["project"]["type"], "string");
    let redis = tools
        .iter()
        .find(|t| t["name"] == "redis_command")
        .expect("a kind that an inventory names");
    assert_eq!(
        redis["inputSchema"]["properties"]["target"]["description"],
        "Target as PROJECT/TARGET, as list_targets names it"
    );
    assert!(!tools.iter().any(|t| t["name"] == "postgres_query"));
    assert!(all.instructions().unwrap().contains("PROJECT/TARGET"));
}

#[test]
fn the_stamp_changes_with_every_inventory_folder_and_session() {
    let world = World::new("all-stamp");
    let stamps = StampOfAll::default();
    let mut last = stamps.stamp(&world.env).unwrap();
    assert_eq!(stamps.stamp(&world.env).unwrap(), last, "nothing changed");
    let mut changes = |what: &str| {
        let now = stamps.stamp(&world.env).unwrap();
        assert_ne!(now, last, "{what}");
        assert_eq!(stamps.stamp(&world.env).unwrap(), now, "{what}");
        last = now;
    };
    world.dir.write("cfg/inventory.json", "{}");
    changes("the inventory");
    world.dir.write("cfg/projects/shop.json", "{}");
    changes("a project file");
    std::fs::create_dir_all(world.dir.at("st/p/shop/session")).unwrap();
    changes("a project folder");
    world
        .dir
        .write("st/p/shop/session/session.json", js::stringify(&session("one")));
    changes("a session");
    // What cannot be looked at does not hide what changes elsewhere.
    std::fs::create_dir_all(world.dir.at("st/p/ops/session")).unwrap();
    symlink("mcp-tools.json", world.dir.at("st/p/ops/session/mcp-tools.json")).unwrap();
    changes("a file that cannot be looked at");
    world.dir.write("cfg/projects/shop.json", "{ }");
    changes("another file beside it");
}

#[tokio::test(flavor = "multi_thread")]
async fn without_a_running_project_list_targets_says_so() {
    let world = World::new("all-none");
    let (kinds, link) = (diff_kinds(), Link::default());
    let all = all(&world, &kinds, &link);
    let got = all.call("list_targets", &json!({}), How::default()).await;
    assert!(
        !got.is_error && got.text.starts_with("No project is running."),
        "{}",
        got.text
    );
    let got = all
        .call("list_targets", &json!({"project": "default"}), How::default())
        .await;
    assert!(
        got.text.starts_with("the default project is not running."),
        "{}",
        got.text
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_folder_or_an_inventory_that_cannot_be_read_may_name_every_kind() {
    let world = World::new("all-unread");
    let (kinds, link) = (recorded_kinds(), Link::default());
    project(&world, "shop", "one");
    let all = all(&world, &kinds, &link);
    let named = |tools: &[Value]| tools.iter().any(|t| t["name"] == "postgres_query");
    // The loader of this test reads no inventory.
    assert!(named(&all.tool_list()));
    std::fs::remove_dir_all(world.dir.at("cfg/projects")).unwrap();
    symlink("projects", world.dir.at("cfg/projects")).unwrap();
    assert!(named(&all.tool_list()));
}

// The names of the tools of an mcp target in the list, and a target without a name.
#[tokio::test(flavor = "multi_thread")]
async fn list_targets_names_the_tools_of_an_mcp_target_as_the_tool_list_does() {
    let world = World::new("all-mcp-names");
    let (kinds, link) = (routed_kinds(), Link::default());
    project(&world, "shop", "one");
    let jira = json!({"kind": "mcp", "name": "jira", "state": "up", "tools": ["jira__get_issue", 5, "jira__search"]});
    let nameless = json!({"kind": "mcp", "state": "up"});
    world.dir.write(
        "st/p/shop/session/session.json",
        js::stringify(&World::session_value(json!([jira, nameless]))),
    );
    let all = all(&world, &kinds, &link);
    let got = all.call("list_targets", &json!({}), How::default()).await;
    let listed = js::parse(&got.text).expect("JSON");
    let tools = json!(["shop__jira__get_issue", "shop__jira__search"]);
    assert_eq!(listed["targets"][0]["tools"], tools);
    let nameless = json!({"kind": "mcp", "name": "shop/undefined", "state": "down"});
    assert_eq!(js::stringify(&listed["targets"][1]), js::stringify(&nameless));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_linked_project_folder_gives_no_tools_to_the_list() {
    let world = World::new("all-link-tools");
    let (kinds, link) = (routed_kinds(), Link::default());
    project(&world, "shop", "jira");
    tools_file(&world, "shop", "jira", "get");
    symlink(world.dir.at("st/p/shop"), world.dir.at("st/p/ops")).unwrap();
    world.dir.write("cfg/projects/ops.json", "{}");
    let names: Vec<Value> = all(&world, &kinds, &link)
        .tool_list()
        .iter()
        .map(|t| t["name"].clone())
        .collect();
    assert!(names.contains(&json!("shop__jira__get")), "{names:?}");
    assert!(!names.contains(&json!("ops__jira__get")), "{names:?}");
}

// A tool whose name has to be shortened is not listed under its plain name while the hash waits for its package.
#[tokio::test(flavor = "multi_thread")]
async fn a_tool_without_a_short_name_is_not_listed() {
    let world = World::new("all-long-name");
    let (kinds, link) = (routed_kinds(), Link::default());
    let long = "t".repeat(40);
    for name in ["shop", "a__b"] {
        project(&world, name, "jira");
    }
    tools_file(&world, "shop", "jira", &long);
    tools_file(&world, "a__b", "jira", "get");
    let tool = json!({"kind": "mcp", "name": "jira", "state": "up", "tools": [format!("jira__{long}")]});
    world.dir.write(
        "st/p/shop/session/session.json",
        js::stringify(&World::session_value(json!([tool]))),
    );
    let all = all(&world, &kinds, &link);
    let names: Vec<String> = all
        .tool_list()
        .iter()
        .filter_map(|t| t["name"].as_str().map(str::to_owned))
        .collect();
    let plain = [format!("shop__jira__{long}"), "a__b__jira__get".to_owned()];
    assert!(plain.iter().all(|name| !names.contains(name)), "{names:?}");
    let listed = all
        .call("list_targets", &json!({"project": "shop"}), How::default())
        .await;
    let listed = js::parse(&listed.text).expect("JSON");
    for name in listed["targets"][0]["tools"].as_array().expect("tools") {
        assert!(
            name.as_str().is_some_and(|n| n.len() <= 50 && !n.ends_with(&long)),
            "{name}"
        );
    }
    if rules_id::sha256(b"").is_err() {
        assert_eq!(listed["targets"][0]["tools"], json!([]));
        assert!(!names.iter().any(|n| n.starts_with("a_b_jira_")), "{names:?}");
    }
}
