//! Whole sessions of `start` against the stand-in ssh.

#[path = "support/fake.rs"]
mod fake;
#[path = "support/session.rs"]
mod session;
mod support;

use ksp_start::start::StartOptions;
use serde_json::{Value, json};
use session::{World, run};

fn two_servers() -> Value {
    json!({ "targets": { "ssh": [
        { "name": "web1", "host": "web1.example.com", "allow": ["uptime"], "description": "the front" },
        { "name": "web2", "host": "web2.example.com", "allow": ["uptime", "df -h"] }
    ] } })
}

fn all() -> StartOptions {
    StartOptions {
        all: true,
        ..StartOptions::default()
    }
}

fn events(log: &[Value]) -> Vec<String> {
    log.iter()
        .map(|entry| {
            let text = |key: &str| entry[key].as_str().unwrap_or_default().to_owned();
            format!("{} {}", text("event"), text("target"))
                .trim_end_matches(' ')
                .to_owned()
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_start_opens_its_targets_writes_the_session_and_closes_at_a_ctrl_c() {
    let world = World::new(&two_servers());
    let running = run(&world.env, all(), |_| {});
    running.ready().await;
    let session = world.session().expect("a session");
    assert_eq!(session["pid"], u64::from(std::process::id()));
    assert_eq!(session["targets"].as_array().map(Vec::len), Some(2));
    assert_eq!(
        session["selected"],
        json!([{ "kind": "ssh", "name": "web1" }, { "kind": "ssh", "name": "web2" }])
    );
    assert!(
        std::fs::read_to_string(world.state("session/AGENT.md"))
            .expect("the agent file")
            .contains("web2")
    );
    assert!(std::fs::metadata(world.state("session/mcp.json")).is_ok());

    let (code, out, err) = running.stop().await;
    assert_eq!(code, Ok(0), "{err}");
    assert!(out.contains("Session folder: "), "{out}");
    assert!(
        out.contains("Connect your agent (once): ksproxy mcp-template claude"),
        "{out}"
    );
    assert_eq!(
        events(&world.log()),
        [
            "target_opening web1",
            "target_up web1",
            "target_opening web2",
            "target_up web2",
            "session_start",
            "session_closing",
            "session_end"
        ]
    );
    assert!(world.session().is_none(), "the session file is gone");
    let masters = world.folder.read("ssh.log");
    assert!(masters.lines().filter(|line| line.contains("|-O|exit|")).count() >= 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_target_that_does_not_open_is_skipped_and_a_start_with_none_ends_with_1() {
    let mut world = World::new(&two_servers());
    world.env.insert("KSPROXY_FAKE_FAIL".into(), "web2.example.com".into());
    let running = run(&world.env, all(), |_| {});
    running.ready().await;
    assert_eq!(
        world.session().expect("a session")["targets"].as_array().map(Vec::len),
        Some(1)
    );
    let (code, _, err) = running.stop().await;
    assert_eq!(code, Ok(0), "{err}");
    assert!(events(&world.log()).contains(&"target_skipped web2".to_owned()));

    let world = World::new(&two_servers());
    let mut env = world.env.clone();
    env.insert("KSPROXY_SSH".into(), "/bin/false".into());
    let (code, out, err) = run(&env, all(), |_| {}).ended().await;
    assert_eq!(code, Ok(1), "{err}");
    assert!(err.ends_with("nothing could be opened\n"), "{err}");
    assert_eq!(out, "");
}

#[tokio::test(flavor = "multi_thread")]
async fn what_stops_a_start_before_it_opens_anything_is_said_and_gives_1() {
    let world = World::new(&two_servers());
    let (code, _, err) = run(&world.env, StartOptions::default(), |_| {}).ended().await;
    assert_eq!(code, Ok(1));
    assert!(err.starts_with("no targets selected: use --ssh"), "{err}");

    let mut unknown = StartOptions::default();
    unknown.named.kinds.insert("ssh".into(), vec!["web9".into()]);
    let (code, _, err) = run(&world.env, unknown, |_| {}).ended().await;
    assert_eq!(code, Ok(1));
    assert_eq!(err, "unknown ssh target \"web9\"; known ssh targets: web1, web2\n");

    let mut none = StartOptions::default();
    none.named.ports = Some(Vec::new());
    let (code, _, err) = run(&world.env, none, |_| {}).ended().await;
    assert_eq!(code, Ok(1));
    assert_eq!(err, "nothing selected\n");

    let broken = World::new(&json!({ "targets": { "ssh": [{ "name": "web1" }] } }));
    let (code, _, err) = run(&broken.env, all(), |_| {}).ended().await;
    assert_eq!(code, Ok(1));
    assert!(err.contains("web1"), "{err}");

    let mut env = world.env.clone();
    env.insert("KSPROXY_PROJECT".into(), "No Such".into());
    let (code, _, _) = run(&env, all(), |_| {}).ended().await;
    assert!(
        code.expect_err("thrown").starts_with("--project"),
        "a broken project name"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_start_of_the_same_folder_is_refused_and_a_signal_names_the_reason() {
    let world = World::new(&two_servers());
    let running = run(&world.env, all(), |_| {});
    running.ready().await;
    let (code, _, err) = run(&world.env, all(), |_| {}).ended().await;
    assert_eq!(code, Ok(1));
    assert!(err.starts_with("a session is already running (pid "), "{err}");
    running.signals.send(ksp_start::signals::Signal::Terminate);
    let (code, _, err) = running.ended().await;
    assert_eq!(code, Ok(0));
    assert!(err.contains("terminated"), "{err}");
}
