//! `openTarget` with and without a tunnel, against the stand-in ssh: the cases of test/tunnel-open.test.js and
//! test/tunnel-run-open.test.js.

#[path = "support/fake.rs"]
mod fake;
#[path = "support/relay.rs"]
mod relay;
#[path = "support/tunnelled.rs"]
mod tunnelled;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use fake::Folder;
use ksp_base::password_login::{Found, NotFound};
use ksp_base::traits::{Boxed, Kind, TunnelWay};
use ksp_base::{Env, Object, paths};
use ksp_inventory::projects::UsedPorts;
use ksp_kube::routes::{Cluster, ClusterOf};
use ksp_start::open::{
    Lookup, OpenRequest, OpenResult, TargetContext, TunnelWanted, health_every, open_target, prepare_targets,
};
use ksp_start::routes::{RouteList, Routes, RoutesSetup, route_masters};
use ksp_start::targets::Selection;
use serde_json::{Value, json};
use tokio::sync::watch;
use tunnelled::{Service, Tunnelled, exchange, lock};

#[test]
fn relay_process() {
    relay::relay();
}

const JUMP: &str = "ssh -i .ssh/app_key opsuser@192.0.2.10";

fn object(value: Value) -> Object {
    value.as_object().cloned().unwrap_or_default()
}

fn text_of<'a>(entry: &'a Object, key: &str) -> &'a str {
    entry.get(key).and_then(Value::as_str).unwrap_or_default()
}

fn target() -> Object {
    object(json!({ "name": "db1", "kind": "echo", "description": "the data", "allow": ["say *"] }))
}

fn direct() -> Object {
    object(json!({ "host": "bastion1", "jumps": [] }))
}

fn jumped() -> Object {
    object(json!({ "host": "bastion1", "jumps": [JUMP] }))
}

/// A state folder, the stand-in ssh whose streams reach a service, and the routes of a run.
struct World {
    folder: Folder,
    env: Env,
    masters: Arc<Routes>,
    service: Service,
}

impl World {
    async fn new() -> World {
        Self::with(&[]).await
    }

    async fn with(settings: &[(&str, &str)]) -> World {
        let folder = Folder::new();
        let service = Service::start().await;
        let mut env = folder.env_with_streams(service.port, relay::SCRIPT);
        for (name, value) in settings {
            env.insert((*name).to_owned(), (*value).to_owned());
        }
        for dir in [paths::socket_dir(&env).expect("sockets"), folder.at("session")] {
            paths::ensure_dir(&dir).expect("made");
        }
        let no_cluster: ClusterOf = Arc::new(|_, _| Cluster {
            target: Object::new(),
            open: false,
            own: false,
            problem: None,
        });
        let masters = Arc::new(route_masters(RoutesSetup {
            env: env.clone(),
            session_dir: folder.at("session"),
            logins: None,
            routes: RouteList::new(),
            cluster: no_cluster,
            stop: None,
            own_tunnel: false,
            start_ms: None,
        }));
        World {
            folder,
            env,
            masters,
            service,
        }
    }

    /// The masters that were opened.
    fn opened_masters(&self) -> usize {
        self.folder
            .read("ssh.log")
            .lines()
            .filter(|line| line.starts_with("-M|"))
            .count()
    }

    fn no_child_left(&self) -> bool {
        self.folder.pids().into_iter().all(ksp_base::session::pid_gone)
    }

