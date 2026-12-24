//! A panic of a kind ends no server: the call is answered and logged, and no text of the panic is written. One test
//! runs the panics, as the panic hook is that of the process.

use ksp_agent::all_projects::AllProjects;
use ksp_agent::mcp::{Backend, How, LIST_POLL, ListWatch, OneList, OneProject, handle_message, serve};
use ksp_agent::session_tools::SessionStamp;
use ksp_agent::tools::{BrokerContext, CallContext, OpenState, OpenTarget, Review, answer_call, call_tool};
use ksp_base::checks::InventoryError;
use ksp_base::traits::{Kinds, Opened};
use ksp_base::{Env, Object};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

mod common;
use common::{BOOM, Learned, Link, World, diff_kinds, refused, routed_kinds};

const NO_KEY: fn(&ksp_base::Env) -> Option<String> = |_| None;

static SHOWN: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn entries(world: &World) -> Vec<(String, String)> {
    let text = |e: &Value, key: &str| e[key].as_str().unwrap_or_default().to_owned();
    world
        .audit()
        .iter()
        .map(|e| (text(e, "event"), text(e, "decision")))
        .collect()
}

fn open_of(target: Value, extras: Value) -> Arc<OpenTarget> {
    Arc::new(OpenTarget {
        target: target.as_object().unwrap().clone(),
        secrets: Env::default(),
        opened: Arc::new(Opened {
            extras: extras.as_object().unwrap().clone(),
            ..Opened::default()
        }),
        running: None,
        cut: None,
    })
}

// Carries out what reaches the method; gives the answer and what the log got.
async fn reach(method: &str, on: On, number: usize) -> (String, Vec<(String, String)>) {
    let world = World::new(&format!("panic-{number}"));
    let link = Link::default();
    let kinds = match on {
        On::Object(..) | On::BrokerObject(..) => routed_kinds(),
        _ => diff_kinds(),
    };
    let say = |_: &str| {};
    // `private` and `hidden` words and a list that allows nothing send a call to the reviewer.
    let review = matches!(method, "words_not_for_review" | "not_for_review");
    let allow = if review { json!([]) } else { json!("any") };
    let target = |kind: &str, name: &str| json!({"kind": kind, "name": name, "description": "", "allow": allow, "review": review, "state": "up"});
    let approve: Box<Review> = Box::new(|_| Box::pin(async { refused("no") }));
    let stop = tokio::sync::watch::channel(false).0;
    let session = json!({"targets": []});
    let got = match on {
        On::Run(..) | On::List(_) => {
            world.session(json!([target("fake", "one"), target("fakeb", "db1")]));
            world.output("out\n", "");
            let ctx = CallContext::new(&kinds, &link, &world.env, &say, &NO_KEY);
            let (tool, args) = match on {
                On::List(_) => ("list_targets", json!({})),
                _ => ("fake_exec", json!({"target": "one", "command": "ls"})),
            };
            *BOOM.lock().unwrap() = kept(method);
            call_tool(tool, &args, &ctx).await.text
        }
        On::Object(..) => {
            world.session(json!([{"kind": "mcp", "name": "jira", "allow": [], "state": "up"}]));
            let ctx = CallContext::new(&kinds, &link, &world.env, &say, &NO_KEY);
            *BOOM.lock().unwrap() = kept(method);
            call_tool("mcp_call", &json!({"target": "jira", "tool": "get"}), &ctx)
                .await
                .text
        }
        On::Broker(..) | On::BrokerObject(..) => {
            let (request, key) = match on {
                On::BrokerObject(..) => (
                    json!({"kind": "mcp", "name": "jira", "input": {"tool": "get"}, "timeoutSeconds": 1}),
                    target("mcp", "jira"),
                ),
                _ => (
                    json!({"kind": "fakeb", "name": "db1", "input": "ls", "timeoutSeconds": 1}),
                    target("fakeb", "db1"),
                ),
            };
            let open = open_of(key, json!({"result": {"exitCode": 0, "stdout": "out", "stderr": ""}}));
            let ctx = BrokerContext {
                kinds: &kinds,
                session: &session,
                env: &world.env,
                signal: stop.subscribe(),
                review: &*approve,
                stderr: &say,
                platform: ksp_base::paths::PLATFORM,
                key_file: &NO_KEY,
            };
            *BOOM.lock().unwrap() = kept(method);
            answer_call(&request, |_| Some(OpenState::Open(open.clone())), &ctx)
                .await
                .text
        }
        On::Tools => {
            let load = |_: &str| -> Result<(Kinds, Object), InventoryError> { Err(InventoryError(String::new())) };
            world.dir.write("cfg/inventory.json", "{}");
            let backend = OneProject {
                kinds: &kinds,
                link: &link,
                env: &world.env,
                load_inventory: &load,
                stderr: &say,
                key_file: &NO_KEY,
                only: None,
            };
            let message = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"});
            *BOOM.lock().unwrap() = kept(method);
            let response = handle_message(&message, &backend, How::default(), false).await;
            response.expect("an answer")["error"]["message"]
                .as_str()
                .unwrap_or_default()
                .to_owned()
        }
        On::Load => loaded(&world, &link, &kinds, method).await,
    };
    *BOOM.lock().unwrap() = "";
    (got, entries(&world))
}

