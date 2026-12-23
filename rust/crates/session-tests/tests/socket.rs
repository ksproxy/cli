//! Layer 3 of the plan: a brokered call over the socket of the session, from the `mcp` of one version to the session
//! of the other.

mod common;

use common::{Node, World, wait_for};
use ksp_agent::mcp::{How, OneProject, handle_message};
use ksp_agent::tools::{BrokerContext, OpenState, OpenTarget, Review, answer_call};
use ksp_base::allowlist::{Allow, decide, tokenize_ssh_command};
use ksp_base::broker::Answer;
use ksp_base::traits::{
    Boxed, CallCtx, Decided, Detail, Kind, Kinds, Names, OpenCtx, OpenFailed, Opened, Performed, RecordCtx, Stop, Tool,
    ValidateCtx,
};
use ksp_base::{Env, Object, checks, js, paths, session};
use ksp_wire::broker::{CallServerOptions, GO_MARGIN, Handle, Link, REQUEST_TIMEOUT, start_call_server};
use serde_json::{Value, json};
use std::sync::Arc;

const NO_KEY: fn(&ksp_base::Env) -> Option<String> = |_| None;

// `live` of test/fixtures/kind-live.js, as far as a call needs it.
struct Live;

impl Kind for Live {
    fn names(&self) -> &'static Names {
        &Names {
            key: "live",
            flag: None,
            label: "live",
            word: "live",
            noun: "live target",
            count_noun: "live target(s)",
        }
    }
    fn tool(&self) -> &'static Tool {
        &Tool {
            name: "live_call",
            name_key: "target",
            detail_key: "command",
            detail: Detail::Text,
        }
    }
    fn brokered(&self) -> bool {
        true
    }
    fn decide(&self, target: &Object, input: &Value, _env: &Env) -> Decided {
        let words = match tokenize_ssh_command(&js::to_text(input)) {
            Ok(words) => words,
            Err(error) => return error.into(),
        };
        let allow = target.get("allow").map(Allow::read);
        let allow = allow.and_then(Result::ok).unwrap_or_else(|| Allow::Rules(Vec::new()));
        let ruled = decide(&words, &allow);
        Decided {
            argv: Some(words),
            ..ruled.into()
        }
    }
    fn perform<'a>(
        &'a self,
        target: &'a Object,
        _: &'a Decided,
        _: CallCtx<'a>,
    ) -> Boxed<'a, Result<Performed, String>> {
        let name = target.get("name").map(js::to_text).unwrap_or_default();
        Box::pin(async move {
            Ok(Performed {
                exit_code: Some(0),
                stdout: format!("{name} reached\n"),
                ..Performed::default()
            })
        })
    }
    fn definition(&self) -> Value {
        json!({"name": "live_call"})
    }
    fn tool_bullet(&self) -> &'static str {
        ""
    }
    fn agent_section(&self, _: &Object) -> String {
        String::new()
    }
    fn sample(&self) -> Vec<Object> {
        Vec::new()
    }
    fn validate(&self, entry: &Object, _: &str, _: &mut ValidateCtx<'_>) -> checks::Checked<Object> {
        Ok(entry.clone())
    }
    fn opening_message(&self, _: &Object, _: Option<&str>) -> String {
        String::new()
    }
    fn open<'a>(&'a self, target: &'a Object, _: OpenCtx<'a>) -> Boxed<'a, Result<Opened, OpenFailed>> {
        Box::pin(async move {
            Ok(Opened {
                target: target.clone(),
                ..Opened::default()
            })
        })
    }
    fn record(&self, opened: &Opened, _: &RecordCtx<'_>) -> Object {
        opened.target.clone()
    }
    fn down_message(&self, _: &Object, state: &str, _: &Opened) -> String {
        state.to_owned()
    }
    fn back_message(&self) -> &'static str {
        ""
    }
}

fn calls() -> Vec<Value> {
    let call = |id: u32, command: &str| {
        json!({"jsonrpc": "2.0", "id": id, "method": "tools/call",
            "params": {"name": "live_call", "arguments": {"target": "db1", "command": command}}})
    };
    vec![call(1, "ping"), call(2, "drop all"), call(3, "a; b")]
}

fn node_mcp(world: &World) -> Vec<String> {
    let mut mcp = Node::start(world, "cli.mjs", &["mcp"]);
    let answers = calls()
        .iter()
        .map(|call| {
            mcp.send(call);
            mcp.line()
        })
        .collect();
    assert_eq!(mcp.end().1, Some(0));
    answers
}

async fn rust_mcp(world: &World) -> Vec<String> {
    let kinds = Kinds(vec![Arc::new(Live)]);
    let load = |_: &str| panic!("no inventory is needed for a call");
    let stderr = |_: &str| {};
    let backend = OneProject {
        kinds: &kinds,
        link: &Link,
        env: &world.env,
        load_inventory: &load,
        stderr: &stderr,
        key_file: &NO_KEY,
        only: None,
    };
    let mut answers = Vec::new();
    for call in calls() {
        let how = How {
            origin: None,
            signal: None,
            stdio: true,
        };
        let answer = handle_message(&call, &backend, how, false).await.expect("an answer");
        answers.push(js::stringify(&answer));
    }
    answers
}