    async fn done(self) {
        self.masters.close_all().await;
        let started = std::time::Instant::now();
        while !self.no_child_left() {
            assert!(started.elapsed() < Duration::from_secs(60), "an ssh is left");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
}

fn found(name: &str) -> Lookup {
    let name = name.to_owned();
    Arc::new(move |wanted: &str| {
        let got = if wanted == name {
            Ok(Found {
                value: "made-up-value".to_owned(),
                from: "env".to_owned(),
            })
        } else {
            Err(NotFound {
                error: format!("{wanted} is not set"),
                unasked: false,
            })
        };
        Box::pin(async move { got }) as Boxed<'static, _>
    })
}

/// One open, with what it said.
struct Run {
    lines: Mutex<Vec<String>>,
    said: Arc<Mutex<Vec<String>>>,
    stop: watch::Sender<bool>,
    stopping: watch::Sender<bool>,
    reconnect: bool,
    step: Option<Duration>,
}

impl Run {
    fn new() -> Run {
        Run {
            lines: Mutex::default(),
            said: Arc::default(),
            stop: watch::Sender::new(false),
            stopping: watch::Sender::new(false),
            reconnect: false,
            step: None,
        }
    }

    fn lines(&self) -> Vec<String> {
        lock(&self.lines).clone()
    }

    async fn open(&self, world: &World, kind: &Arc<dyn Kind>, target: &Object, route: Option<Object>) -> OpenResult {
        let said = self.said.clone();
        let say = Arc::new(move |line: &str, _: bool| lock(&said).push(line.to_owned()));
        let mut context = TargetContext::new(
            world.env.clone(),
            world.folder.at("session"),
            self.stop.subscribe(),
            say,
        );
        context.reconnect = self.reconnect;
        let ports = UsedPorts {
            used: Vec::new(),
            unreadable: None,
            reason: None,
        };
        let lines = |entry: Object| {
            let message = text_of(&entry, "message");
            let line = format!("{} {message}", text_of(&entry, "event"));
            lock(&self.lines).push(ksp_base::js::trim(&line).to_owned());
        };
        let mut request = OpenRequest::new(
            kind.clone(),
            target,
            context,
            found("TOKEN"),
            &ports,
            &lines,
            self.stopping.subscribe(),
        );
        request.tunnel = route.map(|route| TunnelWanted {
            route,
            masters: world.masters.clone(),
            step: self.step,
        });
        open_target(request).await
    }
}

fn skipped(result: OpenResult) -> (String, bool) {
    match result {
        OpenResult::Skipped { message, first_failed } => (message, first_failed),
        OpenResult::Open(_) => panic!("it opened"),
        OpenResult::Late => panic!("it was late"),
    }
}

fn opened(result: OpenResult) -> Box<ksp_start::open::OpenedTarget> {
    match result {
        OpenResult::Open(open) => open,
        OpenResult::Skipped { message, .. } => panic!("skipped: {message}"),
        OpenResult::Late => panic!("late"),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stream_kind_gets_connect_the_trial_runs_through_it_and_close_leaves_no_ssh() {
    let world = World::new().await;
    let (kind, steer) = Tunnelled::of(TunnelWay::Streams);
    let run = Run::new();
    let open = opened(run.open(&world, &kind, &target(), Some(jumped())).await);
    assert_eq!(steer.said(), ["tunnel_to", "doctor", "open"]);
    assert_eq!(
        run.lines(),
        ["target_opening echo, through bastion1, then 1 jump", "target_up"]
    );
    let tunnel = open.opened().tunnel.clone().expect("the entry has the tunnel");
    assert_eq!(tunnel.address(), None);
    assert_eq!(exchange(&tunnel, "GET key").await.as_deref(), Some("VALUE GET key"));
    open.close(&world.env).await;
    assert_eq!(steer.said().last().map(String::as_str), Some("close"));
    world.done().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_listener_kind_gets_host_port_and_hold_and_the_listener_takes_only_while_held() {
    let world = World::new().await;
    let (kind, steer) = Tunnelled::of(TunnelWay::Listener);
    let run = Run::new();
    let open = opened(run.open(&world, &kind, &target(), Some(direct())).await);
    // The gate is held while open runs, and released after.
    assert!(steer.said().contains(&"open got PONG".to_owned()), "{:?}", steer.said());
    let tunnel = open.opened().tunnel.clone().expect("the tunnel");
    let (host, _, forward) = tunnel.address().expect("a listener");
    assert_eq!((host.as_str(), forward), ("127.0.0.1", None));
    assert_eq!(exchange(&tunnel, "PING").await, None, "not held");
    let held = tunnel.hold().expect("held");
    assert_eq!(exchange(&tunnel, "PING").await.as_deref(), Some("PONG"));
    drop(held);
    assert_eq!(exchange(&tunnel, "PING").await, None);
    open.close(&world.env).await;
    assert!(tunnel.hold().is_none(), "a closed tunnel holds nothing");
    world.done().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_first_server_that_failed_skips_the_target_with_the_text_of_ssh_and_never_its_host_twice() {
    let world = World::with(&[("KSPROXY_FAKE_FAIL", "bastion1")]).await;
    let (kind, steer) = Tunnelled::of(TunnelWay::Streams);
    let run = Run::new();
    let (message, first_failed) = skipped(run.open(&world, &kind, &target(), Some(direct())).await);
    assert!(first_failed);
    assert!(!message.is_empty());
    assert!(steer.said().is_empty(), "nothing opens");
    assert_eq!(run.lines().last(), Some(&format!("target_skipped {message}")));
    world.done().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refusal_of_the_address_skips_the_target_and_nothing_opens() {
    let world = World::new().await;
    let (kind, steer) = Tunnelled::of(TunnelWay::Streams);
    *lock(&steer.address) = Err("the url has no port".to_owned());
    let run = Run::new();
    let (message, first_failed) = skipped(run.open(&world, &kind, &target(), Some(direct())).await);
    assert_eq!((message.as_str(), first_failed), ("the url has no port", false));
    assert_eq!(steer.said(), ["tunnel_to"]);
    world.done().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_trial_whose_ssh_ended_with_an_error_is_a_failure_of_the_route() {
    let world = World::with(&[(
        "KSPROXY_FAKE_STREAM",
        "printf 'stdio forwarding failed\\n  no route\\n' >&2; exit 255",
    )])
    .await;
    let (kind, _) = Tunnelled::of(TunnelWay::Streams);
    let run = Run::new();
    let (message, first_failed) = skipped(run.open(&world, &kind, &target(), Some(direct())).await);
    assert!(message.starts_with("the route failed: "), "{message}");
    assert!(message.contains("stdio forwarding failed; no route"), "{message}");
    assert!(!first_failed);
    world.done().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_trial_whose_connection_could_not_be_made_is_a_failure_of_the_route() {
    let world = World::new().await;
    let (kind, steer) = Tunnelled::of(TunnelWay::Streams);
    // The seventh connection with jumps is one too many.
    *lock(&steer.extra_connections) = 6;
    let run = Run::new();
    let (message, _) = skipped(run.open(&world, &kind, &target(), Some(jumped())).await);
    assert_eq!(
        message,
        "the route failed: at most 6 connections with jumps may be open at once for one target"
    );
    world.done().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_trial_that_fails_through_a_route_that_works_is_a_failure_of_the_service() {
    let world = World::new().await;
    *lock(&world.service.silent) = true;
    let (kind, steer) = Tunnelled::of(TunnelWay::Streams);
    let run = Run::new();
    let (message, _) = skipped(run.open(&world, &kind, &target(), Some(direct())).await);
    assert_eq!(
        message,
        "the service did not answer through the tunnel: no answer to PING"
    );
    assert_eq!(steer.said(), ["tunnel_to", "doctor"], "open never runs");
    // The check after it left the shared connection alone: the next target opens over it.
    *lock(&world.service.silent) = false;
    let open = opened(Run::new().open(&world, &kind, &target(), Some(direct())).await);
    assert_eq!(world.opened_masters(), 1);
    open.close(&world.env).await;
    world.done().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_trial_without_a_reason_while_the_shared_connection_does_not_answer_is_a_failure_of_the_route() {
    for (route, expected) in [
        (
            direct(),
            "the route failed: the shared connection of its tunnel does not answer",
        ),
        (
            object(json!({ "host": "bastion1", "jumps": [], "forward": "db-port" })),
            "the route failed: the route of portforward db-port does not answer",
        ),
    ] {
        let world = World::new().await;
        *lock(&world.service.silent) = true;
        let (kind, steer) = Tunnelled::of(TunnelWay::Streams);
        let once = world.folder.at("checkonce");
        let mut env = world.env.clone();
        env.insert("KSPROXY_FAKE_CHECKONCE".into(), once.clone());
        // The check that answers the trial fails: the file is made as the trial begins.
        *lock(&steer.in_doctor) = Some(Arc::new(move || std::fs::write(&once, "").expect("the switch")));
        let folder = world.folder.at("session");
        let masters = Arc::new(route_masters(RoutesSetup {
            env: env.clone(),
            session_dir: folder,
            logins: None,
            routes: RouteList::new(),
            cluster: Arc::new(|_, _| Cluster {
                target: Object::new(),
                open: false,
                own: false,
                problem: None,
            }),
            stop: None,
            own_tunnel: false,
            start_ms: None,
        }));
        let world = World { env, masters, ..world };
        let (message, _) = skipped(Run::new().open(&world, &kind, &target(), Some(route)).await);
        assert_eq!(message, expected);
        world.done().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_doctor_hook_that_does_not_finish_in_time_fails_the_trial() {
    let world = World::new().await;
    let (kind, steer) = Tunnelled::of(TunnelWay::Streams);
    *lock(&steer.doctor_waits) = Duration::from_secs(600);
    let mut run = Run::new();
    // One jump: a step for the first server, one for the jump and one more.
    run.step = Some(Duration::from_millis(100));
    let (message, _) = skipped(run.open(&world, &kind, &target(), Some(jumped())).await);
    assert_eq!(
        message,
        "the service did not answer through the tunnel: the check did not finish within 0.3 seconds"
    );
    world.done().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_during_the_trial_closes_the_tunnel_and_gives_late() {
    for way in [TunnelWay::Streams, TunnelWay::Listener, TunnelWay::Runs] {
        let world = World::new().await;
        let (kind, steer) = Tunnelled::of(way);
        *lock(&steer.doctor_waits) = Duration::from_secs(600);
        let run = Run::new();
        let stop = run.stop.clone();
        *lock(&steer.in_doctor) = Some(Arc::new(move || {
            stop.send_replace(true);
        }));
        let result = run.open(&world, &kind, &target(), Some(direct())).await;
        assert!(matches!(result, OpenResult::Late));
        assert_eq!(steer.said().last().map(String::as_str), Some("doctor"));
        assert_eq!(
            run.lines(),
            ["target_opening echo, through bastion1"],
            "nothing more is said"
        );
        world.done().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_way_out_counts_only_when_it_and_the_reason_are_texts_that_are_not_empty() {
    let cases = [
        ("refused", Some("set DB1_PASSWORD"), Some("set DB1_PASSWORD"), "refused"),
        (
            "refused",
            Some("  "),
            None,
            "the service did not answer through the tunnel: refused",
        ),
        (
            "  ",
            Some("set it"),
            None,
            "the service did not answer through the tunnel: ",
        ),
        (
            "refused",
            None,
            None,
            "the service did not answer through the tunnel: refused",
        ),
    ];
    for (detail, way_out, said, expected) in cases {
        let world = World::new().await;
        let (kind, steer) = Tunnelled::of(TunnelWay::Streams);
        *lock(&steer.doctor_answer) = Some((false, detail.to_owned(), way_out.map(str::to_owned)));
        let run = Run::new();
        let (message, _) = skipped(run.open(&world, &kind, &target(), Some(direct())).await);
        assert_eq!(message, expected);
        assert_eq!(lock(&run.said).clone(), said.into_iter().collect::<Vec<_>>());
        world.done().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn close_target_closes_the_kind_first_then_its_tunnel_within_the_limit_of_each() {
    let world = World::new().await;
    let (kind, steer) = Tunnelled::of(TunnelWay::Listener);
    let open = opened(Run::new().open(&world, &kind, &target(), Some(direct())).await);
    let tunnel = open.opened().tunnel.clone().expect("the tunnel");
    // A call that never releases its hold: the tunnel is waited for only so long.
    let held = tunnel.hold().expect("held");
    let started = std::time::Instant::now();
    open.close(&world.env).await;
    assert!(
        started.elapsed() >= Duration::from_secs(4),
        "the listener waits for the hold"
    );
    drop(held);
    assert_eq!(steer.said().last().map(String::as_str), Some("close"));
    world.done().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_close_past_its_limit_runs_on_and_the_kind_is_told() {
    let world = World::new().await;
    let (kind, steer) = Tunnelled::of(TunnelWay::Streams);
    *lock(&steer.closes_after) = Duration::from_millis(300);
    let said = Arc::new(Mutex::new(Vec::new()));
    let run = Run::new();
    let ports = UsedPorts {
        used: Vec::new(),
        unreadable: None,
        reason: None,
    };
    let into = said.clone();
    let lines = |entry: Object| lock(&into).push(text_of(&entry, "event").to_owned());
    let say = Arc::new(|_: &str, _: bool| {});
    let mut context = TargetContext::new(world.env.clone(), world.folder.at("session"), run.stop.subscribe(), say);
    context
        .close_limits
        .insert("echoCloseMs".to_owned(), Duration::from_millis(1));
    let target = target();
    let mut request = OpenRequest::new(
        kind,
        &target,
        context,
        found("TOKEN"),
        &ports,
        &lines,
        run.stopping.subscribe(),
    );
    request.tunnel = None;
    let open = opened(open_target(request).await);
    open.close(&world.env).await;
    assert!(steer.said().contains(&"close timeout".to_owned()));
    let started = std::time::Instant::now();
    while !steer.said().contains(&"close".to_owned()) {
        assert!(started.elapsed() < Duration::from_secs(60), "it runs on");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    world.done().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_open_a_late_open_and_a_dropped_target_close_everything() {
    let world = World::new().await;
    let (kind, steer) = Tunnelled::of(TunnelWay::Listener);
    *lock(&steer.open_fails) = Some(("no such database".to_owned(), None));
    let run = Run::new();
    let (message, _) = skipped(run.open(&world, &kind, &target(), Some(direct())).await);
    assert_eq!(message, "no such database");
    let tunnel = lock(&steer.tunnels).pop().expect("the tunnel");
    assert!(tunnel.hold().is_none(), "closed");

    // The secret that the server got: the way out is a line of its own, before SKIPPED.
    *lock(&steer.open_fails) = Some(("refused".to_owned(), Some("TOKEN".to_owned())));
    lock(&steer.secrets).env = vec!["TOKEN".to_owned()];
    let run = Run::new();
    skipped(run.open(&world, &kind, &target(), Some(direct())).await);
    assert_eq!(lock(&run.said).len(), 1);
    assert!(lock(&run.said)[0].contains("TOKEN"));

    // An open that says a stop ended it (the ping of a command target) is late, not only at a reconnect: nothing is
    // said of it, and its tunnel is closed.
    *lock(&steer.open_fails) = Some(("the ping was stopped".to_owned(), Some("TOKEN".to_owned())));
    *lock(&steer.open_late) = true;
    let run = Run::new();
    assert!(matches!(
        run.open(&world, &kind, &target(), Some(direct())).await,
        OpenResult::Late
    ));
    assert!(lock(&run.said).is_empty());
    assert!(!run.lines().iter().any(|line| line.starts_with("target_skipped")));
    assert!(lock(&steer.tunnels).pop().expect("the tunnel").hold().is_none());
    *lock(&steer.open_late) = false;

    // A target that opens after a stop was asked is closed again.
    *lock(&steer.open_fails) = None;
    let run = Run::new();
    run.stopping.send_replace(true);
    assert!(matches!(
        run.open(&world, &kind, &target(), Some(direct())).await,
        OpenResult::Late
    ));
    assert_eq!(steer.said().last().map(String::as_str), Some("close"));
    assert!(lock(&steer.tunnels).pop().expect("the tunnel").hold().is_none());

    // Dropped without its close.
    let open = opened(Run::new().open(&world, &kind, &target(), Some(direct())).await);
    let tunnel = open.opened().tunnel.clone().expect("the tunnel");
    drop(open);
    assert_eq!(steer.said().last().map(String::as_str), Some("close timeout"));
    assert!(tunnel.hold().is_none());
    world.done().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_step_that_fails_after_the_stop_keeps_its_line_at_the_begin_and_is_late_at_a_reconnect() {
    for reconnect in [false, true] {
        let world = World::with(&[("KSPROXY_FAKE_FAIL", "bastion1")]).await;
        let (kind, _) = Tunnelled::of(TunnelWay::Streams);
        let mut run = Run::new();
        run.reconnect = reconnect;
        // The stop comes while the tunnel step runs: after the secrets were looked up.
        let stop = run.stop.clone();
        let watched = world.folder.at("ssh.log");
        let waits = tokio::spawn(async move {
            while !std::path::Path::new(&watched).exists() {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
            stop.send_replace(true);
        });
        let result = run.open(&world, &kind, &target(), Some(direct())).await;
        waits.await.expect("stopped");
        match result {
            OpenResult::Late => assert!(reconnect),
            OpenResult::Skipped { .. } => assert!(!reconnect),
            OpenResult::Open(_) => panic!("opened"),
        }
        world.done().await;
    }
}

// The client on the last server: the stand-in runs the fake client with the words.
fn client(folder: &Folder) -> String {
    folder.script(
        "client",
        "#!/bin/sh\nprintf '{\"args\":\"%s\",\"stdin\":\"%s\"}\\n' \"$*\" \"$(cat)\"\n",
    )
}

async fn runs_world(extra: &[(&str, &str)]) -> World {
    let world = World::with(extra).await;
    let client = client(&world.folder);
    let mut env = world.env.clone();
    env.insert("KSPROXY_FAKE_STREAM".into(), format!("exec '{client}' stdin"));
    for (name, value) in extra {
        env.insert((*name).to_owned(), (*value).to_owned());
    }
    let masters = Arc::new(route_masters(RoutesSetup {
        env: env.clone(),
        session_dir: world.folder.at("session"),
        logins: None,
        routes: RouteList::new(),
        cluster: Arc::new(|_, _| Cluster {
            target: Object::new(),
            open: false,
            own: false,
            problem: None,
        }),
        stop: None,
        own_tunnel: false,
        start_ms: None,
    }));
    World { env, masters, ..world }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_runs_kind_gets_run_the_trial_runs_through_it_and_its_result_has_no_reason() {
    let world = runs_world(&[]).await;
    let (kind, steer) = Tunnelled::of(TunnelWay::Runs);
    let run = Run::new();
    let open = opened(run.open(&world, &kind, &target(), Some(jumped())).await);
    assert_eq!(steer.said(), ["doctor", "open"], "no address is asked of a runs kind");
    let tunnel = open.opened().tunnel.clone().expect("the tunnel");
    let words = tunnelled::RUN_WORDS.map(str::to_owned);
    let (_stop, stop) = watch::channel(false);
    let ran = tunnel
        .run(&words, b"GET x", Duration::from_secs(30), 65536, stop, true)
        .await
        .expect("ran");
    assert_eq!(ran.exit_code, Some(0));
    assert!(ran.stdout.contains("\"stdin\":\"GET x\""), "{}", ran.stdout);
    open.close(&world.env).await;
    world.done().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_close_of_a_runs_tunnel_stops_every_run_and_waits_for_its_ssh() {
    let world = runs_world(&[]).await;
    let (kind, _) = Tunnelled::of(TunnelWay::Runs);
    let open = opened(Run::new().open(&world, &kind, &target(), Some(direct())).await);
    let tunnel = open.opened().tunnel.clone().expect("the tunnel");
    let before = world.folder.pids().len();
    let held = tunnel.clone();
    let going = tokio::spawn(async move {
        let words = ["read-forever".to_owned()];
        let (_stop, stop) = watch::channel(false);
        held.run(&words, b"x", Duration::from_secs(600), 65536, stop, true)
            .await
    });
    let started = std::time::Instant::now();
    while world.folder.pids().len() == before {
        assert!(started.elapsed() < Duration::from_secs(60), "the run starts");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    open.close(&world.env).await;
    assert!(world.no_child_left());
    going.await.expect("ended").ok();
    world.done().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_runs_trial_that_fails_says_the_layer() {
    // The ssh of the route fails: its text on one line.
    let world = runs_world(&[]).await;
    let mut env = world.env.clone();
    env.insert(
        "KSPROXY_FAKE_STREAM".into(),
        "printf 'Connection refused\\n' >&2; exit 255".into(),
    );
    let world = runs_world_with(world, env);
    let (kind, _) = Tunnelled::of(TunnelWay::Runs);
    let (message, _) = skipped(Run::new().open(&world, &kind, &target(), Some(direct())).await);
    assert_eq!(message, "the route failed: Connection refused");
    world.done().await;

    // The client fails on a route that works: the reason of the kind as it is.
    let world = runs_world(&[]).await;
    let mut env = world.env.clone();
    env.insert(
        "KSPROXY_FAKE_STREAM".into(),
        "printf 'no such table\\n' >&2; exit 1".into(),
    );
    let world = runs_world_with(world, env);
    let (message, _) = skipped(Run::new().open(&world, &kind, &target(), Some(direct())).await);
    assert_eq!(message, "no such table");
    world.done().await;

    // A jump that uses -J cannot run a client: nothing runs.
    let world = runs_world(&[]).await;
    let route = object(json!({ "host": "bastion1", "jumps": ["ssh -J a@192.0.2.1 b@192.0.2.2"] }));
    let (message, _) = skipped(Run::new().open(&world, &kind, &target(), Some(route)).await);
    assert!(message.starts_with("the route failed: "), "{message}");
    assert!(world.folder.pids().is_empty());
    world.done().await;
}

fn runs_world_with(world: World, env: Env) -> World {
    let masters = Arc::new(route_masters(RoutesSetup {
        env: env.clone(),
        session_dir: world.folder.at("session"),
        logins: None,
        routes: RouteList::new(),
        cluster: Arc::new(|_, _| Cluster {
            target: Object::new(),
            open: false,
            own: false,
            problem: None,
        }),
        stop: None,
        own_tunnel: false,
        start_ms: None,
    }));
    World { env, masters, ..world }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_lines_of_a_target_without_a_tunnel() {
    let world = World::new().await;
    let (kind, steer) = Tunnelled::of(TunnelWay::None);
    *lock(&steer.notes) = vec!["a note".to_owned()];
    let entry = object(json!({ "name": "db1", "allow": [] }));
    let run = Run::new();
    let open = opened(run.open(&world, &kind, &entry, None).await);
    assert_eq!(
        run.lines(),
        [
            "target_warn allowlist is empty, every command will be refused",
            "target_opening echo",
            "target_up",
            "target_warn a note"
        ]
    );
    open.close(&world.env).await;

    // A WARN of the open replaces the UP line.
    *lock(&steer.warn) = Some("the certificate is not checked".to_owned());
    *lock(&steer.notes) = Vec::new();
    let run = Run::new();
    let open = opened(run.open(&world, &kind, &target(), None).await);
    assert_eq!(open.warn(), Some("the certificate is not checked"));
    assert_eq!(
        run.lines().last().map(String::as_str),
        Some("target_warn the certificate is not checked")
    );
    open.close(&world.env).await;
    world.done().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_secrets_of_a_target_are_read_before_it_opens() {
    let world = World::new().await;
    let (kind, steer) = Tunnelled::of(TunnelWay::None);
    let file = world.folder.at("key");
    std::fs::write(&file, "made-up-file-value\r\n").expect("written");
    {
        let mut wanted = lock(&steer.secrets);
        wanted.env = vec!["TOKEN".to_owned(), "OPTIONAL".to_owned()];
        wanted.files = vec![file.clone()];
        wanted.optional_at_reconnect = vec!["OPTIONAL".to_owned()];
    }
    // A name that is missing skips the target, unless it may be missing at a reconnect.
    let run = Run::new();
    let (message, _) = skipped(run.open(&world, &kind, &target(), None).await);
    assert_eq!(message, "OPTIONAL is not set");
    let mut run = Run::new();
    run.reconnect = true;
    let open = opened(run.open(&world, &kind, &target(), None).await);
    let (secrets, missing) = lock(&steer.got).pop().expect("open ran");
    assert_eq!(secrets.get(&file).map(String::as_str), Some("made-up-file-value"));
    assert_eq!(secrets.get("TOKEN").map(String::as_str), Some("made-up-value"));
    assert_eq!(missing, [("OPTIONAL".to_owned(), "OPTIONAL is not set".to_owned())]);
    assert_eq!(open.secrets().len(), 2);
    open.close(&world.env).await;

    for (text, why) in [("", "is empty"), ("\n", "is empty")] {
        std::fs::write(&file, text).expect("written");
        let mut run = Run::new();
        run.reconnect = true;
        let (message, _) = skipped(run.open(&world, &kind, &target(), None).await);
        assert_eq!(message, format!("{file} {why}"));
    }
    std::fs::remove_file(&file).expect("removed");
    let mut run = Run::new();
    run.reconnect = true;
    let (message, _) = skipped(run.open(&world, &kind, &target(), None).await);
    assert_eq!(message, format!("{file} cannot be read"));

    // A stop asked by the time the secrets were looked up: nothing is said of them.
    let run = Run::new();
    run.stop.send_replace(true);
    assert!(matches!(
        run.open(&world, &kind, &target(), None).await,
        OpenResult::Late
    ));
    world.done().await;
}

#[test]
fn the_time_between_two_health_rounds() {
    let of = |value: Option<&str>| {
        let env: Env = value
            .into_iter()
            .map(|value| ("KSPROXY_HEALTH_MS".to_owned(), value.to_owned()))
            .collect();
        health_every(&env).as_millis()
    };
    assert_eq!(
        [
            None,
            Some(""),
            Some("x"),
            Some("500"),
            Some(" +700ms"),
            Some("5"),
            Some("-9")
        ]
        .map(of),
        [30000, 30000, 30000, 500, 700, 200, 200]
    );
}

#[test]
fn prepare_targets_gives_what_each_kind_prepared_or_the_first_error() {
    let (kind, _) = Tunnelled::of(TunnelWay::None);
    let kinds = ksp_base::traits::Kinds(vec![kind.clone()]);
    let folder = Folder::new();
    let env = folder.env();
    let mut selection = Selection::default();
    selection.targets.push((kind.clone(), target()));
    let prepared = prepare_targets(&kinds, &selection, &env).expect("prepared");
    assert_eq!(prepared["echo:db1"], "prepared db1");
    selection.targets.push((kind, object(json!({ "name": "bad" }))));
    assert_eq!(
        prepare_targets(&kinds, &selection, &env),
        Err("the socket path of bad is too long".to_owned())
    );
}

// The error of the route of a port forward is said without any word of it that could name a place.
#[tokio::test(flavor = "multi_thread")]
async fn the_error_of_the_first_server_of_a_port_forward_names_no_place() {
    for (route, hidden) in [
        (direct(), false),
        (
            object(json!({ "host": "bastion1", "jumps": [], "forward": "db-port" })),
            true,
        ),
    ] {
        let world = World::new().await;
        // An ssh that is not there: the error names its path.
        let gone = world.folder.at("gone/ssh");
        let mut env = world.env.clone();
        env.insert("KSPROXY_SSH".into(), gone.clone());
        let world = runs_world_with(world, env);
        let (kind, _) = Tunnelled::of(TunnelWay::Streams);
        let (message, _) = skipped(Run::new().open(&world, &kind, &target(), Some(route)).await);
        assert_eq!(!message.contains(&gone), hidden, "{message}");
        world.done().await;
    }
}

// The stop of a call ends its run and the ssh of it.
#[tokio::test(flavor = "multi_thread")]
async fn the_stop_of_a_call_ends_its_run() {
    let world = runs_world(&[]).await;
    let waits = world.folder.at("waits");
    let mut env = world.env.clone();
    let usual = env["KSPROXY_FAKE_STREAM"].clone();
    env.insert(
        "KSPROXY_FAKE_STREAM".into(),
        format!("[ -e '{waits}' ] && exec sleep 600; {usual}"),
    );
    let world = runs_world_with(world, env);
    let (kind, _) = Tunnelled::of(TunnelWay::Runs);
    let open = opened(Run::new().open(&world, &kind, &target(), Some(direct())).await);
    let tunnel = open.opened().tunnel.clone().expect("the tunnel");
    std::fs::write(&waits, "").expect("the switch");
    let (stop, stopped) = watch::channel(false);
    let before = world.folder.pids().len();
    let going = tokio::spawn(async move {
        let words = tunnelled::RUN_WORDS.map(str::to_owned);
        tunnel
            .run(&words, b"x", Duration::from_secs(600), 65536, stopped, true)
            .await
    });
    let started = std::time::Instant::now();
    while world.folder.pids().len() == before {
        assert!(started.elapsed() < Duration::from_secs(60), "the run starts");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    stop.send_replace(true);
    let ran = tokio::time::timeout(Duration::from_secs(60), going).await;
    ran.expect("the run ends").expect("its task").ok();
    open.close(&world.env).await;
    world.done().await;
}

// The one check after a failed trial only asks: the next target goes through the same connection.
#[tokio::test(flavor = "multi_thread")]
async fn the_check_after_a_failed_trial_leaves_the_shared_connection_as_it_is() {
    let world = World::new().await;
    let once = world.folder.at("checkonce");
    let mut env = world.env.clone();
    env.insert("KSPROXY_FAKE_CHECKONCE".into(), once.clone());
    let world = runs_world_with(world, env);
    let (kind, steer) = Tunnelled::of(TunnelWay::Streams);
    *lock(&steer.doctor_answer) = Some((false, "no".to_owned(), None));
    *lock(&steer.in_doctor) = Some(Arc::new(move || std::fs::write(&once, "").expect("the switch")));
    let (message, _) = skipped(Run::new().open(&world, &kind, &target(), Some(direct())).await);
    assert_eq!(
        message,
        "the route failed: the shared connection of its tunnel does not answer"
    );
    *lock(&steer.doctor_answer) = None;
    *lock(&steer.in_doctor) = None;
    let open = opened(Run::new().open(&world, &kind, &target(), Some(direct())).await);
    open.close(&world.env).await;
    world.done().await;
}

// The reason of a stream that does not end is waited for: a stop in that wait says nothing more.
#[tokio::test(flavor = "multi_thread")]
async fn a_stop_while_a_failed_trial_waits_for_its_reason_gives_late() {
    let world = World::new().await;
    let mut env = world.env.clone();
    // An ssh whose end takes long to be known: its error output stays open for a while.
    env.insert("KSPROXY_FAKE_STREAM".into(), "sleep 5 & wait".into());
    let world = runs_world_with(world, env);
    let (kind, steer) = Tunnelled::of(TunnelWay::Streams);
    // A connection that the trial leaves open: its ssh does not end, so its reason is waited for.
    *lock(&steer.keeps) = Some(Vec::new());
    *lock(&steer.doctor_answer) = Some((false, "no".to_owned(), None));
    let run = Run::new();
    let stop = run.stop.clone();
    // After the trial, which fails at once, and before the end of the wait, which takes 3 seconds.
    let later = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(1200)).await;
        stop.send_replace(true);
    });
    let result = run.open(&world, &kind, &target(), Some(direct())).await;
    assert_eq!(
        run.lines(),
        ["target_opening echo, through bastion1"],
        "nothing more is said"
    );
    assert!(matches!(result, OpenResult::Late));
    later.await.expect("sent");
    world.done().await;
}
