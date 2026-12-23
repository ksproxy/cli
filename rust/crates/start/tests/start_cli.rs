//! test/start.test.js: whole sessions of `start` with a server and a cluster, against the stand-ins of ssh and kubectl.

#[path = "support/fake.rs"]
mod fake;
#[path = "support/kubectl.rs"]
mod kubectl;
#[path = "support/session.rs"]
mod session;
mod support;

use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::time::Duration;

use ksp_agent::tools::{CallContext, call_tool};
use ksp_base::{js, paths};
use ksp_start::signals::Signal;
use ksp_start::start::StartOptions;
use serde_json::{Value, json};
use session::{Running, World, run};

#[test]
fn fake_kubectl() {
    kubectl::proxy();
}

/// A port that nothing listens on now.
fn free_port() -> u16 {
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("a port");
    listener.local_addr().expect("a port").port()
}

fn listening(port: u16) -> bool {
    TcpStream::connect(("127.0.0.1", port)).is_ok()
}

struct Two {
    world: World,
    port: u16,
}

fn two() -> Two {
    two_with(&["uptime"])
}

// A server `web1` and a cluster `lab` behind a tunnel.
fn two_with(allow: &[&str]) -> Two {
    let (port, local) = (free_port(), free_port());
    let mut world = World::new(&json!({ "targets": {} }));
    let kubeconfig = world.folder.at("kube.yaml");
    std::fs::write(&kubeconfig, "apiVersion: v1\n").expect("a kubeconfig");
    let inventory = json!({ "targets": {
        "ssh": [{ "name": "web1", "host": "web1.example.com", "description": "web box", "allow": allow }],
        "kubernetes": [{
            "name": "lab", "kubeconfig": kubeconfig, "proxyPort": port,
            "tunnel": { "host": "tunhost", "localPort": local, "remote": "127.0.0.1:6443" },
            "description": "lab cluster", "allow": ["get ..."],
        }],
    } });
    std::fs::write(world.folder.at("c/inventory.json"), js::stringify(&inventory)).expect("written");
    let script = world.folder.script("kubectl", kubectl::SCRIPT);
    let own = std::env::current_exe().expect("this program");
    let settings = [
        ("KSPROXY_KUBECTL", script.as_str()),
        ("KSP_EXE", own.to_str().expect("UTF-8")),
        ("KSPROXY_FAKE_SHELL", "1"),
    ];
    for (name, value) in settings {
        world.env.insert(name.to_owned(), value.to_owned());
    }
    Two { world, port }
}

fn all() -> StartOptions {
    StartOptions {
        all: true,
        ..StartOptions::default()
    }
}

fn only(kind: &str, name: &str) -> StartOptions {
    let mut options = StartOptions::default();
    options.named.kinds.insert(kind.into(), vec![name.into()]);
    options
}

// One call of a tool as `ksproxy mcp` makes it.
async fn call(world: &World, tool: &str, args: Value) -> (bool, String) {
    let kinds = ksp_kinds::all();
    let link = ksp_wire::broker::Link;
    let stderr = |_: &str| {};
    let key_file = |_: &ksp_base::Env| None;
    let ctx = CallContext::new(&kinds, &link, &world.env, &stderr, &key_file);
    let answer = call_tool(tool, &args, &ctx).await;
    (answer.is_error, answer.text)
}

// A line of the screen without its time and with one space between its words.
fn rows(text: &str) -> Vec<String> {
    text.lines()
        .map(|line| {
            let words: Vec<&str> = js::split_space(line)
                .into_iter()
                .filter(|word| !word.is_empty())
                .collect();
            let timed = words.first().is_some_and(|word| word.matches(':').count() == 2);
            words.get(usize::from(timed)..).unwrap_or_default().join(" ")
        })
        .collect()
}

fn mode(path: &str) -> u32 {
    std::fs::metadata(path).expect("there").permissions().mode() & 0o777
}

fn sockets(world: &World) -> Vec<String> {
    let found = std::fs::read_dir(world.state("s")).into_iter().flatten().flatten();
    found
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect()
}

