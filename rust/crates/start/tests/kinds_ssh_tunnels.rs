//! The sessions of test/ssh-password-tunnels.test.js: the saved password of the tunnels. The made-up stream kind of the
//! JavaScript is postgres behind a tunnel here, whose made-up psql connects to nothing.

#[path = "support/askpass_ssh.rs"]
mod askpass_ssh;
#[path = "support/fake.rs"]
mod fake;
#[path = "support/kinds.rs"]
mod kinds;
#[path = "support/kubectl.rs"]
mod kubectl;
#[path = "support/ports.rs"]
mod pick;
#[path = "support/session.rs"]
mod session;
#[path = "support/sql.rs"]
mod sql;
mod support;

use std::net::TcpListener;
use std::sync::{Arc, Mutex};

use askpass_ssh::{Test, asking_ssh};
use kinds::{all, logged, ready, rows, session_files, stop};
use ksp_base::paths;
use ksp_base::stand_ins::StandInTerminal;
use ksp_base::traits::Typed;
use ksp_wire::control::{Asked, Message};
use serde_json::{Value, json};
use session::{Running, World, run};
use sql::{pg, sql_world, var};

const NAME: &str = "B1_PASSWORD";
const VALUE: &str = "correct horse 42";
const WRONG: &str = "wrong horse 17";

fn port() -> u16 {
    pick::free_port()
}

/// What a world holds: the targets of each kind, the value of the variable and the questions of a login.
struct Setup {
    ssh: Vec<Value>,
    clusters: Vec<Value>,
    targets: Vec<Value>,
    forwards: Vec<Value>,
    value: Option<&'static str>,
    steps: &'static str,
    identity: bool,
}

impl Default for Setup {
    fn default() -> Setup {
        Setup {
            ssh: Vec::new(),
            clusters: Vec::new(),
            targets: Vec::new(),
            forwards: Vec::new(),
            value: Some(VALUE),
            steps: "password",
            identity: false,
        }
    }
}

// The tunnel of a service target or of a cluster: its first server, with the saved password.
fn tunnel() -> Value {
    json!({ "host": "bastion1", "passwordEnv": NAME })
}

fn service(name: &str) -> Value {
    pg(&json!({ "name": name, "allow": ["select ..."], "tunnel": tunnel() }))
}

fn web() -> Value {
    json!({ "name": "web1", "host": "bastion1", "passwordEnv": NAME, "allow": ["uptime"] })
}

fn cluster() -> Value {
    json!({ "name": "lab", "allow": ["get ..."], "tunnel": tunnel() })
}

fn forward() -> Value {
    json!({ "name": "orders", "to": "db1.example.com:5432", "host": "bastion1", "passwordEnv": NAME, "localPort": port() })
}

