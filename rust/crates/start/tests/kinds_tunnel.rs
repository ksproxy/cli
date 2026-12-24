//! The sessions of test/tunnel-start.test.js: `start` with targets behind a tunnel, of a made-up kind that stands for the
//! stream and listener kinds of the JavaScript, against the stand-in ssh whose streams reach a service on this machine.

#[path = "support/fake.rs"]
mod fake;
#[path = "support/kinds.rs"]
mod kinds;
#[path = "support/relay.rs"]
mod relay;
#[path = "support/session.rs"]
mod session;
mod support;
#[path = "support/tunnelled.rs"]
mod tunnelled;

use std::sync::Arc;
use std::time::Duration;

use kinds::{all, call, inventory, logged, ready, rows, session_files, stop, until};
use ksp_base::traits::{Kind, Kinds, TunnelWay};
use ksp_base::{Env, paths};
use ksp_start::signals::Signal;
use ksp_start::start::Host;
use serde_json::{Value, json};
use session::{Running, World, run};
use tunnelled::{Service, Steer, Tunnelled, lock};

const JUMP: &str = "ssh -i .ssh/app_key opsuser@192.0.2.10";
const PARTS: [&str; 6] = [
    "bastion1",
    "bastion2",
    "app_key",
    "opsuser",
    "192.0.2.10",
    "svc.example.com",
];

#[test]
fn relay_process() {
    relay::relay();
}

fn target(name: &str, tunnel: Value) -> Value {
    json!({ "name": name, "allow": ["say *"], "tunnel": tunnel })
}

fn a() -> Value {
    target("a", json!({ "host": "bastion1" }))
}

fn b() -> Value {
    let mut b = target("b", json!({ "host": "bastion1", "jumps": [JUMP] }));
    b["description"] = "checked".into();
    b
}

fn c() -> Value {
    target("c", json!({ "host": "bastion2" }))
}

struct Behind {
    world: World,
    service: Service,
    kind: Arc<dyn Kind>,
    steer: Arc<Steer>,
}

async fn behind(way: TunnelWay, closes: bool, targets: &[Value], ssh: bool, extra: &[(&str, &str)]) -> Behind {
    let service = Service::start().await;
    let mut world = World::new(&json!({}));
    let web = json!({ "name": "web1", "host": "web1.example.com", "allow": ["uptime"] });
    let ssh = if ssh { vec![web] } else { Vec::new() };
    inventory(&world, &json!({ "targets": { "ssh": ssh, "echo": targets } }));
    world.env = world.folder.env_with_streams(service.port, relay::SCRIPT);
    for (name, value) in [("KSPROXY_HEALTH_MS", "600000"), ("NO_COLOR", "1")].iter().chain(extra) {
        world.env.insert((*name).to_owned(), (*value).to_owned());
    }
    let steer = Arc::new(Steer::default());
    let kind: Arc<dyn Kind> = Arc::new(Tunnelled {
        way,
        closes,
        brokered: true,
        steer: steer.clone(),
    });
    Behind {
        world,
        service,
        kind,
        steer,
    }
}

impl Behind {
    fn start_env(&self, env: &Env) -> Running {
        let kind = self.kind.clone();
        run(env, all(), |host: &mut Host| {
            let ssh = host
                .kinds
                .0
                .iter()
                .find(|kind| kind.names().key == "ssh")
                .expect("ssh")
                .clone();
            host.kinds = Arc::new(Kinds(vec![ssh, kind]));
        })
    }

    fn start(&self) -> Running {
        self.start_env(&self.world.env)
    }

    // What ssh was asked, as short texts: `master`, `check` and `exit` HOST of a shared connection.
    fn events(&self) -> Vec<String> {
        let log = self.world.folder.read("ssh.log");
        log.lines()
            .filter_map(|line| {
                let words: Vec<&str> = line.split('|').filter(|word| !word.is_empty()).collect();
                let host = *words.last()?;
                if words.first() == Some(&"-M") {
                    return Some(format!("master {host}"));
                }
                let at = words.iter().position(|word| *word == "-O")?;
                Some(format!("{} {host}", words.get(at + 1)?))
            })
            .filter(|event| !event.ends_with("web1.example.com"))
            .collect()
    }