async fn until(what: &str, done: impl Fn() -> bool) {
    let started = std::time::Instant::now();
    while !done() {
        assert!(started.elapsed() < Duration::from_secs(60), "waited for {what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

async fn row(running: &Running, wanted: &str) {
    until(wanted, || {
        let mut all = rows(&running.out.text());
        all.extend(rows(&running.err.text()));
        all.iter().any(|line| line.starts_with(wanted))
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn all_opens_the_targets_serves_the_session_and_shuts_down_cleanly() {
    let two = two();
    let world = &two.world;
    let running = run(&world.env, all(), |_| {});
    running.ready().await;
    let (out, err) = (running.out.text(), running.err.text());
    assert!(out.contains("Session folder:"), "{out}");
    assert!(
        out.contains("Connect your agent (once): ksproxy mcp-template claude\n"),
        "{out}"
    );
    assert!(!out.contains("mcpServers"));
    assert!(rows(&err).contains(&"ssh UP web1 web box 1 rule".to_owned()), "{err}");
    assert!(
        rows(&err).contains(&"kube UP lab lab cluster 1 rule".to_owned()),
        "{err}"
    );

    let session = world.session().expect("a session");
    assert_eq!(session["pid"], u64::from(std::process::id()));
    assert_eq!(session["version"], 1);
    let targets: Vec<String> = session["targets"]
        .as_array()
        .expect("targets")
        .iter()
        .map(|t| format!("{}:{}:{}", t["kind"], t["name"], t["state"]).replace('"', ""))
        .collect();
    assert_eq!(targets, ["ssh:web1:up", "kubernetes:lab:up"]);
    assert_eq!(session["targets"][1]["proxyPort"], two.port);
    assert_eq!(session["targets"][1]["tunnel"]["host"], "tunhost");
    let read = |name: &str| std::fs::read_to_string(world.state(&format!("session/{name}"))).expect(name);
    assert!(read("ssh_config").contains("Host web1"));
    assert!(read("kubeconfig").contains(&format!("http://127.0.0.1:{}", two.port)));
    assert!(read("mcp.json").contains("\"ksproxy\""));
    assert!(read("AGENT.md").contains("web1") && read("AGENT.md").contains("lab"));
    for name in ["ssh-web1", "tun-lab"] {
        assert!(sockets(world).iter().any(|file| file == name), "{name}");
    }
    for entry in std::fs::read_dir(world.state("session")).expect("the folder").flatten() {
        let text = std::fs::read_to_string(entry.path()).unwrap_or_default();
        assert!(!text.contains("token"), "{:?} mentions a token", entry.file_name());
    }
    assert_eq!(mode(&world.state("session")), 0o700);
    assert_eq!(mode(&world.state("session/session.json")), 0o600);

    let (is_error, text) = call(world, "ssh_exec", json!({ "server": "web1", "command": "uptime" })).await;
    assert!(!is_error, "{text}");
    row(&running, "ssh web1 ok").await;
    let (is_error, _) = call(
        world,
        "kubectl",
        json!({ "cluster": "lab", "args": ["get", "secrets"] }),
    )
    .await;
    assert!(is_error);
    row(&running, "kube lab DENIED get secrets [secret resource]").await;

    let (code, _, err) = run(&world.env, all(), |_| {}).ended().await;
    assert_eq!(code, Ok(1));
    assert!(err.contains("already running"), "{err}");
    assert!(world.session().is_some(), "a refused start leaves the live session");

    let (code, _, err) = running.stop().await;
    assert_eq!(code, Ok(0), "{err}");
    assert!(world.session().is_none());
    assert_eq!(sockets(world), Vec::<String>::new());
    assert!(!listening(two.port));
    assert!(rows(&err).contains(&"-- session CLOSING Ctrl-C".to_owned()), "{err}");
    assert!(
        rows(&err).contains(&"-- session CLOSED 2 calls: 1 ok, 0 failed, 1 denied".to_owned()),
        "{err}"
    );
    assert_eq!(mode(&world.state("logs/audit.log")), 0o600);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_terminate_and_a_hang_up_shut_down_the_same_way() {
    for (signal, reason) in [(Signal::Terminate, "terminated"), (Signal::HangUp, "terminal closed")] {
        let two = two();
        let running = run(&two.world.env, all(), |_| {});
        running.ready().await;
        assert!(listening(two.port));
        running.signals.send(signal);
        let (code, _, err) = running.ended().await;
        assert_eq!(code, Ok(0), "{err}");
        let rows = rows(&err);
        assert!(rows.contains(&format!("-- session CLOSING {reason}")), "{err}");
        assert!(
            rows.contains(&"-- session CLOSED 0 calls: 0 ok, 0 failed, 0 denied".to_owned()),
            "{err}"
        );
        assert!(two.world.session().is_none());
        assert_eq!(sockets(&two.world), Vec::<String>::new());
        assert!(!listening(two.port));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stale_session_and_a_stale_socket_are_cleaned_and_replaced() {
    let two = two();
    let world = &two.world;
    for dir in [world.state("session"), world.state("s"), world.state("logs")] {
        paths::ensure_dir(&dir).expect("made");
    }
    let stale = json!({ "version": 1, "pid": 4_248_625, "targets": [] });
    std::fs::write(world.state("session/session.json"), js::stringify(&stale)).expect("written");
    std::fs::write(world.state("session/old.log"), "x").expect("written");
    std::fs::write(world.state("logs/audit.log"), "{\"ts\":\"2026-01-01T00:00:00.000Z\"}\n").expect("written");
    std::fs::write(world.state("s/ssh-leftover"), "").expect("written");
    // A file that no kind knows.
    std::fs::write(world.state("s/other"), "").expect("written");
    let running = run(&world.env, only("ssh", "web1"), |_| {});
    running.ready().await;
    let session = world.session().expect("a session");
    assert_eq!(session["pid"], u64::from(std::process::id()));
    assert_eq!(session["targets"][0]["name"], "web1");
    assert!(!std::path::Path::new(&world.state("session/old.log")).exists());
    assert!(!std::path::Path::new(&world.state("s/ssh-leftover")).exists());
    let asked = world.folder.read("ssh.log");
    let closed = asked
        .lines()
        .any(|line| line.contains("|-O|exit|") && line.contains("ssh-leftover"));
    assert!(closed, "{asked}");
    let log = std::fs::read_to_string(world.state("logs/audit.log")).expect("the log");
    assert!(log.contains("2026-01-01"));
    assert!(!running.out.text().contains("2026-01-01"), "old lines are not shown");
    let since = session["processStartedAt"].as_f64().expect("a time");
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("after 1970");
    assert!(since <= now.as_millis() as f64, "{since}");
    assert!(!std::path::Path::new(&world.state("s/other")).exists());
    // And one that appears while the session runs goes at its end.
    std::fs::write(world.state("s/late"), "").expect("written");
    assert_eq!(running.stop().await.0, Ok(0));
    assert_eq!(sockets(world), Vec::<String>::new());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_start_that_can_open_nothing_says_so_and_gives_1() {
    let mut two = two();
    two.world
        .env
        .insert("KSPROXY_FAKE_FAIL".into(), "web1.example.com".into());
    let (code, _, err) = run(&two.world.env, only("ssh", "web1"), |_| {}).ended().await;
    assert_eq!(code, Ok(1));
    assert!(err.contains("nothing could be opened"), "{err}");
    assert!(
        rows(&err).contains(&"ssh SKIPPED web1 web box ssh exited with code 255".to_owned()),
        "{err}"
    );
    assert!(two.world.session().is_none());

    // With the cluster too, the one that failed is skipped and the other stays up.
    let running = run(&two.world.env, all(), |_| {});
    running.ready().await;
    let session = two.world.session().expect("a session");
    assert_eq!(session["targets"].as_array().map(Vec::len), Some(1));
    assert_eq!(session["targets"][0]["name"], "lab");
    let config = std::fs::read_to_string(two.world.state("session/ssh_config")).unwrap_or_default();
    assert!(!config.contains("web1"), "{config}");
    assert_eq!(running.stop().await.0, Ok(0));
    assert!(!listening(two.port));
}

#[tokio::test(flavor = "multi_thread")]
async fn one_session_prints_its_lines_reports_down_and_up_and_closes_with_counts() {
    let mut two = two();
    two.world.env.insert("KSPROXY_HEALTH_MS".into(), "300".into());
    let world = &two.world;
    let running = run(&world.env, all(), |_| {});
    running.ready().await;
    let ready = format!("-- session READY 2 targets, pid {}", std::process::id());
    // It comes after the last lines.
    row(&running, &ready).await;
    let (out, err) = (running.out.text(), running.err.text());
    assert!(out.starts_with("Session folder: "), "{out}");
    let at = |text: &str, wanted: &str| rows(text).iter().position(|line| line == wanted);
    assert!(at(&out, &ready).is_some(), "{out}");
    let before = out.find("Leave this running").expect("the hint");
    assert!(before < out.find("READY").expect("ready"), "{out}");
    let opening = [
        "ssh OPENING web1 web box",
        "ssh UP web1 web box 1 rule",
        "kube OPENING lab lab cluster",
        "kube UP lab lab cluster 1 rule",
    ]
    .map(|wanted| at(&err, wanted));
    assert!(opening.iter().all(Option::is_some), "{err}");
    assert!(opening.is_sorted(), "{err}");
    assert!(!out.contains("OPENING") && !err.contains("web1.example.com"), "{err}");

    assert!(
        !call(world, "ssh_exec", json!({ "server": "web1", "command": "uptime" }))
            .await
            .0
    );
    assert!(
        call(world, "ssh_exec", json!({ "server": "web1", "command": "id" }))
            .await
            .0
    );
    row(&running, "ssh web1 DENIED id [not on allowlist]").await;
    assert!(!running.out.text().contains('\u{1b}'), "no colour on a pipe");
    assert!(!running.out.text().contains("(rule:"), "the rule is for --verbose");

    let socket = world.state("s/ssh-web1");
    std::fs::remove_file(&socket).expect("lost");
    row(&running, "ssh web1 DOWN connection lost").await;
    std::fs::write(&socket, "").expect("back");
    row(&running, "ssh web1 UP connection is back").await;
    assert_eq!(running.err.text().matches("DOWN").count(), 1, "one DOWN only");

    let (code, out, err) = running.stop().await;
    assert_eq!(code, Ok(0), "{err}");
    let last: Vec<String> = rows(&err).into_iter().rev().take(2).collect();
    assert_eq!(
        last,
        [
            "-- session CLOSED 2 calls: 1 ok, 0 failed, 1 denied",
            "-- session CLOSING Ctrl-C"
        ]
    );
    assert!(!out.contains("CLOSING") && !out.contains("STARTED") && !err.contains("STARTED"));
    let entries = world.log();
    let events: Vec<&str> = entries
        .iter()
        .filter_map(|entry| entry["event"].as_str())
        .filter(|event| *event != "call")
        .collect();
    assert_eq!(
        events,
        [
            "target_opening",
            "target_up",
            "target_warn",
            "target_opening",
            "target_up",
            "session_start",
            "call_start",
            "target_down",
            "target_recovered",
            "session_closing",
            "session_end"
        ]
    );
    let of = |event: &str| entries.iter().find(|entry| entry["event"] == event).expect("there");
    assert_eq!(of("session_start")["pid"], u64::from(std::process::id()));
    assert_eq!(
        of("session_start")["targets"],
        json!([{ "kind": "ssh", "name": "web1", "state": "up" }, { "kind": "kube", "name": "lab", "state": "up" }])
    );
    assert_eq!(of("target_down")["message"], "connection lost");
    assert_eq!(of("session_end")["message"], "2 calls: 1 ok, 0 failed, 1 denied");
    let count = |key: &str| of("session_end")[key].as_u64();
    assert_eq!(
        (count("ok"), count("failed"), count("denied")),
        (Some(1), Some(0), Some(1))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn verbose_adds_the_rule_and_sizes_and_a_failed_call_is_counted() {
    let two = two_with(&["uptime", "false"]);
    let world = &two.world;
    let mut options = only("ssh", "web1");
    options.verbose = true;
    let running = run(&world.env, options, |_| {});
    running.ready().await;
    call(world, "ssh_exec", json!({ "server": "web1", "command": "uptime" })).await;
    call(world, "ssh_exec", json!({ "server": "web1", "command": "false" })).await;
    row(&running, "ssh web1 exit 1").await;
    let out = running.out.text();
    assert!(out.contains("uptime  (rule: allow[0] uptime, out "), "{out}");
    assert!(out.contains("false  (rule: allow[1] false, out 0B, err 0B)"), "{out}");
    let (code, _, err) = running.stop().await;
    assert_eq!(code, Ok(0), "{err}");
    assert!(err.contains("2 calls: 1 ok, 1 failed, 0 denied"), "{err}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_timed_out_call_and_one_without_its_program_are_shown_and_counted_as_failed() {
    let two = two_with(&["uptime", "sleep 30"]);
    let world = &two.world;
    let running = run(&world.env, only("ssh", "web1"), |_| {});
    running.ready().await;
    let slow = json!({ "server": "web1", "command": "sleep 30", "timeout_seconds": 1 });
    call(world, "ssh_exec", slow).await;
    let mut gone = World {
        folder: fake::Folder::new(),
        env: world.env.clone(),
    };
    gone.env.insert("KSPROXY_SSH".into(), world.folder.at("no-such-ssh"));
    call(&gone, "ssh_exec", json!({ "server": "web1", "command": "uptime" })).await;
    row(&running, "ssh web1 TIMEOUT").await;
    row(&running, "ssh web1 ERROR").await;
    let (code, _, err) = running.stop().await;
    assert_eq!(code, Ok(0), "{err}");
    assert!(err.contains("2 calls: 0 ok, 2 failed, 0 denied"), "{err}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cluster_that_is_not_up_is_a_warn_line_and_its_empty_allow_list_too() {
    for (status, said, state) in [
        ("401", "token rejected by the cluster", "auth"),
        ("500", "cluster did not answer, see kube-lab.log", "fail"),
    ] {
        let mut two = two();
        two.world.env.insert("KSP_FAKE_STATUS".into(), status.into());
        let file = two.world.folder.at("c/inventory.json");
        let text = std::fs::read_to_string(&file).expect("the inventory");
        std::fs::write(&file, text.replace("[\"get ...\"]", "[]")).expect("written");
        let running = run(&two.world.env, only("kubernetes", "lab"), |_| {});
        running.ready().await;
        let err = running.err.text();
        let lines = rows(&err);
        let warn = |text: &str| lines.iter().any(|l| *l == format!("kube WARN lab {text}"));
        assert!(warn(said), "{err}");
        assert!(warn("allowlist is empty, every command will be refused"), "{err}");
        assert!(!lines.iter().any(|l| l.starts_with("kube UP")), "{err}");
        let log = two.world.log();
        let started = log.iter().find(|e| e["event"] == "session_start").expect("started");
        assert_eq!(started["targets"][0]["state"], state);
        assert_eq!(running.stop().await.0, Ok(0));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_ssh_target_with_an_empty_allow_list_warns_before_it_opens() {
    let two = two_with(&[]);
    let running = run(&two.world.env, only("ssh", "web1"), |_| {});
    running.ready().await;
    let lines = rows(&running.err.text());
    let at = |wanted: &str| lines.iter().position(|line| line.starts_with(wanted));
    let warn = at("ssh WARN web1 allowlist is empty, every command will be refused");
    let opening = at("ssh OPENING web1");
    assert!(warn.is_some() && opening.is_some() && warn < opening, "{lines:?}");
    assert_eq!(running.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_log_over_5_mib_is_rotated_at_a_start_and_a_small_one_is_not() {
    const SIZE: u64 = 6 * 1024 * 1024;
    let two = two();
    let world = &two.world;
    paths::ensure_dir(&world.state("logs")).expect("made");
    std::fs::write(world.state("logs/audit.log"), vec![b' '; SIZE as usize]).expect("written");
    let rotated = || -> Vec<u64> {
        let found = std::fs::read_dir(world.state("logs")).expect("the logs");
        found
            .flatten()
            .filter(|entry| entry.file_name().to_string_lossy().starts_with("audit-"))
            .map(|entry| entry.metadata().expect("its size").len())
            .collect()
    };
    for _ in 0..2 {
        let running = run(&world.env, only("ssh", "web1"), |_| {});
        running.ready().await;
        assert_eq!(rotated(), [SIZE]);
        assert!(std::fs::metadata(world.state("logs/audit.log")).expect("the log").len() < 8192);
        assert_eq!(running.stop().await.0, Ok(0));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_health_check_never_runs_two_checks_at_once_and_does_not_delay_the_end() {
    let mut two = two();
    let trace = two.world.folder.at("trace");
    let ssh = two.world.env["KSPROXY_SSH"].clone();
    let slow = format!(
        "#!/bin/sh\ncase \"$*\" in *'-O check'*) echo begin >> '{trace}'; sleep 0.5; echo end >> '{trace}' ;; esac\nexec '{ssh}' \"$@\"\n"
    );
    let slow = two.world.folder.script("slow-ssh", &slow);
    two.world.env.insert("KSPROXY_SSH".into(), slow);
    two.world.env.insert("KSPROXY_HEALTH_MS".into(), "200".into());
    let running = run(&two.world.env, only("ssh", "web1"), |_| {});
    running.ready().await;
    let begins = || two.world.folder.read("trace").matches("begin").count();
    let before = begins();
    until("three health checks", || begins() >= before + 3).await;
    let (code, _, err) = running.stop().await;
    assert_eq!(code, Ok(0), "{err}");
    let words = two.world.folder.read("trace");
    assert!(!words.contains("begin\nbegin"), "two checks overlapped: {words}");
    assert!(!err.contains("DOWN"), "{err}");
    assert!(rows(&err).last().is_some_and(|line| line.contains("CLOSED")), "{err}");
}