// A local folder stays, so that start runs on when nothing else opens.
fn world(mut setup: Setup) -> World {
    // The key and the kubeconfig are named before the folder of the world is made: they are put in afterwards.
    let (key, kubeconfig) = ("/placeholder-key", "/placeholder-kubeconfig");
    let with_key = |mut entry: Value| {
        if setup.identity {
            match entry.get_mut("tunnel") {
                Some(tunnel) => tunnel["identityFile"] = key.into(),
                None => entry["identityFile"] = key.into(),
            }
        }
        entry
    };
    setup.targets = setup.targets.into_iter().map(with_key).collect();
    setup.clusters = setup.clusters.into_iter().map(with_key).collect();
    setup.forwards = setup.forwards.into_iter().map(with_key).collect();
    for cluster in &mut setup.clusters {
        cluster["kubeconfig"] = kubeconfig.into();
        cluster["proxyPort"] = port().into();
        cluster["tunnel"]["localPort"] = port().into();
        cluster["tunnel"]["remote"] = "127.0.0.1:6443".into();
    }
    let local = json!({ "name": "infra", "cwd": "/placeholder-proj", "allow": ["ls ..."] });
    let (mut world, _) = sql_world(&json!({
        "targets": { "ssh": setup.ssh, "kubernetes": setup.clusters, "postgres": setup.targets, "local": [local] },
        "portforwards": { "ssh": setup.forwards },
    }));
    let file = world.folder.at("c/inventory.json");
    let mut text = std::fs::read_to_string(&file).expect("the inventory");
    for (placeholder, name) in [
        (key, "id_bastion1"),
        (kubeconfig, "kube.yaml"),
        ("/placeholder-proj", "proj"),
    ] {
        text = text.replace(placeholder, &world.folder.at(name));
    }
    std::fs::write(&file, text).expect("written");
    std::fs::write(world.folder.at("id_bastion1"), "not a key\n").expect("written");
    std::fs::write(world.folder.at("kube.yaml"), "apiVersion: v1\n").expect("written");
    std::fs::create_dir_all(world.folder.at("proj")).expect("made");
    asking_ssh(&mut world, VALUE, setup.steps, "OpenSSH_9.6p1\n");
    let script = world.folder.script("kubectl", kubectl::SCRIPT);
    let envs = world.folder.at("kubectl.env");
    let wrapper = world.folder.script(
        "recording-kubectl",
        &format!("#!/bin/sh\nenv >> '{envs}'\nexec '{script}' \"$@\"\n"),
    );
    let own = std::env::current_exe().expect("this program");
    for (name, value) in [
        ("KSPROXY_KUBECTL", wrapper.as_str()),
        ("KSP_EXE", own.to_str().expect("UTF-8")),
        ("KSPROXY_HEALTH_MS", "600000"),
        ("NO_COLOR", "1"),
    ] {
        world.env.insert(name.to_owned(), value.to_owned());
    }
    if let Some(value) = setup.value {
        world.env.insert(NAME.into(), value.into());
    }
    world
}

fn terminal(answers: &[&str]) -> Arc<StandInTerminal> {
    Arc::new(StandInTerminal::new(
        answers.iter().map(|answer| Typed::Text((*answer).to_owned())),
    ))
}

fn start(world: &World, terminal: Option<&Arc<StandInTerminal>>) -> Running {
    let terminal = terminal.cloned();
    run(&world.env, all(), |host| {
        if let Some(terminal) = terminal {
            host.terminal = Some(terminal);
        }
    })
}

async fn begin(world: &World, terminal: Option<&Arc<StandInTerminal>>) -> Running {
    let running = start(world, terminal);
    ready(&running).await;
    running
}

fn masters(world: &World) -> Vec<String> {
    let log = world.folder.read("ssh.log");
    log.lines()
        .filter(|line| line.starts_with("-M|"))
        .map(str::to_owned)
        .collect()
}

// Each password question: whether the answer was right.
fn asked(world: &World) -> Vec<bool> {
    let log = world.folder.read("ask.log");
    log.lines()
        .filter_map(|line| Some(line.split_once(' ')?.1.starts_with("right ")))
        .collect()
}

fn said(world: &World, event: &str, target: &str) -> String {
    let start = format!("{target} ");
    let found = logged(world, event)
        .into_iter()
        .filter_map(|line| line.strip_prefix(&start).map(str::to_owned))
        .next_back();
    found.unwrap_or_default()
}

fn up(running: &Running, start: &str) {
    let lines = rows(&running.err.text());
    assert!(lines.iter().any(|line| line.starts_with(start)), "{start}: {lines:?}");
}

// The value is in no argument, on no screen, in no file of the state folder and in no environment of a program, but in
// the setting of the made-up ssh that judges the answers.
fn no_leak(world: &World, running: &Running) {
    let env = world.folder.read("master.env") + &world.folder.read("kubectl.env");
    for line in env.lines() {
        assert!(!line.starts_with(&format!("{NAME}=")), "the variable reached a program");
        if !line.starts_with("KSPROXY_FAKE_PASSWORD=") {
            assert!(!line.contains(VALUE) && !line.contains(WRONG), "{line}");
        }
    }
    let log = std::fs::read_to_string(world.state("logs/audit.log")).unwrap_or_default();
    for text in [
        session_files(world),
        log,
        world.folder.read("ssh.log"),
        running.out.text(),
        running.err.text(),
    ] {
        assert!(
            !text.contains(VALUE) && !text.contains(WRONG),
            "{}",
            &text[..text.len().min(600)]
        );
    }
}

