//! `callTool`: what the comparison with Node does not reach (tests/tools_diff.rs), from the cases of the JavaScript
//! tests.

use ksp_agent::tools::{CallContext, View, call_tool, listed_targets, target_state};
use ksp_base::broker::Answer;
use ksp_base::traits::Kinds;
use serde_json::{Value, json};
use std::os::unix::fs::OpenOptionsExt;
use std::time::Duration;
use tokio::sync::watch;

mod common;
use common::{Link, World, approved, diff_kinds, named_kinds, routed_kinds};

const NO_KEY: fn(&ksp_base::Env) -> Option<String> = |_| None;

fn fake(name: &str) -> Value {
    json!({"kind": "fake", "name": name, "description": "", "allow": "any", "state": "up"})
}

async fn call(world: &World, kinds: &Kinds, link: &Link, name: &str, args: Value) -> Answer {
    let say = |line: &str| world.say(line);
    let ctx = CallContext::new(kinds, link, &world.env, &say, &NO_KEY);
    call_tool(name, &args, &ctx).await
}

fn events(world: &World) -> Vec<(String, String)> {
    let text = |e: &Value, key: &str| e[key].as_str().unwrap_or_default().to_owned();
    world
        .audit()
        .iter()
        .map(|e| (text(e, "event"), text(e, "decision")))
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_start_of_a_call_is_in_the_log_before_it_runs() {
    let world = World::new("start-first");
    let (kinds, link) = (diff_kinds(), Link::default());
    world.session(json!([fake("one")]));
    // The program prints the log as it is while it runs.
    std::os::unix::fs::symlink(world.dir.at("st/logs/audit.log"), world.dir.at("st/session/out")).unwrap();
    world.dir.write("st/session/err", "");
    let got = call(
        &world,
        &kinds,
        &link,
        "fake_exec",
        json!({"target": "one", "command": "ls"}),
    )
    .await;
    assert!(got.text.contains(r#""event":"call_start""#), "{}", got.text);
    assert!(!got.text.contains(r#""event":"call","#), "{}", got.text);
    assert_eq!(
        events(&world),
        [
            ("call_start".into(), "allowed".into()),
            ("call".into(), "allowed".into())
        ]
    );
    let log = world.audit();
    assert_eq!(log[0]["callId"], log[1]["callId"]);
    assert_eq!(log[0]["callId"].as_str().map(str::len), Some(16));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_program_that_runs_out_of_time_is_reported_and_stopped() {
    let world = World::new("time-out");
    let (kinds, link) = (diff_kinds(), Link::default());
    world.session(json!([fake("one")]));
    fifo(&world, "out");
    let got = call(
        &world,
        &kinds,
        &link,
        "fake_exec",
        json!({"target": "one", "command": "ls", "timeout_seconds": 1}),
    )
    .await;
    assert_eq!(
        got,
        Answer {
            text: "timed out after 1s".into(),
            is_error: true
        }
    );
    assert_eq!(world.audit()[1]["timedOut"], true);
}

// A pipe in the place of a stream: the program waits for a writer that never comes.
fn fifo(world: &World, name: &str) {
    let path = world.dir.at(&format!("st/session/{name}"));
    std::fs::remove_file(&path).ok();
    ksp_base::exec::run_sync("mkfifo", &[&path], &world.env, Duration::from_secs(10)).expect("mkfifo");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_program_ends_with_its_session_and_the_call_is_refused_once() {
    let world = World::new("session-ends");
    let (kinds, link) = (diff_kinds(), Link::default());
    world.session(json!([fake("one")]));
    fifo(&world, "out");
    let say = |line: &str| world.say(line);
    let mut ctx = CallContext::new(&kinds, &link, &world.env, &say, &NO_KEY);
    ctx.watch_session = true;
    let remove = async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        std::fs::remove_file(world.dir.at("st/session/session.json")).unwrap();
    };
    let args = json!({"target": "one", "command": "ls"});
    let (got, ()) = tokio::join!(call_tool("fake_exec", &args, &ctx), remove);
    assert_eq!(got.text, "REFUSED (fake one): the session stopped during the call");
    assert_eq!(
        events(&world),
        [
            ("call_start".into(), "allowed".into()),
            ("call".into(), "refused".into())
        ]
    );
    assert_eq!(world.audit()[1]["short"], "session stopped");
    assert_eq!(world.audit()[0]["callId"], world.audit()[1]["callId"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_file_of_another_session_ends_the_program_too() {
    let world = World::new("session-other");
    let (kinds, link) = (diff_kinds(), Link::default());
    world.session(json!([fake("one")]));
    fifo(&world, "out");
    let say = |line: &str| world.say(line);
    let mut ctx = CallContext::new(&kinds, &link, &world.env, &say, &NO_KEY);
    ctx.watch_session = true;
    let replace = async {
        let mut other = World::session_value(json!([]));
        other["startedAt"] = "2026-12-22T11:00:00.000Z".into();
        tokio::time::sleep(Duration::from_millis(300)).await;
        world.write_session(&other);
    };
    let args = json!({"target": "one", "command": "ls"});
    let (got, ()) = tokio::join!(call_tool("fake_exec", &args, &ctx), replace);
    assert_eq!(got.text, "REFUSED (fake one): the session stopped during the call");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_signal_kills_the_program_and_the_call_is_not_marked_as_ended_by_the_session() {
    let world = World::new("signal");
    let (kinds, link) = (diff_kinds(), Link::default());
    world.session(json!([fake("one")]));
    fifo(&world, "out");
    let say = |line: &str| world.say(line);
    let mut ctx = CallContext::new(&kinds, &link, &world.env, &say, &NO_KEY);
    let (send, signal) = watch::channel(false);
    ctx.signal = Some(signal);
    ctx.watch_session = true;
    let stop = async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        send.send_replace(true);
    };
    let args = json!({"target": "one", "command": "ls"});
    let (got, ()) = tokio::join!(call_tool("fake_exec", &args, &ctx), stop);
    assert_eq!(
        got,
        Answer {
            text: "exit code: null".into(),
            is_error: true
        }
    );
    assert_eq!(world.audit()[1]["decision"], "allowed");
}

fn sent(name: &str) -> Value {
    json!({"kind": "fakeb", "name": name, "description": "", "allow": "any", "state": "up"})
}

#[tokio::test(flavor = "multi_thread")]
async fn a_brokered_call_goes_to_the_session_which_logs_it() {
    let world = World::new("sent");
    let kinds = diff_kinds();
    let mut link = Link::default();
    link.answer.answer = Answer {
        text: "exit code: 0".into(),
        is_error: false,
    };
    let mut session = World::session_value(json!([sent("db1")]));
    session["callGo"] = true.into();
    world.write_session(&session);
    let args = json!({"target": "db1", "command": "select 1", "timeout_seconds": 5});
    let got = call(&world, &kinds, &link, "fakeb_exec", args.clone()).await;
    assert_eq!(got.text, "exit code: 0");
    assert!(world.audit().is_empty(), "start writes the entry");
    let say = |_: &str| {};
    let mut ctx = CallContext::new(&kinds, &link, &world.env, &say, &NO_KEY);
    ctx.origin = json!({"from": "192.0.2.1", "client": "c", "more": 1})
        .as_object()
        .cloned();
    call_tool("fakeb_exec", &args, &ctx).await;
    let calls = link.calls.lock().unwrap();
    let request = json!({"kind": "fakeb", "name": "db1", "input": "select 1", "timeoutSeconds": 5});
    assert_eq!(calls[0]["request"], request);
    assert_eq!(calls[0]["wait"], 80_000);
    assert_eq!(calls[0]["word"], "fakeb");
    assert_eq!(calls[0]["acks"], true);
    assert_eq!(
        calls[0]["socket"],
        ksp_base::paths::call_socket_path(&world.env).unwrap()
    );
    assert_eq!(
        calls[1]["request"]["origin"],
        json!({"from": "192.0.2.1", "client": "c"})
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_that_start_never_runs_is_logged_here() {
    let world = World::new("not-sent");
    let (kinds, link) = (
        diff_kinds(),
        Link::not_sent("the call could not be sent", "call not sent"),
    );
    world.session(json!([sent("db1")]));
    let got = call(
        &world,
        &kinds,
        &link,
        "fakeb_exec",
        json!({"target": "db1", "command": "x"}),
    )
    .await;
    assert_eq!(got.text, "REFUSED: the call could not be sent");
    // A session that does not say it acknowledges a call is not waited for that way.
    assert_eq!(link.calls.lock().unwrap()[0]["acks"], false);
    let log = world.audit();
    assert_eq!(
        (log.len(), &log[0]["short"], &log[0]["reason"]),
        (1, &json!("call not sent"), &json!("the call could not be sent"))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_socket_path_that_cannot_be_used_is_refused_and_logged() {
    let world = World::new(&"long-socket-".repeat(8));
    let (kinds, link) = (diff_kinds(), Link::default());
    world.session(json!([sent("db1")]));
    let got = call(
        &world,
        &kinds,
        &link,
        "fakeb_exec",
        json!({"target": "db1", "command": "x"}),
    )
    .await;
    assert_eq!(got.text, "REFUSED (fakeb db1): the session did not answer");
    assert_eq!(world.audit()[0]["short"], "session did not answer");
    assert!(link.calls.lock().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_reviewer_is_asked_over_its_socket_and_an_approved_call_names_it() {
    let world = World::new("review");
    let kinds = diff_kinds();
    let link = Link {
        review: approved(),
        ..Link::default()
    };
    let mut target = fake("one");
    target["allow"] = json!([]);
    target["review"] = true.into();
    world.session(json!([target]));
    world.output("out\n", "");
    let got = call(
        &world,
        &kinds,
        &link,
        "fake_exec",
        json!({"target": "one", "command": "ls -l"}),
    )
    .await;
    assert_eq!(got.text, "exit code: 0\n--- stdout ---\nout");
    let reviews = link.reviews.lock().unwrap();
    assert_eq!(
        reviews[0]["subject"],
        json!({"kind": "fake", "name": "one", "argv": ["ls", "-l"]})
    );
    assert_eq!(
        reviews[0]["socket"],
        ksp_base::paths::review_socket_path(&world.env).unwrap()
    );
    for entry in world.audit() {
        assert_eq!(entry["ruleAt"], "review");
        assert_eq!(entry["review"], json!({"certainty": "sure", "reason": "it only reads"}));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_review_socket_path_that_is_too_long_refuses() {
    let world = World::new(&"long-review-".repeat(8));
    let kinds = diff_kinds();
    let link = Link {
        review: approved(),
        ..Link::default()
    };
    let mut target = fake("one");
    target["allow"] = json!([]);
    target["review"] = true.into();
    world.session(json!([target]));
    let got = call(
        &world,
        &kinds,
        &link,
        "fake_exec",
        json!({"target": "one", "command": "ls"}),
    )
    .await;
    assert!(
        got.is_error && got.text.ends_with("The reviewer did not approve it."),
        "{}",
        got.text
    );
    assert_eq!(world.audit()[0]["short"], "review not available");
}

fn tools_file(world: &World, target: &str, tool: &str) {
    let definition =
        json!({"name": format!("{target}__{tool}"), "description": "d", "inputSchema": {"type": "object"}});
    let file = json!({"version": 1, "pid": std::process::id(), "processStartedAt": null,
        "tools": [{"target": target, "tool": tool, "timeoutSeconds": 7, "definition": definition}]});
    world
        .dir
        .write("st/session/mcp-tools.json", ksp_base::js::stringify(&file));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tool_of_the_session_is_routed_to_mcp_call_with_the_arguments_whole() {
    let world = World::new("direct");
    let kinds = routed_kinds();
    let mut link = Link::default();
    link.answer.answer = Answer {
        text: "ok".into(),
        is_error: false,
    };
    let jira = json!({"kind": "mcp", "name": "jira", "description": "", "allow": [], "state": "up"});
    world.session(json!([jira]));
    tools_file(&world, "jira", "get_issue");
    let args = json!({"timeout_seconds": "as it is", "key": "A-1"});
    let got = call(&world, &kinds, &link, "jira__get_issue", args.clone()).await;
    assert_eq!(got.text, "ok");
    let request =
        json!({"kind": "mcp", "name": "jira", "input": {"tool": "get_issue", "arguments": args}, "timeoutSeconds": 7});
    assert_eq!(link.calls.lock().unwrap()[0]["request"], request);
    let odd = call(&world, &kinds, &link, "jira__get_issue", json!([1])).await;
    assert_eq!(odd.text, "invalid arguments: expected an object");
    for unknown in ["jira__other", "nothing", "ssh_exe"] {
        let got = call(&world, &kinds, &link, unknown, json!({})).await;
        assert_eq!(
            got,
            Answer {
                text: format!("unknown tool: {unknown}"),
                is_error: true
            }
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_target_that_is_connecting_refuses_its_direct_tool_without_a_connection() {
    let world = World::new("direct-connecting");
    let (kinds, link) = (diff_kinds(), Link::default());
    let jira = json!({"kind": "mcp", "name": "jira", "description": "", "allow": [], "state": "connecting"});
    world.session(json!([jira]));
    tools_file(&world, "jira", "get_issue");
    let got = call(&world, &kinds, &link, "jira__get_issue", json!({})).await;
    assert_eq!(
        got.text,
        "REFUSED (mcp jira): this target is being connected again by the owner; try again in a moment"
    );
    assert!(link.calls.lock().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_brokered_record_is_up_only_while_the_call_socket_listens() {
    let world = World::new("state");
    let kinds = diff_kinds();
    let target = sent("db1");
    assert_eq!(target_state(&kinds, &target, &world.env).await, Some("down".into()));
    let socket = ksp_base::paths::call_socket_path(&world.env).unwrap();
    std::fs::create_dir_all(std::path::Path::new(&socket).parent().unwrap()).unwrap();
    let listener = tokio::net::UnixListener::bind(&socket).unwrap();
    assert_eq!(target_state(&kinds, &target, &world.env).await, Some("up".into()));
    drop(listener);
    let connecting = json!({"kind": "fakeb", "state": "connecting"});
    assert_eq!(
        target_state(&kinds, &connecting, &world.env).await,
        Some("connecting".into())
    );
    assert_eq!(
        target_state(&kinds, &json!({"kind": "none"}), &world.env).await,
        Some("error".into())
    );
    // A record without a state has none.
    let listener = tokio::net::UnixListener::bind(world.dir.at("x.sock")).unwrap();
    drop(listener);
    assert_eq!(
        target_state(&kinds, &json!({"kind": "fake", "gone": true}), &world.env).await,
        Some("down".into())
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn list_targets_logs_one_entry_and_nothing_without_a_session() {
    let world = World::new("list");
    let (kinds, link) = (diff_kinds(), Link::default());
    let got = call(&world, &kinds, &link, "list_targets", json!({})).await;
    assert!(
        !got.is_error && got.text.starts_with("No active session."),
        "{}",
        got.text
    );
    assert!(world.audit().is_empty());
    let refused = call(&world, &kinds, &link, "fake_exec", json!({})).await;
    assert!(refused.is_error && refused.text == got.text);
    world.session(json!([fake("one"), null]));
    let session = World::session_value(json!([fake("one")]));
    let say = |_: &str| {};
    let origin = json!({"from": "192.0.2.1", "client": "c"}).as_object().cloned();
    let shown = listed_targets(
        &kinds,
        session.as_object().unwrap(),
        &world.env,
        &say,
        origin.as_ref(),
        None,
    )
    .await
    .unwrap();
    assert_eq!(shown.len(), 1);
    assert_eq!(events(&world), [("list".into(), String::new())]);
    assert_eq!(world.audit()[0]["from"], "192.0.2.1");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_log_that_cannot_be_written_is_said_and_the_call_still_runs() {
    let world = World::new("no-log");
    let (kinds, link) = (diff_kinds(), Link::default());
    world.session(json!([fake("one")]));
    world.output("out\n", "");
    std::fs::remove_dir(world.dir.at("st/logs")).unwrap();
    let got = call(
        &world,
        &kinds,
        &link,
        "fake_exec",
        json!({"target": "one", "command": "ls"}),
    )
    .await;
    assert_eq!(got.text, "exit code: 0\n--- stdout ---\nout");
    assert!(
        world.said().starts_with("ksproxy: could not write audit log: ENOENT"),
        "{}",
        world.said()
    );
    assert!(
        !std::path::Path::new(&world.dir.at("st/logs")).exists(),
        "the MCP side never creates the folder"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_view_shows_its_names_and_its_text_and_changes_nothing_in_the_log() {
    let world = World::new("view");
    let (kinds, link) = (diff_kinds(), Link::default());
    let say = |_: &str| {};
    let mut ctx = CallContext::new(&kinds, &link, &world.env, &say, &NO_KEY);
    ctx.view = View {
        prefix: Some("shop/".into()),
        gone: Some("shop is gone".into()),
    };
    let got = call_tool("fake_exec", &json!({}), &ctx).await;
    assert_eq!(
        got,
        Answer {
            text: "shop is gone".into(),
            is_error: true
        }
    );
    world.session(json!([fake("one")]));
    let got = call_tool("fake_exec", &json!({"target": "two", "command": "ls"}), &ctx).await;
    assert_eq!(got.text, "unknown fake target \"shop/two\". Open targets: shop/one");
    assert_eq!(
        world.audit()[0]["reason"],
        "unknown fake target \"two\". Open targets: one"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_project_name_that_breaks_the_rule_is_an_internal_error() {
    let world = World::new("bad-project");
    let (kinds, link) = (diff_kinds(), Link::default());
    let mut env = world.env.clone();
    env.insert("KSPROXY_PROJECT".into(), "Not A Project".into());
    let say = |_: &str| {};
    let ctx = CallContext::new(&kinds, &link, &env, &say, &NO_KEY);
    let got = call_tool("list_targets", &json!({}), &ctx).await;
    assert!(got.is_error && got.text.starts_with("internal error: "), "{}", got.text);
}

// The futures of a call can be given to tokio::spawn, as the listener does with a message.
#[test]
fn a_call_can_cross_threads() {
    fn crosses<T: Send>(_: &T) {}
    let (world, kinds, link) = (World::new("send"), diff_kinds(), Link::default());
    let say = |_: &str| {};
    let ctx = CallContext::new(&kinds, &link, &world.env, &say, &NO_KEY);
    let args = json!({});
    crosses(&call_tool("list_targets", &args, &ctx));
}

// Runs a call that waits, does `meanwhile` to the session, sees that the call still runs, then ends it by a signal.
async fn goes_on(name: &str, watch_session: bool, meanwhile: fn(&World)) {
    let world = World::new(name);
    let (kinds, link) = (diff_kinds(), Link::default());
    world.session(json!([fake("one")]));
    fifo(&world, "out");
    let say = |line: &str| world.say(line);
    let mut ctx = CallContext::new(&kinds, &link, &world.env, &say, &NO_KEY);
    let (send, signal) = watch::channel(false);
    ctx.signal = Some(signal);
    ctx.watch_session = watch_session;
    let args = json!({"target": "one", "command": "ls"});
    let look = async {
        tokio::time::sleep(Duration::from_millis(200)).await;
        meanwhile(&world);
        // Two looks at the session go by.
        tokio::time::sleep(Duration::from_millis(2300)).await;
        assert_eq!(world.audit().len(), 1, "{name}: the call still runs");
        send.send_replace(true);
    };
    let (got, ()) = tokio::join!(call_tool("fake_exec", &args, &ctx), look);
    assert_eq!(got.text, "exit code: null", "{name}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_file_written_again_or_one_that_cannot_be_read_ends_no_call() {
    tokio::join!(
        goes_on("same-session", true, |world| world.session(json!([]))),
        goes_on("half-file", true, |world| world
            .dir
            .write("st/session/session.json", "{\"pid\":")),
        goes_on("directory-for-file", true, |world| {
            std::fs::remove_file(world.dir.at("st/session/session.json")).unwrap();
            std::fs::create_dir(world.dir.at("st/session/session.json")).unwrap();
        }),
        // A call of the network listener goes on when its session ends.
        goes_on("not-stdio", false, |world| std::fs::remove_file(
            world.dir.at("st/session/session.json")
        )
        .unwrap()),
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_ends_when_the_process_of_its_session_is_gone() {
    let world = World::new("session-process");
    let (kinds, link) = (diff_kinds(), Link::default());
    // A process of the test itself stands for the session.
    #[allow(clippy::disallowed_methods)]
    let mut other = std::process::Command::new("sleep");
    other.arg("30");
    let mut other = ksp_base::started::spawn_alone(|| other.spawn()).expect("sleep");
    let mut session = World::session_value(json!([fake("one")]));
    session["pid"] = other.id().into();
    world.write_session(&session);
    fifo(&world, "out");
    let say = |line: &str| world.say(line);
    let mut ctx = CallContext::new(&kinds, &link, &world.env, &say, &NO_KEY);
    ctx.watch_session = true;
    let out = world.dir.at("st/session/out");
    let end = async {
        // The fifo takes a writer once the call reads it: the call runs then. The writer stays, so that the output does
        // not end.
        let writer = loop {
            let mut options = std::fs::OpenOptions::new();
            options.write(true).custom_flags(libc::O_NONBLOCK);
            if let Ok(writer) = options.open(&out) {
                break writer;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        };
        other.kill().expect("killed");
        other.wait().expect("ended");
        writer
    };
    let args = json!({"target": "one", "command": "ls"});
    let (got, _writer) = tokio::join!(call_tool("fake_exec", &args, &ctx), end);
    assert_eq!(got.text, "REFUSED (fake one): the session stopped during the call");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_states_are_asked_beside_each_other_and_a_call_socket_that_cannot_be_used_is_down() {
    let world = World::new(&"long-state-".repeat(8));
    let (kinds, link) = (diff_kinds(), Link::default());
    assert_eq!(
        target_state(&kinds, &sent("db1"), &world.env).await,
        Some("down".into())
    );
    let mut slow = fake("one");
    slow["slow"] = true.into();
    world.session(json!([slow, fake("two")]));
    let got = call(&world, &kinds, &link, "list_targets", json!({})).await;
    assert!(got.text.find("\"one\"") < got.text.find("\"two\""), "{}", got.text);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_kind_that_cannot_make_its_program_is_an_internal_error_and_nothing_starts() {
    let world = World::new("no-command");
    let (kinds, link) = (diff_kinds(), Link::default());
    let mut target = fake("one");
    target["nocommand"] = true.into();
    world.session(json!([target]));
    let got = call(
        &world,
        &kinds,
        &link,
        "fake_exec",
        json!({"target": "one", "command": "ls"}),
    )
    .await;
    assert_eq!(got.text, "internal error: no command for this target");
    assert!(world.audit().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_file_that_loses_its_start_time_is_that_of_another_session() {
    let world = World::new("session-field");
    let (kinds, link) = (diff_kinds(), Link::default());
    world.session(json!([fake("one")]));
    fifo(&world, "out");
    let say = |line: &str| world.say(line);
    let mut ctx = CallContext::new(&kinds, &link, &world.env, &say, &NO_KEY);
    ctx.watch_session = true;
    let replace = async {
        let mut other = World::session_value(json!([]));
        other.as_object_mut().unwrap().shift_remove("startedAt");
        tokio::time::sleep(Duration::from_millis(200)).await;
        world.write_session(&other);
    };
    let args = json!({"target": "one", "command": "ls"});
    let (got, ()) = tokio::join!(call_tool("fake_exec", &args, &ctx), replace);
    assert_eq!(got.text, "REFUSED (fake one): the session stopped during the call");
}

// Output of a program that did not end on its own: a folder that its end cut is dropped.
#[tokio::test(flavor = "multi_thread")]
async fn a_folder_that_the_end_of_a_timed_out_call_cut_is_never_shown_in_part() {
    let world = World::new("cut-folder");
    let (kinds, link) = (diff_kinds(), Link::default());
    world.session(json!([fake("one")]));
    let part = world.dir.at("st");
    world.output(&format!("see {}", &part[..part.len() - 1]), "");
    fifo(&world, "err");
    let args = json!({"target": "one", "command": "ls", "timeout_seconds": 1});
    let got = call(&world, &kinds, &link, "fake_exec", args).await;
    assert_eq!(got.text, "timed out after 1s\n--- stdout ---\nsee");
}

#[test]
fn a_scrub_that_ignores_case_takes_any_character() {
    let world = World::new("scrub-case");
    let kinds = diff_kinds();
    let folder = world.dir.at("st").to_ascii_uppercase();
    let text = format!("😀 {folder}/x é");
    let session = json!({"targets": []});
    let got = ksp_agent::tools::scrub_output(&kinds, &text, &session, &world.env, true, "darwin");
    assert_eq!(got.as_deref(), Some("😀 <ksproxy>/x é"));
}

// A long output of a call that did not end on its own has its end part, after the same step on a cut folder.
#[tokio::test(flavor = "multi_thread")]
async fn a_long_output_of_a_timed_out_call_shows_its_end() {
    let world = World::new("cut-end");
    let (kinds, link) = (diff_kinds(), Link::default());
    world.session(json!([fake("one")]));
    let part = world.dir.at("st");
    let long = format!(
        "{}end see {}",
        "line of output\n".repeat(40_000),
        &part[..part.len() - 1]
    );
    world.output(&long, "");
    fifo(&world, "err");
    let args = json!({"target": "one", "command": "ls", "timeout_seconds": 1});
    let got = call(&world, &kinds, &link, "fake_exec", args).await;
    assert!(
        got.text
            .starts_with("timed out after 1s\n[stdout cut: showing 256 KiB of 586 KiB]\nnarrow it: read less\n"),
        "{}",
        &got.text[..80]
    );
    assert!(
        got.text.ends_with("line of output\nend see"),
        "{}",
        &got.text[got.text.len() - 80..]
    );
}

// In the view of every project a target without a name is `undefined`, as the template of the JavaScript writes it.
#[tokio::test(flavor = "multi_thread")]
async fn a_view_lists_a_target_without_a_name_as_undefined() {
    let world = World::new("view-nameless");
    let (kinds, link) = (diff_kinds(), Link::default());
    let say = |_: &str| {};
    let mut ctx = CallContext::new(&kinds, &link, &world.env, &say, &NO_KEY);
    ctx.view = View {
        prefix: Some("shop/".into()),
        gone: None,
    };
    world.session(json!([{"kind": "fake"}]));
    let got = call_tool("fake_exec", &json!({"target": "two", "command": "ls"}), &ctx).await;
    assert_eq!(
        got.text,
        "unknown fake target \"shop/two\". Open targets: shop/undefined"
    );
}

// A session edited so that the scrub fails: the call ran and is logged, and no output is shown.
#[tokio::test(flavor = "multi_thread")]
async fn a_call_whose_output_cannot_be_scrubbed_says_what_ran_and_shows_nothing() {
    let world = World::new("no-scrub-call");
    let (kinds, link) = (diff_kinds(), Link::default());
    world.session(json!([fake("one"), null]));
    world.output("out\n", "");
    let got = call(
        &world,
        &kinds,
        &link,
        "fake_exec",
        json!({"target": "one", "command": "ls"}),
    )
    .await;
    let text = "exit code: 0\nthe output could not be shown".to_owned();
    assert_eq!(got, Answer { text, is_error: true });
    assert_eq!(events(&world)[1], ("call".to_owned(), "allowed".to_owned()));
}

// A call that did not end on its own: the folder that the end of its stream cut is dropped, from the first part and
// from the end part.
async fn cut_folder(name: &str, lines: usize, extra: &str, signal_after: bool) -> String {
    let world = World::new(name);
    let (kinds, link) = (diff_kinds(), Link::default());
    let mut target = fake("one");
    if !extra.is_empty() {
        target[extra] = true.into();
    }
    world.session(json!([target]));
    let part = world.dir.at("st");
    let long = format!(
        "{}end see {}",
        "line of output\n".repeat(lines),
        &part[..part.len() - 1]
    );
    world.output(&long, "");
    if signal_after {
        fifo(&world, "err");
    }
    let say = |line: &str| world.say(line);
    let mut ctx = CallContext::new(&kinds, &link, &world.env, &say, &NO_KEY);
    let (send, signal) = watch::channel(false);
    ctx.signal = Some(signal);
    let stop = async {
        tokio::time::sleep(Duration::from_millis(500)).await;
        send.send_replace(signal_after);
    };
    let args = json!({"target": "one", "command": "ls"});
    let (got, ()) = tokio::join!(call_tool("fake_exec", &args, &ctx), stop);
    got.text
}

#[tokio::test(flavor = "multi_thread")]
async fn a_program_that_was_stopped_did_not_end_on_its_own() {
    assert_eq!(
        cut_folder("stopped-short", 0, "", true).await,
        "exit code: null\n--- stdout ---\nend see"
    );
    let long = cut_folder("stopped-long", 40_000, "", true).await;
    assert!(
        long.ends_with("line of output\nend see"),
        "{}",
        &long[long.len() - 80..]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_program_whose_output_was_cut_off_did_not_end_on_its_own() {
    assert_eq!(
        cut_folder("cut-off-short", 0, "leaves", false).await,
        "exit code: 0\n--- stdout ---\nend see"
    );
    let long = cut_folder("cut-off-long", 40_000, "leaves", false).await;
    assert!(
        long.ends_with("line of output\nend see"),
        "{}",
        &long[long.len() - 80..]
    );
}

// A tool of the session is left out when its name is that of a fixed tool, and when it comes twice.
#[test]
fn a_tool_of_the_session_with_a_taken_name_is_neither_listed_nor_routed() {
    let world = World::new("taken-names");
    world.session(json!([]));
    let entry = |tool: &str| {
        json!({"target": "jira", "tool": tool, "timeoutSeconds": 7,
            "definition": {"name": format!("jira__{tool}"), "description": "d", "inputSchema": {"type": "object"}}})
    };
    let file = json!({"version": 1, "pid": std::process::id(), "processStartedAt": null,
        "tools": [entry("fixed"), entry("twice"), entry("once"), entry("twice")]});
    world
        .dir
        .write("st/session/mcp-tools.json", ksp_base::js::stringify(&file));
    let names = |kinds: &Kinds| -> Vec<Value> {
        let tools = ksp_agent::tools::direct_tools(kinds, &world.env, None);
        tools.into_iter().map(|t| t.definition["name"].clone()).collect()
    };
    assert_eq!(names(&named_kinds()), [json!("jira__once")]);
    assert_eq!(names(&diff_kinds()), [json!("jira__fixed"), json!("jira__once")]);
}