const AS_UNREADABLE: &str = "as with an inventory that cannot be read";

// Both servers, with a loader in which the method panics: they answer as with a loader that gives an error.
async fn loaded(world: &World, link: &Link, kinds: &Kinds, method: &str) -> String {
    let load = |_: &str| -> Result<(Kinds, Object), InventoryError> {
        let hit = *BOOM.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        assert!(hit.is_empty(), "panic-with-S3cr3t in {hit}");
        Err(InventoryError(String::new()))
    };
    world.dir.write("cfg/inventory.json", "{}");
    world.dir.write("cfg/projects/shop.json", "{}");
    let say = |_: &str| {};
    let backend = OneProject {
        kinds,
        link,
        env: &world.env,
        load_inventory: &load,
        stderr: &say,
        key_file: &NO_KEY,
        only: None,
    };
    let all = AllProjects::new(kinds, link, &world.env, &load, &say, &NO_KEY);
    let mut answers = Vec::new();
    for boom in ["", method] {
        *BOOM.lock().unwrap() = kept(boom);
        let list = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"});
        let one = handle_message(&list, &backend, How::default(), false).await;
        // `serve` looks at `initialize` whether the list has to be watched.
        let watch = ListWatch::new(OneList {
            kinds,
            env: &world.env,
            load_inventory: &load,
            session: SessionStamp::default(),
        });
        let line = b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\"}\n";
        let mut served = Vec::new();
        let (_send, mut signals) = tokio::sync::mpsc::unbounded_channel();
        let code = serve(&line[..], &mut served, &backend, watch, LIST_POLL, &mut signals).await;
        let served = String::from_utf8(served).unwrap();
        let every = all.tools();
        // A tool that is not a fixed one is looked for among the projects.
        let direct = all.call("jira__get", &json!({}), How::default()).await.text;
        answers.push(format!("{one:?} {code} {served} {every:?} {direct}"));
    }
    *BOOM.lock().unwrap() = "";
    if answers[0] == answers[1] {
        AS_UNREADABLE.to_owned()
    } else {
        answers.join("\n")
    }
}