// Each ssh of the run was tried with the key alone: in batch, with no helper and no question.
fn key_alone(world: &World) {
    let masters = masters(world);
    assert!(!masters.is_empty());
    for words in masters {
        assert!(words.contains("|BatchMode=yes|"), "{words}");
        assert!(
            !words.contains("BatchMode=no") && !words.contains("NumberOfPasswordPrompts=1"),
            "{words}"
        );
    }
    let env = world.folder.read("master.env");
    assert!(env.lines().any(|line| line == "SSH_ASKPASS=/usr/bin/false"), "{env}");
    assert!(!env.contains("KSPROXY_ASK_TOKEN="), "{env}");
    assert!(asked(world).is_empty());
}

async fn two_targets_behind_one_first_server_ask_once_and_log_in_once() {
    let world = world(Setup {
        targets: vec![service("a"), service("b")],
        value: None,
        ..Setup::default()
    });
    let typed = terminal(&[VALUE]);
    let running = begin(&world, Some(&typed)).await;
    up(&running, "pg UP a ");
    up(&running, "pg UP b ");
    let questions = typed.said();
    assert_eq!(
        questions[0],
        format!("{NAME} for the tunnel of a (hidden, Enter to skip): "),
        "{questions:?}"
    );
    assert_eq!(
        questions.iter().filter(|text| text.contains("Enter to skip")).count(),
        1,
        "{questions:?}"
    );
    let masters = masters(&world);
    assert_eq!(masters.len(), 1);
    assert!(
        masters[0].contains("|-o|BatchMode=no|-o|NumberOfPasswordPrompts=1|"),
        "{}",
        masters[0]
    );
    assert!(masters[0].contains("PreferredAuthentications=keyboard-interactive,password"));
    assert_eq!(asked(&world), [true]);
    // The client of the kind gets an environment without the variable.
    let mut env = world.env.clone();
    env.remove(sql::PG_VAR);
    let answer = kinds::call(&env, "postgres_query", json!({ "target": "a", "query": "select 1" }))
        .await
        .1;
    assert!(
        var(&answer, "PGPASSWORD").is_some() && var(&answer, NAME).is_none(),
        "{answer}"
    );
    no_leak(&world, &running);
    stop(running).await;
}

async fn a_first_server_without_a_value_skips_its_targets_and_nothing_logs_in() {
    let world = world(Setup {
        targets: vec![service("a"), service("b")],
        value: None,
        ..Setup::default()
    });
    let running = begin(&world, None).await;
    for name in ["a", "b"] {
        assert_eq!(said(&world, "target_skipped", name), format!("{NAME} is not set"));
    }
    assert!(masters(&world).is_empty());
    stop(running).await;
}

fn keyed(setup: Setup, refused: bool) -> World {
    world(Setup {
        value: None,
        identity: true,
        steps: if refused { "password" } else { "" },
        ..setup
    })
}

fn alone_why() -> String {
    format!("ssh exited with code 255; the key alone was tried: {NAME} is not set")
}

async fn a_service_tunnel_with_a_key_and_no_value_is_tried_with_the_key_alone() {
    let world = keyed(
        Setup {
            targets: vec![service("a"), service("b")],
            ..Setup::default()
        },
        false,
    );
    let running = begin(&world, None).await;
    up(&running, "pg UP a ");
    up(&running, "pg UP b ");
    let err = running.err.text();
    assert!(!err.contains("is not set") && !err.contains("was not needed"), "{err}");
    assert_eq!(masters(&world).len(), 1);
    key_alone(&world);
    no_leak(&world, &running);
    stop(running).await;

    let world = keyed(
        Setup {
            targets: vec![service("a")],
            ..Setup::default()
        },
        true,
    );
    let running = begin(&world, None).await;
    assert_eq!(said(&world, "target_skipped", "a"), alone_why());
    up(&running, "loc UP infra ");
    key_alone(&world);
    no_leak(&world, &running);
    stop(running).await;
}