    fn count(&self, what: &str) -> usize {
        self.steer.said().iter().filter(|word| *word == what).count()
    }

    fn sockets(&self) -> Vec<String> {
        let found = std::fs::read_dir(self.world.state("s")).into_iter().flatten().flatten();
        found
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.starts_with("tnl-"))
            .collect()
    }

    // Every run of a stream ended.
    async fn no_child_left(&self) {
        until("every ssh to end", || {
            self.world.folder.pids().into_iter().all(ksp_base::session::pid_gone)
        })
        .await;
    }
}

fn names(world: &World) -> Vec<String> {
    let session = world.session().expect("a session");
    let targets = session["targets"].as_array().expect("targets");
    targets
        .iter()
        .filter_map(|t| t["name"].as_str().map(str::to_owned))
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_first_servers_open_one_at_a_time_then_each_target_and_a_ctrl_c_closes_all() {
    let behind = behind(TunnelWay::Streams, true, &[a(), c(), b()], true, &[]).await;
    let running = behind.start();
    ready(&running).await;
    let opened = behind.events();
    let wanted = ["master bastion1", "check bastion1", "master bastion2", "check bastion2"];
    let firsts: Vec<&str> = opened
        .iter()
        .map(String::as_str)
        .filter(|e| !e.starts_with("exit"))
        .collect();
    assert_eq!(firsts, wanted);
    assert_eq!(
        opened[..4],
        ["exit bastion1", "master bastion1", "check bastion1", "exit bastion2"]
    );
    let log = behind.world.folder.read("ssh.log");
    assert!(log.find("web1.example.com").expect("web1") < log.find("bastion1").expect("bastion1"));
    assert_eq!(behind.steer.said(), ["tunnel_to", "doctor", "open"].repeat(3));
    let err = running.err.text();
    let lines = rows(&err);
    assert!(lines.iter().any(|line| line == "echo OPENING a"), "{lines:?}");
    assert!(lines.iter().any(|line| line == "echo OPENING b checked"), "{lines:?}");
    assert!(!err.contains("bastion1"), "{err}");
    let opening = logged(&behind.world, "target_opening");
    assert!(opening.contains(&"a echo, through bastion1".to_owned()), "{opening:?}");
    assert!(
        opening.contains(&"b echo, through bastion1, then 1 jump".to_owned()),
        "{opening:?}"
    );
    assert!(
        logged(&behind.world, "target_warn")
            .iter()
            .all(|line| !line.contains("certificate"))
    );
    assert_eq!(behind.sockets().len(), 2);
    let before = behind.events().len();
    stop(running).await;
    assert_eq!(behind.count("close"), 3);
    let closing = behind.events().split_off(before);
    assert_eq!(closing, ["exit bastion1", "exit bastion2"]);
    behind.no_child_left().await;
    assert!(behind.world.folder.pids().len() >= 3);
    assert!(behind.sockets().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_first_server_that_failed_skips_every_target_behind_it_and_the_others_open() {
    let behind = behind(
        TunnelWay::Streams,
        true,
        &[a(), c(), b()],
        true,
        &[("KSPROXY_FAKE_FAIL", "bastion2")],
    )
    .await;
    let running = behind.start();
    ready(&running).await;
    assert_eq!(logged(&behind.world, "target_skipped"), ["c ssh exited with code 255"]);
    assert_eq!((behind.count("tunnel_to"), behind.count("open")), (2, 2));
    assert_eq!(names(&behind.world), ["web1", "a", "b"]);
    stop(running).await;
    behind.no_child_left().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_trial_that_fails_skips_the_target_and_its_open_never_runs_the_route_then_the_service() {
    let refused = "channel 0: open failed: connect failed: Connection refused";
    let route = behind(TunnelWay::Listener, true, &[a(), b()], true, &[]).await;
    let mut env = route.world.env.clone();
    env.insert("KSPROXY_FAKE_STREAM".into(), format!("echo '{refused}' >&2; exit 255"));
    let running = route.start_env(&env);
    ready(&running).await;
    stop(running).await;
    let why = format!("the route failed: {refused}");
    assert_eq!(
        logged(&route.world, "target_skipped"),
        [format!("a {why}"), format!("b {why}")]
    );
    assert_eq!(route.count("open"), 0);
    route.no_child_left().await;

    let quiet = behind(TunnelWay::Listener, true, &[a(), b()], true, &[]).await;
    *lock(&quiet.service.silent) = true;
    let running = quiet.start();
    ready(&running).await;
    stop(running).await;
    let silent = "the service did not answer through the tunnel: no answer to PING";
    assert_eq!(
        logged(&quiet.world, "target_skipped"),
        [format!("a {silent}"), format!("b {silent}")]
    );
    assert_eq!(quiet.count("open"), 0);
    quiet.no_child_left().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_during_the_first_servers_closes_what_opened_and_opens_no_target() {
    let behind = behind(TunnelWay::Streams, true, &[a(), c()], false, &[]).await;
    let mut env = behind.world.env.clone();
    let waits = behind.world.folder.at("wait");
    std::fs::write(&waits, "").expect("written");
    env.insert("KSPROXY_FAKE_MASTERWAIT".into(), waits.clone());
    let running = behind.start_env(&env);
    until("the first server", || {
        behind.events().iter().any(|e| e == "master bastion1")
    })
    .await;
    running.signals.send(Signal::Interrupt);
    tokio::time::sleep(Duration::from_millis(100)).await;
    std::fs::remove_file(&waits).expect("removed");
    let (code, _, err) = running.ended().await;
    assert_eq!(code, Ok(0), "{err}");
    let events = behind.events();
    assert!(!events.iter().any(|e| e.ends_with("bastion2")), "{events:?}");
    assert_eq!(events.last().map(String::as_str), Some("exit bastion1"));
    assert!(behind.steer.said().is_empty());
    assert!(behind.sockets().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_during_the_trial_closes_the_tunnel_and_open_never_runs() {
    let mut second = b();
    second["name"] = "b2".into();
    let behind = behind(TunnelWay::Listener, true, &[b(), second], true, &[]).await;
    *lock(&behind.steer.doctor_waits) = Duration::from_secs(600);
    let running = behind.start();
    until("the trial", || behind.count("doctor") == 1).await;
    let (code, _, err) = running.stop().await;
    assert_eq!(code, Ok(0), "{err}");
    assert_eq!(behind.steer.said(), ["tunnel_to", "doctor"]);
    behind.no_child_left().await;
    assert!(behind.sockets().is_empty());
    assert_eq!(behind.events().last().map(String::as_str), Some("exit bastion1"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_during_open_closes_again_a_kind_with_a_close_and_one_without() {
    for (way, closes, target) in [(TunnelWay::Listener, true, b()), (TunnelWay::Streams, false, a())] {
        let behind = behind(way, closes, &[target], true, &[]).await;
        *lock(&behind.steer.open_waits) = Duration::from_millis(300);
        let running = behind.start();
        until("the open", || behind.count("open") == 1).await;
        let (code, _, err) = running.stop().await;
        assert_eq!(code, Ok(0), "{err}");
        assert_eq!(behind.count("close"), usize::from(closes), "{:?}", behind.steer.said());
        let tunnel = lock(&behind.steer.tunnels).pop().expect("the tunnel");
        assert!(tunnel.hold().is_none(), "closed");
        behind.no_child_left().await;
        assert!(behind.sockets().is_empty());
        assert_eq!(behind.events().last().map(String::as_str), Some("exit bastion1"));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_dead_shared_connection_makes_its_targets_down_and_they_stay_down() {
    let behind = behind(
        TunnelWay::Streams,
        true,
        &[a(), b()],
        true,
        &[("KSPROXY_HEALTH_MS", "200")],
    )
    .await;
    let running = behind.start();
    ready(&running).await;
    let rounds = || behind.events().iter().filter(|e| *e == "check bastion1").count();
    until("a health round", || rounds() >= 3).await;
    let socket = behind.sockets()[0].clone();
    std::fs::remove_file(behind.world.state(&format!("s/{socket}"))).expect("removed");
    until("the DOWN lines", || logged(&behind.world, "target_down").len() == 2).await;
    let downs = logged(&behind.world, "target_down");
    let gone = |name: &str| {
        format!(
            "{name} the shared connection of its tunnel does not answer: if it stays down, run ksproxy reconnect {name} \
             or ksproxy start again"
        )
    };
    assert!(downs.contains(&gone("a")) || downs.contains(&gone("b")), "{downs:?}");
    let checks = || behind.events().iter().filter(|e| *e == "check bastion1").count();
    let now = checks();
    until("three more rounds", || checks() >= now + 6).await;
    assert!(logged(&behind.world, "target_recovered").is_empty());
    assert_eq!(logged(&behind.world, "target_down").len(), 2);
    assert_eq!(behind.events().iter().filter(|e| *e == "master bastion1").count(), 1);
    assert!(behind.sockets().is_empty());
    stop(running).await;
    behind.no_child_left().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_shared_connection_whose_check_fails_once_comes_back_down_then_up() {
    let behind = behind(
        TunnelWay::Listener,
        true,
        &[b()],
        false,
        &[("KSPROXY_HEALTH_MS", "200")],
    )
    .await;
    let once = behind.world.folder.at("fail-once");
    let mut env = behind.world.env.clone();
    env.insert("KSPROXY_FAKE_CHECKONCE".into(), once.clone());
    let running = behind.start_env(&env);
    ready(&running).await;
    let rounds = || behind.events().iter().filter(|e| *e == "check bastion1").count();
    until("a health round", || rounds() >= 3).await;
    std::fs::write(&once, "").expect("written");
    until("the UP line", || logged(&behind.world, "target_recovered").len() == 1).await;
    assert!(!std::path::Path::new(&once).exists(), "the stand-in failed one check");
    assert_eq!(
        logged(&behind.world, "target_down"),
        [
            "b the shared connection of its tunnel does not answer: if it stays down, run ksproxy reconnect b or ksproxy \
          start again"
        ]
    );
    let lines = rows(&running.err.text());
    let down = lines
        .iter()
        .position(|line| line.starts_with("echo b DOWN"))
        .expect("DOWN");
    let up = lines
        .iter()
        .rposition(|line| line.starts_with("echo b UP"))
        .expect("UP");
    assert!(down < up, "{lines:?}");
    let tunnel = lock(&behind.steer.tunnels).first().cloned().expect("the tunnel");
    assert!(tunnel.hold().is_some(), "the gate of the listener opens again");
    assert_eq!(behind.events().iter().filter(|e| *e == "master bastion1").count(), 1);
    stop(running).await;
    behind.no_child_left().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_of_the_route_or_the_port_reaches_the_agent() {
    let behind = behind(TunnelWay::Listener, true, &[a(), b()], true, &[]).await;
    let running = behind.start();
    ready(&running).await;
    let ports: Vec<String> = lock(&behind.steer.tunnels)
        .iter()
        .filter_map(|tunnel| tunnel.address().map(|(_, port, _)| port.to_string()))
        .collect();
    assert_eq!(ports.len(), 2);
    let listed = call(&behind.world.env, "list_targets", json!({})).await.1;
    let own = std::env::current_exe().expect("this program");
    let files = session_files(&behind.world).replace(own.to_str().expect("UTF-8"), "ksproxy");
    for text in [listed, files] {
        for part in PARTS.iter().chain(&["tunnel"]) {
            assert!(!text.contains(part), "{part} in {text}");
        }
        for port in &ports {
            let word = text.split(|c: char| !c.is_ascii_digit()).any(|word| word == port);
            assert!(!word, "{port} in {text}");
        }
    }
    stop(running).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_socket_path_of_a_first_server_that_is_too_long_stops_start_before_anything_opens() {
    let behind = behind(TunnelWay::Streams, true, &[a()], false, &[]).await;
    let mut env = behind.world.env.clone();
    let room = 75 - behind.world.folder.path().len() - 1;
    env.insert("KSPROXY_STATE_DIR".into(), behind.world.folder.at(&"x".repeat(room)));
    paths::ensure_dir(&env["KSPROXY_STATE_DIR"]).expect("made");
    let (code, _, err) = behind.start_env(&env).ended().await;
    assert_eq!(code, Ok(1));
    assert!(err.contains("socket path too long"), "{err}");
    assert!(behind.events().is_empty() && behind.steer.said().is_empty());
}
