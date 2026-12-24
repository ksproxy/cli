//! The sessions of test/tunnel-run-start.test.js: targets whose client runs on the last server of their route. The port
//! has one kind of that way, sqlite behind a tunnel, which stands for the made-up kind of the JavaScript.

#[path = "support/compare.rs"]
mod compare;
#[path = "support/fake.rs"]
mod fake;
#[path = "support/kinds.rs"]
mod kinds;
#[path = "support/session.rs"]
mod session;
mod support;

use compare::{Call, Script, compare};
use kinds::{Client, all, call, inventory, logged, ready, rows, session_files, stop, until};
use ksp_start::signals::Signal;
use serde_json::{Value, json};
use session::{World, run};

const VERSION: &str = "3.45.1 2024-01-30 16:01:20 0123456789abcdef (64-bit)\n";
const JUMP: &str = "ssh -i .ssh/app_key opsuser@192.0.2.10";
const ROUTE_PARTS: [&str; 5] = ["bastion1", "bastion2", "app_key", "opsuser", "192.0.2.10"];
const REFUSED_ROUTE: &str = "ssh: connect to host 192.0.2.10 port 22: Connection refused";

fn target(name: &str, tunnel: Value) -> Value {
    json!({ "name": name, "file": "/srv/shop/shop.db", "allow": ["select 1", "regex(select .*)"], "tunnel": tunnel })
}

fn a() -> Value {
    target("a", json!({ "host": "bastion1" }))
}

fn b() -> Value {
    target("b", json!({ "host": "bastion1", "jumps": [JUMP] }))
}

fn c() -> Value {
    target("c", json!({ "host": "bastion2" }))
}

/// A world with these targets; the client that the server runs is a made-up script, which a file `run-fail` stands in
/// front of: its text is then what the ssh of the run says.
fn runs(targets: &[Value], extra: &[(&str, &str)]) -> (World, Client) {
    let mut world = World::new(&json!({}));
    inventory(&world, &json!({ "targets": { "sqlite": targets } }));
    let server = Client::new(&world.folder, "server-sqlite3", VERSION, "1\n");
    let (program, fail) = (server.program.clone(), world.folder.at("run-fail"));
    // Behind jumps the words are those of the last ssh, in one; without, each is a word of its own.
    let remote = format!(
        r#"[ ! -e '{fail}' ] || {{ cat '{fail}' >&2; exit 255; }}
case "$last" in *sqlite3\ *) set -- sqlite3 ${{last##*sqlite3 }} ;; *) while [ $# -gt 0 ] && [ "$1" != sqlite3 ]; do shift; done ;; esac
shift
[ -x '{program}' ] || {{ echo 'bash: line 1: sqlite3: command not found' >&2; exit 127; }}
exec '{program}' "$@""#
    );
    for (name, value) in [
        ("KSPROXY_FAKE_STREAM", remote.as_str()),
        ("KSPROXY_HEALTH_MS", "600000"),
        ("NO_COLOR", "1"),
    ]
    .iter()
    .chain(extra)
    {
        world.env.insert((*name).to_owned(), (*value).to_owned());
    }
    (world, server)
}

// The words of each run on a server, each word followed by `|`.
fn run_lines(world: &World) -> Vec<String> {
    let log = world.folder.read("ssh.log");
    log.lines()
        .filter(|line| line.starts_with("-F|/dev/null|"))
        .map(str::to_owned)
        .collect()
}

fn tunnel_sockets(world: &World) -> Vec<String> {
    let found = std::fs::read_dir(world.state("s")).into_iter().flatten().flatten();
    found
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with("tnl-"))
        .collect()
}

async fn ask(world: &World, target: &str, query: &str) -> (bool, String) {
    call(&world.env, "sqlite_query", json!({ "target": target, "query": query })).await
}