async fn without_a_key_and_a_value_the_target_is_skipped_and_a_terminal_still_asks() {
    let keyed = world(Setup {
        targets: vec![service("a")],
        value: None,
        identity: true,
        ..Setup::default()
    });
    let enter = terminal(&[""]);
    let running = begin(&keyed, Some(&enter)).await;
    assert_eq!(
        enter.said()[0],
        format!("{NAME} for the tunnel of a (hidden, Enter to skip): ")
    );
    assert_eq!(said(&keyed, "target_skipped", "a"), format!("{NAME} is not set"));
    assert!(masters(&keyed).is_empty());
    stop(running).await;
}

async fn the_tunnel_of_a_cluster_with_a_key_and_no_value_opens_with_the_key_alone() {
    let world = keyed(
        Setup {
            clusters: vec![cluster()],
            ..Setup::default()
        },
        false,
    );
    let running = begin(&world, None).await;
    up(&running, "kube UP lab ");
    let err = running.err.text();
    assert!(!err.contains("is not set") && !err.contains("was not needed"), "{err}");
    key_alone(&world);
    no_leak(&world, &running);
    stop(running).await;

    let world = keyed(
        Setup {
            clusters: vec![cluster()],
            ..Setup::default()
        },
        true,
    );
    let running = begin(&world, None).await;
    assert_eq!(
        said(&world, "target_skipped", "lab"),
        format!("ssh tunnel: {}", alone_why())
    );
    key_alone(&world);
    no_leak(&world, &running);
    stop(running).await;
}

async fn a_port_forward_through_a_new_server_with_a_key_and_no_value_opens_with_the_key_alone() {
    let world = keyed(
        Setup {
            forwards: vec![forward()],
            ..Setup::default()
        },
        false,
    );
    let running = begin(&world, None).await;
    up(&running, "fwd UP orders");
    assert!(!running.err.text().contains("is not set"));
    key_alone(&world);
    stop(running).await;

    let world = keyed(
        Setup {
            forwards: vec![forward()],
            ..Setup::default()
        },
        true,
    );
    let running = begin(&world, None).await;
    assert_eq!(said(&world, "target_skipped", "orders"), alone_why());
    key_alone(&world);
    no_leak(&world, &running);
    stop(running).await;
}

fn three(user: Option<&str>, value: &'static str) -> World {
    let (mut web, mut lab) = (web(), cluster());
    if let Some(user) = user {
        web["options"] = json!([format!("User={user}")]);
        lab["tunnel"]["options"] = json!([format!("User={user}")]);
    }
    world(Setup {
        ssh: vec![web],
        clusters: vec![lab],
        targets: vec![service("a")],
        value: Some(value),
        ..Setup::default()
    })
}

fn after_it() -> String {
    format!("ssh exited with code 255 after it got {NAME}; if the server refused it, replace it")
}

fn way_outs(running: &Running) -> usize {
    running
        .err
        .text()
        .matches(&format!("{NAME} came from the variable {NAME}"))
        .count()
}

async fn a_wrong_value_goes_to_one_server_once_whatever_uses_it() {
    let world = three(None, WRONG);
    let running = begin(&world, None).await;
    let not_tried = format!("not tried: an earlier login of web1 failed after it got {NAME}");
    assert_eq!(said(&world, "target_skipped", "web1"), after_it());
    assert_eq!(said(&world, "target_skipped", "lab"), not_tried);
    assert_eq!(said(&world, "target_skipped", "a"), not_tried);
    assert_eq!(
        (asked(&world).len(), masters(&world).len(), way_outs(&running)),
        (1, 1, 1)
    );
    no_leak(&world, &running);
    stop(running).await;
}

