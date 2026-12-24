//! What the tests of `open_target` did not see of the tunnel of a target (src/start.js, `openTunnel`).

#[path = "support/fake.rs"]
mod fake;
#[path = "support/relay.rs"]
mod relay;
#[path = "support/tunnelled.rs"]
mod tunnelled;

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use fake::Folder;
use ksp_base::password_login::NotFound;
use ksp_base::traits::{Boxed, Kind, TunnelWay};
use ksp_base::{Env, Object, paths};
use ksp_inventory::projects::UsedPorts;
use ksp_kube::routes::Cluster;
use ksp_start::open::{Lookup, OpenRequest, OpenResult, TargetContext, TunnelWanted, open_target};
use ksp_start::routes::{RouteList, Routes, RoutesSetup, route_masters};
use serde_json::{Value, json};
use tokio::sync::watch;
use tunnelled::{Service, Tunnelled, lock};

#[test]
fn relay_process() {
    relay::relay();
}

fn object(value: Value) -> Object {
    value.as_object().cloned().unwrap_or_default()
}

fn target() -> Object {
    object(json!({ "name": "db1", "kind": "echo", "allow": [] }))
}

fn direct() -> Object {
    object(json!({ "host": "bastion1", "jumps": [] }))
}

struct World {
    folder: Folder,
    env: Env,
    service: Service,
}

impl World {
    /// `settings` of the fake ssh, each given this folder.
    async fn new(settings: impl FnOnce(&Folder) -> Vec<(&'static str, String)>) -> World {
        let folder = Folder::new();
        let service = Service::start().await;
        let mut env = folder.env_with_streams(service.port, relay::SCRIPT);
        for (name, value) in settings(&folder) {
            env.insert(name.to_owned(), value);
        }
        for dir in [paths::socket_dir(&env).expect("sockets"), folder.at("session")] {
            paths::ensure_dir(&dir).expect("made");
        }
        World { folder, env, service }
    }

    fn masters(&self) -> Arc<Routes> {
        Arc::new(route_masters(RoutesSetup {
            env: self.env.clone(),
            session_dir: self.folder.at("session"),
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
        }))
    }
}

/// One open with a tunnel; the lines it said.
async fn open(
    world: &World,
    masters: &Arc<Routes>,
    kind: &Arc<dyn Kind>,
    route: Object,
    stop: &watch::Sender<bool>,
    step: Option<Duration>,
    lines: &Mutex<Vec<String>>,
) -> OpenResult {
    let say = Arc::new(|_: &str, _: bool| {});
    let context = TargetContext::new(world.env.clone(), world.folder.at("session"), stop.subscribe(), say);
    let ports = UsedPorts {
        used: Vec::new(),
        unreadable: None,
        reason: None,
    };
    let said = |entry: Object| {
        let text = |key: &str| entry.get(key).and_then(Value::as_str).unwrap_or_default().to_owned();
        lock(lines).push(format!("{} {}", text("event"), text("message")));
    };
    let lookup: Lookup = Arc::new(|name: &str| {
        let error = format!("{name} is not set");
        Box::pin(async move { Err(NotFound { error, unasked: false }) }) as Boxed<'static, _>
    });
    let stopping = watch::Sender::new(false);
    let target = target();
    let mut request = OpenRequest::new(
        kind.clone(),
        &target,
        context,
        lookup,
        &ports,
        &said,
        stopping.subscribe(),
    );
    request.tunnel = Some(TunnelWanted {
        route,
        masters: masters.clone(),
        step,
    });
    open_target(request).await
}

// The stop of a call reaches its run: the run does not go on until its time limit.
#[tokio::test(flavor = "multi_thread")]
async fn the_stop_of_a_call_ends_its_run() {
    let world = World::new(|folder| {
        let client = folder.script("client", "#!/bin/sh\nprintf '{\"stdin\":\"%s\"}\\n' \"$(cat)\"\n");
        let long = folder.at("long");
        let stream = format!("[ -e '{long}' ] && exec sleep 600; exec '{client}'");
        vec![("KSPROXY_FAKE_STREAM", stream)]
    })
    .await;
    let masters = world.masters();
    let (kind, _) = Tunnelled::of(TunnelWay::Runs);
    let stop = watch::Sender::new(false);
    let lines = Mutex::default();
    let opened = match open(&world, &masters, &kind, direct(), &stop, None, &lines).await {
        OpenResult::Open(open) => open,
        OpenResult::Skipped { message, .. } => panic!("skipped: {message}"),
        OpenResult::Late => panic!("late"),
    };
    std::fs::write(world.folder.at("long"), "").expect("the switch");
    let tunnel = opened.opened().tunnel.clone().expect("the tunnel");
    let (end, ended) = watch::channel(false);
    let words = ["client".to_owned()];
    let run = tunnel.run(&words, b"x", Duration::from_secs(600), 65536, ended, true);
    let stops = async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        end.send_replace(true);
    };
    let done = tokio::time::timeout(Duration::from_secs(20), async { tokio::join!(run, stops).0 }).await;
    assert!(done.is_ok(), "the run goes on after the stop of its call");
    opened.close(&world.env).await;
    masters.close_all().await;
}