fn kept(text: &str) -> &'static str {
    Box::leak(text.to_owned().into_boxed_str())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_panic_of_a_kind_ends_no_server_and_its_text_is_written_nowhere() {
    std::panic::set_hook(Box::new(|info| {
        eprintln!("{info}");
        SHOWN
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(info.to_string());
    }));
    let line = |event: &str, decision: &str| (event.to_owned(), decision.to_owned());
    for (number, (method, on)) in places().into_iter().enumerate() {
        let (got, log) = reach(method, on, number).await;
        let what = format!("{method} {number}");
        match on {
            On::Run(want, decision) | On::Object(want, decision) => {
                assert_eq!(got, want, "{what}");
                let want = match decision {
                    "" => vec![],
                    "allowed" => vec![line("call_start", "allowed"), line("call", "allowed")],
                    _ => vec![line("call", decision)],
                };
                assert_eq!(log, want, "{what}");
            }
            On::List(want) => {
                assert_eq!((got.as_str(), log), (want, vec![line("list", "")]), "{what}");
            }
            On::Broker(want, logged) | On::BrokerObject(want, logged) => {
                assert_eq!(got, want, "{what}");
                assert_eq!(!log.is_empty(), logged, "{what}: {log:?}");
            }
            On::Tools => assert_eq!(got, "Internal error: the tool list could not be made", "{what}"),
            On::Load => assert_eq!(got, AS_UNREADABLE, "{what}"),
        }
    }
    // The server of every project lists the targets on a way of its own.
    let world = World::new("panic-all");
    let session = json!({"version": 1, "pid": std::process::id(), "targets": [
        {"kind": "fake", "name": "one", "state": "up"}, {"kind": "fakeb", "name": "db1", "state": "up"}]});
    world
        .dir
        .write("st/p/shop/session/session.json", ksp_base::js::stringify(&session));
    std::fs::create_dir_all(world.dir.at("st/p/shop/logs")).unwrap();
    let (kinds, link) = (diff_kinds(), Link::default());
    let load = |_: &str| -> Result<(Kinds, Object), InventoryError> { Err(InventoryError(String::new())) };
    let all = AllProjects::new(&kinds, &link, &world.env, &load, &|_| {}, &NO_KEY);
    for method in ["state", "list_fields"] {
        *BOOM.lock().unwrap() = kept(method);
        let got = all.call("list_targets", &json!({}), How::default()).await;
        assert_eq!((got.text.as_str(), got.is_error), (INTERNAL, true), "{method}");
    }
    // The watch of the tool list: a look that cannot list says nothing.
    world.dir.write("cfg/inventory.json", "{}");
    let mut watch = ListWatch::new(OneList {
        kinds: &kinds,
        env: &world.env,
        load_inventory: &load,
        session: SessionStamp::default(),
    });
    watch.gave(&json!([]));
    *BOOM.lock().unwrap() = kept("definition");
    assert_eq!(watch.tick(), None);
    *BOOM.lock().unwrap() = "";

    // The hidden texts are read again after the call: it ran and is logged, and no output is shown.
    let world = World::new("panic-later");
    let (kinds, session) = (diff_kinds(), json!({"targets": []}));
    let review: Box<Review> = Box::new(|_| Box::pin(async { refused("no") }));
    let stop = tokio::sync::watch::channel(false).0;
    let ctx = BrokerContext {
        kinds: &kinds,
        session: &session,
        env: &world.env,
        signal: stop.subscribe(),
        review: &*review,
        stderr: &|_| {},
        platform: ksp_base::paths::PLATFORM,
        key_file: &NO_KEY,
    };
    let extras =
        json!({"panics": "later", "learns": "token", "result": {"exitCode": 0, "stdout": "out", "stderr": ""}});
    let open = Arc::new(OpenTarget {
        target: json!({"allow": "any"}).as_object().unwrap().clone(),
        secrets: Env::default(),
        opened: Arc::new(Opened {
            extras: extras.as_object().unwrap().clone(),
            held: Some(Arc::new(Learned::default())),
            ..Opened::default()
        }),
        running: None,
        cut: None,
    });
    let request = json!({"kind": "fakeb", "name": "db1", "input": "ls", "timeoutSeconds": 1});
    let got = answer_call(&request, |_| Some(OpenState::Open(open.clone())), &ctx).await;
    assert_eq!(got.text, NOT_SHOWN);
    assert_eq!(entries(&world).len(), 2);

    // A panic after `perform` has waited: a failed call, and its text is not shown either.
    let extras = json!({"wait": 1, "fails": "panic later"});
    let open = open_of(json!({"allow": "any"}), extras);
    let request = json!({"kind": "fakeb", "name": "db1", "input": "ls", "timeoutSeconds": 30});
    let got = answer_call(&request, |_| Some(OpenState::Open(open.clone())), &ctx).await;
    assert_eq!(got.text, FAILED);

    // What a panic said is written nowhere, and a panic that no kind made is still shown.
    let shown = SHOWN.lock().unwrap().join("\n");
    assert!(!shown.contains("S3cr3t"), "{shown}");
    assert!(std::panic::catch_unwind(|| panic!("a later panic")).is_err());
    assert!(SHOWN.lock().unwrap().iter().any(|l| l.contains("a later panic")));
}

// Every method of `Kind` that a call, `list_targets` or `tools/list` reaches. A panic there ends no server: the answer
// and the line of the log are those of Node where its kind throws at that place.
const FAILED: &str = "REFUSED (fakeb db1): the call failed inside the session";
const UNCAUGHT: &str = "REFUSED: the call failed inside the session";
const INTERNAL: &str = "internal error: the call could not be carried out";
const NOT_SHOWN: &str = "exit code: 0\nthe output could not be shown";