async fn another_account_on_the_same_host_is_another_server() {
    let world = three(Some("ops"), WRONG);
    let running = begin(&world, None).await;
    assert_eq!(said(&world, "target_skipped", "web1"), after_it());
    assert_eq!(
        said(&world, "target_skipped", "lab"),
        format!("not tried: an earlier login of web1 failed after it got {NAME}")
    );
    assert_eq!(said(&world, "target_skipped", "a"), after_it());
    assert_eq!((asked(&world).len(), way_outs(&running)), (2, 2));
    stop(running).await;
}

async fn a_right_value_logs_in_to_each_of_the_three_and_never_reaches_kubectl() {
    let world = three(None, VALUE);
    let running = begin(&world, None).await;
    up(&running, "ssh UP web1 ");
    up(&running, "kube UP lab ");
    up(&running, "pg UP a ");
    assert_eq!(asked(&world), [true, true, true]);
    assert!(!world.folder.read("kubectl.env").is_empty(), "kubectl ran");
    no_leak(&world, &running);
    stop(running).await;
}

async fn a_tunnel_port_of_a_cluster_that_is_held_is_said_before_any_ssh() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("a port");
    let held = listener.local_addr().expect("a port").port();
    let world = world(Setup {
        clusters: vec![cluster()],
        ..Setup::default()
    });
    // The world chose its own port: the inventory again, with the held one.
    let file = world.folder.at("c/inventory.json");
    let mut inventory = ksp_base::js::parse(&std::fs::read_to_string(&file).expect("there")).expect("JSON");
    inventory["targets"]["kubernetes"][0]["tunnel"]["localPort"] = held.into();
    std::fs::write(&file, ksp_base::js::stringify(&inventory)).expect("written");
    let running = begin(&world, None).await;
    assert_eq!(
        said(&world, "target_skipped", "lab"),
        format!("port {held} of its tunnel is already in use")
    );
    assert!(masters(&world).is_empty());
    stop(running).await;
}

async fn a_key_that_was_enough_for_the_first_server_says_the_value_not_needed() {
    let world = world(Setup {
        targets: vec![service("a")],
        value: None,
        steps: "hostkey",
        ..Setup::default()
    });
    let typed = terminal(&[VALUE, "yes"]);
    let running = begin(&world, Some(&typed)).await;
    up(&running, "pg UP a ");
    let err = running.err.text();
    assert!(
        err.contains(&format!(
            "the tunnel of a: {NAME} was not needed: ssh logged in without it"
        )),
        "{err}"
    );
    let questions = typed.said();
    assert!(
        questions
            .iter()
            .any(|text| text.starts_with("ssh of the tunnel of a: The authenticity of host")),
        "{questions:?}"
    );
    stop(running).await;
}

async fn reconnect(world: &World, name: &str) -> (Asked, Vec<String>) {
    let socket = paths::control_socket_path(&world.env).expect("a socket");
    crate::session::control_up(&socket).await;
    let said = Mutex::new(Vec::new());
    let end = ksp_wire::control::ask_control(&socket, name, |message| {
        if let Message::Line(text) | Message::Error(text) = message {
            said.lock().expect("a lock").push(text);
        }
        true
    })
    .await;
    (end, said.into_inner().expect("a lock"))
}

async fn a_cluster_that_never_asked_opens_with_a_note_and_a_reconnect_logs_in_with_the_value() {
    let world = world(Setup {
        clusters: vec![cluster()],
        steps: "",
        ..Setup::default()
    });
    let running = begin(&world, None).await;
    assert_eq!(
        said(&world, "target_warn", "lab"),
        format!("{NAME} was not needed: ssh logged in without it")
    );
    std::fs::write(world.folder.at("ask"), "password").expect("written");
    let (end, lines) = reconnect(&world, "lab").await;
    assert_eq!(end, Asked::End(true), "{lines:?}");
    assert_eq!(asked(&world), [true]);
    assert!(!masters(&world).last().expect("one").contains("|BatchMode=yes|"));
    no_leak(&world, &running);
    stop(running).await;
}