const RAN: &str = "exit code: 0\n--- stdout ---\ndb1 reached";

fn text_of(answer: &str) -> String {
    let answer = js::parse(answer).expect("JSON");
    answer["result"]["content"][0]["text"]
        .as_str()
        .expect("a text")
        .to_owned()
}

// The entries that the calls of each side added: the same, whichever `mcp` asked.
fn same_entries(world: &World, before: usize, between: usize) -> Vec<String> {
    let log = world.log();
    let (first, second) = (log[before..between].to_vec(), log[between..].to_vec());
    assert_eq!(first, second);
    first
}

#[test]
#[ignore = "needs Node: KSPROXY_NODE"]
fn a_call_of_mcp_of_rust_is_carried_out_by_start_of_node() {
    let world = World::new();
    world.inventory(&json!({"live": [{"name": "db1", "description": "d", "allow": ["ping"]}]}));
    let start = Node::start(&world, "cli.mjs", &["start", "--all"]);
    let socket = paths::call_socket_path(&world.env).expect("the socket");
    wait_for("session", || {
        let targets = world.session()?["targets"].as_array()?.len();
        (targets == 1 && std::path::Path::new(&socket).exists()).then_some(())
    });
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let before = world.log().len();
    let node = node_mcp(&world);
    let between = world.log().len();
    let rust = runtime.block_on(rust_mcp(&world));
    // What `perform` of Node says holds a random text, which the Rust kind does not have.
    let without_nonce = |answer: &String| text_of(answer).split(' ').take(5).collect::<Vec<_>>().join(" ");
    assert!(without_nonce(&node[0]).starts_with("exit code: 0"), "{}", node[0]);
    assert!(without_nonce(&rust[0]).starts_with("exit code: 0"), "{}", rust[0]);
    assert_eq!(node[1..], rust[1..]);
    // The size of the output differs from one call to the next no more than the random text does: it is as long.
    let entries = same_entries(&world, before, between);
    assert_eq!(entries.len(), 4, "{entries:?}");
    start.interrupt();
    let (said, code) = start.end();
    assert_eq!(code, Some(0), "{said}");
}

#[test]
#[ignore = "needs Node: KSPROXY_NODE"]
fn a_call_of_mcp_of_node_is_carried_out_by_a_session_of_rust() {
    for acks in [true, false] {
        let world = World::new();
        let record = json!({"kind": "live", "name": "db1", "description": "d", "allow": ["ping"], "state": "up"});
        let mut written = json!({"version": 1, "pid": std::process::id(), "startedAt": "2026-12-22T10:00:00.000Z",
            "targets": [record]});
        // A session without `callGo` is one of an older version: no acknowledgement is asked for.
        if acks {
            written["callGo"] = true.into();
        }
        std::fs::create_dir_all(format!("{}/st/logs", world.root)).expect("the folder");
        std::fs::create_dir_all(world.session_dir()).expect("the folder");
        std::fs::create_dir_all(paths::socket_dir(&world.env).expect("the folder")).expect("the folder");
        session::write_session(&world.session_dir(), &written).expect("the session");

        let kinds = Arc::new(Kinds(vec![Arc::new(Live)]));
        let target = record.as_object().expect("a record").clone();
        let open = Arc::new(OpenTarget {
            target: target.clone(),
            secrets: Env::default(),
            opened: Arc::new(Opened {
                target,
                ..Opened::default()
            }),
            running: None,
            cut: None,
        });
        let env = world.env.clone();
        let handle: Handle = Arc::new(move |request: Value, stop: Stop| -> Boxed<'static, Answer> {
            let (kinds, env, open, written) = (kinds.clone(), env.clone(), open.clone(), written.clone());
            Box::pin(async move {
                let review: Box<Review> = Box::new(|_| panic!("no target is reviewed"));
                let ctx = BrokerContext {
                    kinds: &kinds,
                    session: &written,
                    env: &env,
                    signal: stop,
                    review: &*review,
                    stderr: &|_| {},
                    platform: paths::PLATFORM,
                    key_file: &NO_KEY,
                };
                answer_call(&request, |_| Some(OpenState::Open(open)), &ctx).await
            })
        });
        let runtime = tokio::runtime::Runtime::new().expect("a runtime");
        let socket = paths::call_socket_path(&world.env).expect("the socket");
        let server = runtime.block_on(async {
            start_call_server(CallServerOptions {
                socket: &socket,
                handle,
                request_timeout: REQUEST_TIMEOUT,
                go_margin: GO_MARGIN,
            })
        });
        let server = server.expect("the server");
        let before = world.log().len();
        let node = node_mcp(&world);
        let between = world.log().len();
        let rust = runtime.block_on(rust_mcp(&world));
        assert_eq!(node, rust, "acks {acks}");
        assert_eq!(text_of(&node[0]), RAN);
        let entries = same_entries(&world, before, between);
        assert_eq!(entries.len(), 4, "{entries:?}");
        runtime.block_on(server.close());
    }
}