// The methods that no call reaches: they run in `start`, `doctor`, `check`, `init` and the readers of the log. The
// names, the tool and `brokered` are constants of a kind.
const NOT_REACHED: &str = "names tool brokered tool_bullet detail_text sample free_sample ports secret_files \
    reap_stale prepare opening_message password_way ssh_may_ask count open close_limit close on_close_timeout record \
    session_files state_of down_message back_message doctor review_server_check for_check check_extra check_input \
    rule_warnings has_word_places word_places agent_section probe value_problem tunnel_to \
    base_key own_kind own_description up_message probe_every";

#[derive(Clone, Copy)]
enum On {
    /// A call of `ksproxy mcp` that runs here.
    Run(&'static str, &'static str),
    /// A call of `ksproxy mcp` of a kind whose call is an object.
    Object(&'static str, &'static str),
    /// `list_targets`.
    List(&'static str),
    /// A brokered call inside start, and whether it has a line in the log.
    Broker(&'static str, bool),
    /// A brokered call of a kind whose call is an object.
    BrokerObject(&'static str, bool),
    /// `tools/list`.
    Tools,
    /// The load of the inventory for a tool list, which asks the kinds about every target.
    Load,
}

fn places() -> Vec<(&'static str, On)> {
    use On::{Broker, BrokerObject, List, Load, Object, Run, Tools};
    let unwritten = "invalid arguments: the call could not be written to the log";
    let undecided = "internal error: the call could not be decided";
    vec![
        ("audited_detail", Object(unwritten, "refused")),
        (
            "audited_detail",
            BrokerObject("REFUSED (mcp jira): the call failed inside the session", true),
        ),
        ("decide", Run(undecided, "refused")),
        ("decide", Broker(FAILED, true)),
        ("command", Run(INTERNAL, "refused")),
        ("words_not_for_review", Run(INTERNAL, "refused")),
        ("words_not_for_review", Broker(UNCAUGHT, true)),
        ("not_for_review", Run(INTERNAL, "refused")),
        ("not_for_review", Broker(UNCAUGHT, true)),
        ("state", List(INTERNAL)),
        ("list_fields", List(INTERNAL)),
        ("scrub_dirs", Run(NOT_SHOWN, "allowed")),
        ("scrub_dirs", Broker(NOT_SHOWN, true)),
        ("scrub_text", Run(NOT_SHOWN, "allowed")),
        ("scrub_text", Broker(NOT_SHOWN, true)),
        ("cut_hint", Run(NOT_SHOWN, "allowed")),
        ("cut_hint", Broker(NOT_SHOWN, true)),
        ("perform", Broker(FAILED, true)),
        ("hidden_forms", Broker(FAILED, true)),
        ("hidden_now", Broker(FAILED, true)),
        ("shown_secrets", Broker(FAILED, true)),
        ("refused_reason", Broker(UNCAUGHT, true)),
        ("definition", Tools),
        ("listed", Tools),
        ("validate", Load),
        ("tunnel_problem", Load),
        ("tunnel_way", Load),
        ("secrets", Load),
    ]
}

// The methods of `pub trait Kind`, read from its source.
fn methods_of_kind() -> Vec<String> {
    let source = include_str!("../../base/src/traits.rs");
    let from = source.find("pub trait Kind").expect("the trait");
    let body = &source[from..];
    let body = &body[..body.find("\n}\n").expect("its end")];
    body.lines()
        .filter_map(|line| line.strip_prefix("    fn "))
        .map(|rest| rest.split(['(', '<']).next().unwrap_or_default().to_owned())
        .collect()
}

#[test]
fn every_method_of_a_kind_has_its_place_in_this_test() {
    let reached: Vec<&str> = places().iter().map(|(method, _)| *method).collect();
    let methods = methods_of_kind();
    assert!(methods.len() > 40, "{methods:?}");
    for method in methods {
        let listed = reached.contains(&method.as_str())
            || ksp_base::js::split_space(NOT_REACHED).into_iter().any(|n| n == method);
        assert!(listed, "{method} is new: does a call reach it?");
    }
}