async fn a_reconnect_keeps_a_connection_that_answers_and_opens_a_gone_one_with_the_value() {
    let world = world(Setup {
        targets: vec![service("a")],
        ..Setup::default()
    });
    let running = begin(&world, None).await;
    assert_eq!(reconnect(&world, "a").await.0, Asked::End(true));
    assert_eq!((masters(&world).len(), asked(&world).len()), (1, 1));
    for entry in std::fs::read_dir(world.state("s")).expect("the folder").flatten() {
        if entry.file_name().to_string_lossy().starts_with("tnl-") {
            std::fs::remove_file(entry.path()).expect("removed");
        }
    }
    let (end, lines) = reconnect(&world, "a").await;
    assert_eq!(end, Asked::End(true), "{lines:?}");
    assert_eq!((masters(&world).len(), asked(&world)), (2, vec![true, true]));
    assert!(!masters(&world)[1].contains("|BatchMode=yes|"));
    no_leak(&world, &running);
    stop(running).await;
}

async fn a_reconnect_that_logs_in_without_the_value_says_so_in_the_terminal_of_start() {
    let world = world(Setup {
        targets: vec![service("a")],
        steps: "",
        ..Setup::default()
    });
    let running = begin(&world, None).await;
    let note = format!("the tunnel of a: {NAME} was not needed: ssh logged in without it");
    let notes = |text: String| text.matches(&note).count();
    assert_eq!(notes(running.err.text()), 1);
    for entry in std::fs::read_dir(world.state("s")).expect("the folder").flatten() {
        if entry.file_name().to_string_lossy().starts_with("tnl-") {
            std::fs::remove_file(entry.path()).expect("removed");
        }
    }
    let (end, lines) = reconnect(&world, "a").await;
    assert_eq!(end, Asked::End(true), "{lines:?}");
    assert_eq!(notes(running.err.text()), 2, "{}", running.err.text());
    no_leak(&world, &running);
    stop(running).await;
}

fn main() {
    // The made-up kubectl of a world is this program too, asked for its `proxy`.
    if std::env::args().any(|word| word == "proxy") {
        kubectl::proxy();
    }
    macro_rules! tests {
        ($($name:ident),*) => {{
            const TESTS: &[Test] = &[$((stringify!($name), || Box::pin($name()))),*];
            TESTS
        }};
    }
    askpass_ssh::main(tests!(
        two_targets_behind_one_first_server_ask_once_and_log_in_once,
        a_first_server_without_a_value_skips_its_targets_and_nothing_logs_in,
        a_service_tunnel_with_a_key_and_no_value_is_tried_with_the_key_alone,
        without_a_key_and_a_value_the_target_is_skipped_and_a_terminal_still_asks,
        the_tunnel_of_a_cluster_with_a_key_and_no_value_opens_with_the_key_alone,
        a_port_forward_through_a_new_server_with_a_key_and_no_value_opens_with_the_key_alone,
        a_wrong_value_goes_to_one_server_once_whatever_uses_it,
        another_account_on_the_same_host_is_another_server,
        a_right_value_logs_in_to_each_of_the_three_and_never_reaches_kubectl,
        a_tunnel_port_of_a_cluster_that_is_held_is_said_before_any_ssh,
        a_key_that_was_enough_for_the_first_server_says_the_value_not_needed,
        a_cluster_that_never_asked_opens_with_a_note_and_a_reconnect_logs_in_with_the_value,
        a_reconnect_keeps_a_connection_that_answers_and_opens_a_gone_one_with_the_value,
        a_reconnect_that_logs_in_without_the_value_says_so_in_the_terminal_of_start
    ));
}
