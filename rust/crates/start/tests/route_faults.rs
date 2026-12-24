//! What the tests of the routes and of the askpass helper did not see: what `route_masters` hands to the shared
//! connections and the proxies of the clusters (src/start.js), and that a reconnect asks the owner nothing.

#[path = "support/fake.rs"]
mod fake;

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use fake::Folder;
use ksp_base::password_login::{Found, NotFound};
use ksp_base::stand_ins::StandInTerminal;
use ksp_base::traits::{AskLogin, AskResult, Askpass, Boxed, OwnerTerminal, Stop};
use ksp_base::{Env, Object, paths};
use ksp_kube::routes::{Again, Cluster, ClusterOf};
use ksp_start::askpass::{AskpassRun, AskpassWanted, open_askpass};
use ksp_start::owner_ports::OwnerForward;
use ksp_start::routes::{Logins, RouteList, Routes, RoutesSetup, open_first_servers, route_masters, routes_of};
use ksp_start::targets::Selection;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::watch;

/// Far longer than any step takes.
const LIMIT: Duration = Duration::from_secs(30);

fn object(value: Value) -> Object {
    value.as_object().cloned().unwrap_or_default()
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

type Log = Arc<Mutex<Vec<String>>>;

/// The logins of a run: each lookup and each line said, with what they name.
fn logins(log: &Log, askpass: Option<Arc<dyn Askpass>>) -> Arc<Logins> {
    let (looked, said) = (log.clone(), log.clone());
    Arc::new(Logins {
        lookup: Some(Arc::new(move |name: &str, label: &str| {
            lock(&looked).push(format!("lookup {name} for {label}"));
            let found = Found {
                value: "made-up-value".to_owned(),
                from: "env".to_owned(),
            };
            Box::pin(async move { Ok::<_, NotFound>(found) }) as Boxed<'static, _>
        })),
        remember: None,
        private_files: None,
        askpass: Arc::new(move || askpass.clone()),
        say: Arc::new(move |line: &str, label: &str| lock(&said).push(format!("say {label}: {line}"))),
        stopped: Arc::new(|| false),
    })
}

/// A helper that takes no login, and keeps the target that each was for.
struct Refusing(Log);

impl Askpass for Refusing {
    fn login(&self, target: &str, name: &str, _: &str, _: bool) -> Result<Box<dyn AskLogin>, String> {
        lock(&self.0).push(format!("login {name} of {target}"));
        Err("no login in this test".to_owned())
    }
    fn problem(&self, _: &Object, _: bool) -> Option<String> {
        None
    }
    fn worked(&self, _: &Object) {}
    fn failed(&self, _: &Object) {}
}

/// A helper whose logins never ask: the ssh logs in without the password.
struct Unasked(Env);

struct UnaskedLogin(Env, watch::Sender<bool>);

impl Askpass for Unasked {
    fn login(&self, _: &str, _: &str, _: &str, _: bool) -> Result<Box<dyn AskLogin>, String> {
        Ok(Box::new(UnaskedLogin(self.0.clone(), watch::Sender::new(false))))
    }
    fn problem(&self, _: &Object, _: bool) -> Option<String> {
        None
    }
    fn worked(&self, _: &Object) {}
    fn failed(&self, _: &Object) {}
}

impl AskLogin for UnaskedLogin {
    fn name(&self) -> &str {
        "B1"
    }
    fn program(&self) -> &str {
        // Where a Mac has it too: it has none in /bin.
        "/usr/bin/true"
    }
    fn env(&self) -> &Env {
        &self.0
    }
    fn started(&self, _: u32) {}
    fn stop(&self) -> Stop {
        self.1.subscribe()
    }
    fn result(&self) -> AskResult {
        AskResult::default()
    }
    fn question_open(&self) -> bool {
        false
    }
    fn end(&self) {}
}

struct World {
    folder: Folder,
    env: Env,
}

impl World {
    fn new() -> World {
        let folder = Folder::new();
        let env = folder.env_with_ssh();
        for dir in [paths::socket_dir(&env).expect("sockets"), folder.at("session")] {
            paths::ensure_dir(&dir).expect("made");
        }
        World { folder, env }
    }

    fn setup(&self) -> RoutesSetup {
        RoutesSetup {
            env: self.env.clone(),
            session_dir: self.folder.at("session"),
            logins: None,
            routes: RouteList::new(),
            cluster: cluster(self.kubeconfig(), false, None),
            stop: None,
            own_tunnel: false,
            start_ms: None,
        }
    }

    fn kubeconfig(&self) -> String {
        let file = self.folder.at("kubeconfig");
        std::fs::write(&file, "apiVersion: v1\n").expect("a kubeconfig");
        file
    }

    /// The helper of a run whose one target has a saved password.
    async fn helper(&self) -> (AskpassRun, Arc<StandInTerminal>) {
        let kinds = ksp_kinds::all();
        let target = json!({ "name": "web1", "host": "web1.example.com", "allow": [], "passwordEnv": "B1" });
        let selection = Selection {
            targets: vec![(kinds.shared("ssh").expect("ssh"), object(target))],
            ports: Vec::new(),
        };
        let mut env = self.env.clone();
        env.insert("KSPROXY_FAKE_VERSION".into(), "OpenSSH_9.6p1".into());
        let terminal = Arc::new(StandInTerminal::new(Vec::new()));
        let run = open_askpass(AskpassWanted {
            env: &env,
            session_dir: &self.folder.at("session"),
            terminal: terminal.clone() as Arc<dyn OwnerTerminal>,
            selection: &selection,
            routes: &RouteList::new(),
            clusters: &[],
        })
        .await
        .expect("opened")
        .expect("a helper");
        (run, terminal)
    }
}

/// The cluster k1, with an ssh tunnel of its own, which has a saved password when `password` names it.
fn cluster(kubeconfig: String, own: bool, password: Option<&'static str>) -> ClusterOf {
    Arc::new(move |_, _| {
        let mut tunnel = json!({ "host": "bastion2", "localPort": 16443, "remote": "127.0.0.1:6443" });
        if let Some(name) = password {
            tunnel["passwordEnv"] = name.into();
        }
        Cluster {
            target: object(json!({ "name": "k1", "kubeconfig": kubeconfig, "tunnel": tunnel })),
            open: true,
            own,
            problem: None,
        }
    })
}

fn through_cluster() -> Object {
    object(
        json!({ "host": "kubernetes:k1", "kubernetes": "k1", "jumps": [], "forward": "db-port",
        "expect": "cache.billing.svc:6379" }),
    )
}

fn password_route() -> Object {
    object(json!({ "host": "bastion1", "jumps": [], "passwordEnv": "B1" }))
}

/// The open of the proxy of k1, whose kubectl never makes its socket; the error it gives.
async fn open_cluster(world: &mut World, adjust: impl FnOnce(&mut RoutesSetup)) -> String {
    let kubectl = world.folder.script("kubectl", "#!/bin/sh\nexec sleep 600\n");
    world.env.insert("KSPROXY_KUBECTL".into(), kubectl);
    let mut setup = world.setup();
    setup.routes = vec![("portforward:db-port".into(), through_cluster())];
    adjust(&mut setup);
    let masters = route_masters(setup);
    let opened = tokio::time::timeout(LIMIT, masters.open(&through_cluster(), None)).await;
    let error = opened.expect("the proxy goes on waiting").error.unwrap_or_default();
    masters.close_all().await;
    error
}

#[test]
fn the_ssh_of_a_tunnel_of_its_own_may_ask_at_a_doctor_run() {
    let world = World::new();
    for (own_tunnel, asks) in [(true, true), (false, false)] {
        let mut setup = world.setup();
        setup.own_tunnel = own_tunnel;
        assert_eq!(route_masters(setup).asks("kubernetes:k1"), asks, "{own_tunnel}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_proxy_of_a_cluster_is_given_the_time_of_the_run_to_start() {
    let began = Instant::now();
    let error = open_cluster(&mut World::new(), |setup| setup.start_ms = Some(300)).await;
    assert!(error.contains("did not start"), "{error}");
    assert!(began.elapsed() < Duration::from_secs(10), "{:?}", began.elapsed());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_stop_of_the_run_ends_the_start_of_the_proxy_of_a_cluster() {
    let stop = watch::Sender::new(false);
    let stops = async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        stop.send_replace(true);
    };
    let mut world = World::new();
    let opens = open_cluster(&mut world, |setup| {
        setup.stop = Some(stop.subscribe());
        setup.start_ms = Some(600_000);
    });
    let (error, ()) = tokio::join!(opens, stops);
    assert!(!error.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_saved_password_of_the_tunnel_of_a_cluster_is_looked_up() {
    let log = Log::default();
    let helper = Arc::new(Refusing(Log::default()));
    let logins = logins(&log, Some(helper as Arc<dyn Askpass>));
    let mut world = World::new();
    let kubeconfig = world.kubeconfig();
    open_cluster(&mut world, |setup| {
        setup.cluster = cluster(kubeconfig, true, Some("K1"));
        setup.logins = Some(logins);
        setup.start_ms = Some(300);
    })
    .await;
    assert!(
        lock(&log).iter().any(|line| line == "lookup K1 for the tunnel of k1"),
        "{:?}",
        lock(&log)
    );
}

fn routes_with(world: &World, log: &Log, askpass: Arc<dyn Askpass>) -> Routes {
    let mut setup = world.setup();
    setup.logins = Some(logins(log, Some(askpass)));
    route_masters(setup)
}

/// What a reconnect opens with: a lookup of its own, and the name of what is opened again.
fn again(log: &Log, name: &str) -> Again {
    let own = logins(log, None);
    Again {
        access: own as Arc<dyn ksp_kube::routes::Access>,
        name: Some(name.to_owned()),
    }
}

// src/start.js, openAgain: { lookup, say, name } goes to the shared connections.
#[tokio::test(flavor = "multi_thread")]
async fn a_reconnect_looks_up_with_its_own_access_and_logs_in_under_its_name() {
    let world = World::new();
    let (run, again_log, helper_log) = (Log::default(), Log::default(), Log::default());
    let masters = routes_with(&world, &run, Arc::new(Refusing(helper_log.clone())));
    let opened = masters.open_again(&password_route(), None, Some(again(&again_log, "the tunnel of db1")));
    let opened = tokio::time::timeout(LIMIT, opened).await.expect("an end");
    assert!(!opened.is_ok());
    assert_eq!(*lock(&again_log), ["lookup B1 for the tunnel of db1"]);
    assert!(lock(&run).is_empty(), "{:?}", lock(&run));
    assert_eq!(*lock(&helper_log), ["login B1 of the tunnel of db1"]);
    masters.close_all().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_password_that_a_reconnect_did_not_need_is_said_under_its_name() {
    let world = World::new();
    let (run, again_log) = (Log::default(), Log::default());
    let helper = Arc::new(Unasked(world.env.clone()));
    let masters = routes_with(&world, &run, helper);
    let opened = masters.open_again(&password_route(), None, Some(again(&again_log, "the tunnel of db1")));
    let opened = tokio::time::timeout(LIMIT, opened).await.expect("an end");
    assert!(opened.is_ok(), "{:?}", opened.error);
    let said = lock(&again_log).clone();
    assert!(
        said.iter()
            .any(|line| line.starts_with("say the tunnel of db1: the tunnel of db1: ")),
        "{said:?}"
    );
    masters.close_all().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_stop_of_a_reconnect_ends_its_ssh() {
    let mut world = World::new();
    let waits = world.folder.at("masterwait");
    std::fs::write(&waits, "").expect("the switch");
    world.env.insert("KSPROXY_FAKE_MASTERWAIT".into(), waits);
    let masters = route_masters(world.setup());
    let stop = watch::Sender::new(false);
    let route = object(json!({ "host": "bastion1", "jumps": [] }));
    let opening = masters.open_again(&route, Some(stop.subscribe()), None);
    let stops = async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        stop.send_replace(true);
    };
    let ended = tokio::time::timeout(Duration::from_secs(15), async { tokio::join!(opening, stops).0 }).await;
    assert!(!ended.expect("the ssh goes on after the stop").is_ok());
    masters.close_all().await;
}

// src/start.js, openFirstServers: the label of the first route to a server is what its login names.
#[tokio::test(flavor = "multi_thread")]
async fn the_login_of_a_first_server_is_under_the_label_of_its_first_route() {
    let world = World::new();
    let (run, helper_log) = (Log::default(), Log::default());
    let masters = routes_with(&world, &run, Arc::new(Refusing(helper_log.clone())));
    let routes: RouteList = vec![
        ("postgres:db1".into(), password_route()),
        ("postgres:db2".into(), password_route()),
    ];
    open_first_servers(&routes, &masters, &|| false).await;
    assert_eq!(*lock(&run), ["lookup B1 for the tunnel of db1"]);
    assert_eq!(*lock(&helper_log), ["login B1 of the tunnel of db1"]);
    masters.close_all().await;
}

// src/start.js, routesOf: the ports of the owner come last, under "portforward:NAME".
#[test]
fn the_ports_of_the_owner_have_their_routes_too() {
    let inventory = ksp_inventory::inventory::validate_inventory(&json!({ "targets": {} }), &ksp_kinds::all())
        .expect("an inventory");
    let selection = Selection {
        targets: Vec::new(),
        ports: vec![OwnerForward {
            name: "db-port".to_owned(),
            description: String::new(),
            local_port: Some(16379),
            route: password_route(),
        }],
    };
    let routes = routes_of(&ksp_kinds::all(), &inventory, &selection);
    assert_eq!(routes, [("portforward:db-port".to_owned(), password_route())]);
}

/// Asks the helper of a login what is no password question, as an ssh does; what the helper writes back.
async fn ask(env: &Env) -> Vec<u8> {
    let mut socket = tokio::net::UnixStream::connect(&env["KSPROXY_ASK_SOCKET"])
        .await
        .expect("the socket");
    let question = json!({ "token": env["KSPROXY_ASK_TOKEN"], "pid": 1,
        "prompt": "Are you sure you want to continue connecting (yes/no/[fingerprint])? " });
    let line = format!("{question}\n");
    socket.write_all(line.as_bytes()).await.expect("asked");
    let mut answer = Vec::new();
    tokio::time::timeout(LIMIT, socket.read_to_end(&mut answer))
        .await
        .expect("an answer")
        .expect("read");
    answer
}

// src/start.js, askpassFor: at a reconnect (askOwner false) no other question of ssh reaches the owner.
#[tokio::test(flavor = "multi_thread")]
async fn a_login_of_a_reconnect_never_asks_the_owner() {
    let world = World::new();
    let (run, terminal) = world.helper().await;
    let askpass = run.askpass();
    let login = askpass.login("web1", "B1", "made-up-value", false).expect("a login");
    let answer = ask(login.env()).await;
    assert!(terminal.said().is_empty(), "{:?}", terminal.said());
    assert!(answer.is_empty(), "{}", String::from_utf8_lossy(&answer));
    assert!(login.result().error.is_some());
    // At a start the same question is the owner's.
    let login = askpass.login("web1", "B1", "made-up-value", true).expect("a login");
    ask(login.env()).await;
    assert!(!terminal.said().is_empty());
    run.close().await;
}