#[tokio::test(flavor = "multi_thread")]
async fn runs_targets_open_through_their_routes_a_call_runs_on_the_server_and_a_ctrl_c_closes_all() {
    let (world, server) = runs(&[a(), b(), c()], &[]);
    let running = run(&world.env, all(), |_| {});
    ready(&running).await;
    let err = running.err.text();
    let lines = rows(&err);
    for name in ["a", "b", "c"] {
        let start = format!("sqlt OPENING {name}");
        assert!(lines.iter().any(|line| line == &start), "{lines:?}");
    }
    let opening = logged(&world, "target_opening");
    assert_eq!(opening[0], "a /srv/shop/shop.db, read-only, through bastion1");
    assert_eq!(
        opening[1],
        "b /srv/shop/shop.db, read-only, through bastion1, then 1 jump"
    );
    assert!(!err.contains("bastion1") && !err.contains("shop.db"), "{err}");
    assert_eq!(tunnel_sockets(&world).len(), 2);
    let tried = run_lines(&world).len();
    let (is_error, answer) = ask(&world, "b", "select k1").await;
    assert!(!is_error, "{answer}");
    assert_eq!(server.ran().pop().expect("a run").stdin, "select k1");
    let lines = run_lines(&world);
    assert_eq!(lines.len(), tried + 1);
    let last = "|ssh -T -e none -o BatchMode=yes -o LogLevel=ERROR -i .ssh/app_key -o ConnectTimeout=10 opsuser@192.0.2.10 -- \
         sqlite3 -init /dev/null -safe -bail -batch -readonly /srv/shop/shop.db|";
    assert!(lines.last().expect("a run").ends_with(last), "{lines:?}");
    // The statement goes on standard input, never on a command line.
    for line in &lines {
        assert!(
            !line
                .split(|c: char| !c.is_ascii_alphanumeric())
                .any(|word| word == "k1"),
            "{line}"
        );
    }
    stop(running).await;
    assert!(tunnel_sockets(&world).is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_of_the_route_reaches_the_agent_also_when_the_ssh_of_a_run_fails() {
    let (world, _server) = runs(&[a(), b()], &[]);
    let running = run(&world.env, all(), |_| {});
    ready(&running).await;
    let mut answers = vec![call(&world.env, "list_targets", json!({})).await.1];
    for (name, query) in [("b", "select k1"), ("a", "select k2"), ("a", "delete from k1")] {
        answers.push(ask(&world, name, query).await.1);
    }
    assert!(answers[3].starts_with("REFUSED"), "{answers:?}");
    // A shared connection whose socket went, before a health check saw it: the agent gets the fixed text.
    let socket = tunnel_sockets(&world)[0].clone();
    std::fs::remove_file(world.state(&format!("s/{socket}"))).expect("removed");
    let (is_error, failed) = ask(&world, "b", "select k3").await;
    assert!(is_error && !failed.contains("Control socket"), "{failed}");
    assert!(
        failed.contains("the route to the server failed, or the program there ended with code 255"),
        "{failed}"
    );
    answers.push(failed);
    let calls: Vec<String> = world
        .log()
        .into_iter()
        .filter(|e| e["event"] == "call" || e["event"] == "list")
        .map(|e| ksp_base::js::stringify(&e))
        .collect();
    assert_eq!(calls.len(), 5);
    // `mcp.json` names this program, whose own name holds "tunnel".
    let own = std::env::current_exe().expect("this program");
    let files = session_files(&world).replace(own.to_str().expect("UTF-8"), "ksproxy");
    for text in answers.iter().chain(&calls).chain([&files]) {
        for part in ROUTE_PARTS.iter().chain(&["tunnel"]) {
            assert!(!text.contains(part), "{part} in {text}");
        }
    }
    let audit = std::fs::read_to_string(world.state("logs/audit.log")).expect("the log");
    for text in [audit, running.out.text(), running.err.text()] {
        for part in ["app_key", "opsuser", "192.0.2.10"] {
            assert!(!text.contains(part), "{part} in {text}");
        }
    }
    stop(running).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_trial_that_fails_skips_the_target_the_first_server_the_route_the_client() {
    let (route, _) = runs(&[a(), b()], &[]);
    std::fs::write(route.folder.at("run-fail"), format!("{REFUSED_ROUTE}\n")).expect("written");
    let (code, _, err) = run(&route.env, all(), |_| {}).ended().await;
    assert_eq!(code, Ok(1));
    assert!(err.contains("nothing could be opened"), "{err}");
    let why = format!("the route failed: {REFUSED_ROUTE}");
    assert_eq!(
        logged(&route, "target_skipped"),
        [format!("a {why}"), format!("b {why}")]
    );

    // The server has no client: the reason of the kind. A first server that fails: the text of ssh.
    let (missing, server) = runs(&[a(), c()], &[("KSPROXY_FAKE_FAIL", "bastion2")]);
    std::fs::remove_file(&server.program).expect("removed");
    let (code, _, err) = run(&missing.env, all(), |_| {}).ended().await;
    assert_eq!(code, Ok(1), "{err}");
    let mut skipped = logged(&missing, "target_skipped");
    skipped.sort();
    assert_eq!(
        skipped,
        ["a sqlite3 was not found on the server", "c ssh exited with code 255"]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_dead_shared_connection_makes_a_runs_target_down_and_a_call_on_it_is_refused() {
    let (world, _server) = runs(&[a()], &[("KSPROXY_HEALTH_MS", "200")]);
    let running = run(&world.env, all(), |_| {});
    ready(&running).await;
    assert!(!ask(&world, "a", "select k1").await.0);
    let socket = tunnel_sockets(&world)[0].clone();
    std::fs::remove_file(world.state(&format!("s/{socket}"))).expect("removed");
    until("the DOWN line", || logged(&world, "target_down").len() == 1).await;
    let said = logged(&world, "target_down").remove(0);
    let gone = "a the shared connection of its tunnel does not answer: if it stays down, run ksproxy reconnect a or \
                ksproxy start again";
    assert!(said == gone || said == "a sqlite is not answering", "{said}");
    assert_eq!(
        ask(&world, "a", "select k1").await,
        (
            true,
            "REFUSED (sqlite a): the connection to this target is down".to_owned()
        )
    );
    stop(running).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs Node: KSPROXY_NODE"]
async fn a_session_with_runs_targets_is_that_of_node() {
    let (ours, theirs) = (runs(&[a(), b(), c()], &[]).0, runs(&[a(), b(), c()], &[]).0);
    let call = |name: &str, query: &str| Call {
        kind: "sqlite",
        name: name.to_owned(),
        input: json!({ "query": query }),
    };
    let script = Script {
        format: None,
        calls: vec![call("a", "select 1"), call("b", "delete from t"), call("c", "select 2")],
        reconnects: ["a", "c"].map(str::to_owned).into(),
        stop: Signal::Interrupt,
    };
    compare(&ours, &theirs, &script).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_whose_work_folder_cannot_be_made_fails_without_a_path_and_the_next_one_runs() {
    let (world, _server) = runs(&[a()], &[]);
    let running = run(&world.env, all(), |_| {});
    ready(&running).await;
    assert!(!ask(&world, "a", "select k1").await.0);
    // A file where the folder of the runs belongs.
    let work = world.state("run");
    std::fs::remove_dir_all(&work).expect("removed");
    std::fs::write(&work, "").expect("written");
    let (is_error, failed) = ask(&world, "a", "select k2").await;
    assert!(is_error, "{failed}");
    assert_eq!(failed, "REFUSED (sqlite a): the call failed inside the session");
    std::fs::remove_file(&work).expect("removed");
    assert!(!ask(&world, "a", "select k3").await.0);
    stop(running).await;
}