// src/start.js: the failure of the first server of a port forward names the port forward and nothing of its route. The
// error of a key that is not there holds its path.
#[tokio::test(flavor = "multi_thread")]
async fn the_failure_of_the_first_server_of_a_port_forward_names_nothing_of_its_route() {
    let world = World::new(|_| Vec::new()).await;
    let masters = world.masters();
    let (kind, _) = Tunnelled::of(TunnelWay::Streams);
    let key = world.folder.at("web9-key");
    let route = json!({ "host": "bastion1", "jumps": [], "forward": "db-port", "identityFile": key });
    let stop = watch::Sender::new(false);
    let lines = Mutex::default();
    let message = match open(&world, &masters, &kind, object(route), &stop, None, &lines).await {
        OpenResult::Skipped { message, .. } => message,
        _ => panic!("it opened"),
    };
    assert!(message.starts_with("identity file not found"), "{message}");
    assert!(!message.contains("web9"), "{message}");
    assert!(
        !lock(&lines).iter().any(|line| line.contains("web9")),
        "{:?}",
        lock(&lines)
    );
    masters.close_all().await;
}

// A stop that comes while a failed trial waits to learn why gives late, and nothing is said.
#[tokio::test(flavor = "multi_thread")]
async fn a_stop_while_a_failed_trial_waits_for_its_reason_gives_late_and_says_nothing() {
    let world = World::new(|folder| vec![("KSPROXY_FAKE_HELD", folder.at("held"))]).await;
    *lock(&world.service.silent) = true;
    let masters = world.masters();
    let (kind, steer) = Tunnelled::of(TunnelWay::Streams);
    // From the trial on, the check of the shared connection is held: the trial asks it for the reason.
    let held = world.folder.at("held");
    let holds = held.clone();
    *lock(&steer.in_doctor) = Some(Arc::new(move || std::fs::write(&holds, "hold").expect("the switch")));
    let stop = watch::Sender::new(false);
    let lines = Mutex::default();
    let opening = open(&world, &masters, &kind, direct(), &stop, None, &lines);
    let stops = async {
        let began = Instant::now();
        while std::fs::read_to_string(&held).unwrap_or_default() != "held" {
            assert!(began.elapsed() < Duration::from_secs(60), "the check is not asked");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        stop.send_replace(true);
        std::fs::remove_file(&held).expect("let go");
    };
    let (result, ()) = tokio::join!(opening, stops);
    assert!(matches!(result, OpenResult::Late));
    let said = lock(&lines).clone();
    assert!(!said.iter().any(|line| line.starts_with("target_skipped")), "{said:?}");
    masters.close_all().await;
}
