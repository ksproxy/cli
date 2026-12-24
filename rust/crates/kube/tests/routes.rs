//! The cases of test/kube-routes.test.js (CASES.md), with stand-ins for the proxies of the forwards, their health and
//! their streams.

use ksp_base::password_login::{Found, NotFound};
use ksp_base::traits::OwnerTerminal;
use ksp_base::traits::{Boxed, RouteStream, Stop, StreamEnd, stopped};
use ksp_base::{Env, Object, js};
use ksp_kube::forward::{ForwardHandle, ForwardOpen, ForwardOptions, Forwards, Place};
use ksp_kube::routes::{
    ASK_REUSE_MS, Access, Again, Cluster, ClusterForwards, Masters, Passwords, Proxy, RouteMasters, RouteOpen, Setup,
    cluster_down, forwards_again, not_open, open_may_ask, own_cluster_down, places_through,
};
use ksp_secrets::cleared::Cleared;
use ksp_secrets::terminal::{Console, Keys, Terminal};
use serde_json::{Value, json};
use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::watch;

fn object(value: Value) -> Object {
    value.as_object().cloned().expect("an object")
}

fn route() -> Object {
    object(json!({
        "host": "kubernetes:k8s-dev", "jumps": [], "kubernetes": "k8s-dev", "namespace": "billing",
        "service": "cache", "port": 6379, "forward": "cache-k8s", "expect": "cache.billing.svc:6379",
    }))
}

fn with(base: &Object, changes: Value) -> Object {
    let mut route = base.clone();
    for (key, value) in object(changes) {
        route.insert(key, value);
    }
    route
}

fn web() -> Object {
    with(
        &route(),
        json!({ "namespace": "web", "service": "web1", "port": 80, "forward": "web-ui", "expect": "web1.web.svc:80" }),
    )
}

fn web2() -> Object {
    with(
        &web(),
        json!({ "service": "web2", "forward": "web2-ui", "expect": "web2.web.svc:80" }),
    )
}

fn ops() -> Object {
    with(
        &route(),
        json!({ "namespace": "ops", "service": "ops1", "forward": "ops-ui", "expect": "ops1.ops.svc:6379" }),
    )
}

const FORBIDDEN: &str = "the login of the cluster may not do this; see the role in docs/kinds/kubernetes.md";

/// Holds a call until the test lets it go.
#[derive(Clone)]
struct Gate(watch::Sender<bool>);

impl Gate {
    fn new() -> Self {
        Gate(watch::channel(false).0)
    }
    fn go(&self) {
        self.0.send_replace(true);
    }
    async fn wait(&self) {
        stopped(self.0.subscribe()).await;
    }
}

/// What a health answer of a stand-in is: at once, or once the test lets it go.
enum Answer {
    Now(Option<&'static str>),
    Later(Gate, Option<&'static str>),
}

#[derive(Default)]
struct State {
    own: bool,
    open: bool,
    problem: Option<String>,
    again_problem: Option<String>,
    healthy: Option<&'static str>,
    next: Option<ForwardOpen>,
    wait: Option<Gate>,
    health_wait: Option<Gate>,
    answers: VecDeque<Answer>,
    by_namespace: BTreeMap<String, &'static str>,
    /// The stop of each health question, in order.
    seen: Vec<Option<Stop>>,
    again: Vec<bool>,
    made: u32,
    /// The closes that ended.
    closed: usize,
    /// Holds a close until the test lets it go.
    close_wait: Option<Gate>,
    /// The next start of a proxy panics.
    panics: bool,
    /// The next close of a proxy panics.
    close_panics: bool,
    /// A start looks the saved password up, as the proxy does before its ssh.
    looks_up: bool,
}

struct OpenedWith {
    target: String,
    places: usize,
    session_dir: String,
    own_tunnel: bool,
    version: bool,
    start_ms: u64,
    again: bool,
    stop: Stop,
    password: bool,
    keys: Option<String>,
    looks_up: bool,
}

struct StandIn {
    state: Mutex<State>,
    log: Mutex<Vec<String>>,
    opens: Mutex<Vec<OpenedWith>>,
}

impl StandIn {
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }
    fn log(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }
    fn count(&self, what: &str) -> usize {
        self.log().iter().filter(|line| line.starts_with(what)).count()
    }
    fn health_services(&self) -> Vec<String> {
        let log = self.log();
        log.iter()
            .filter_map(|line| line.strip_prefix("health "))
            .map(|line| line.split(' ').nth(1).unwrap_or_default().to_owned())
            .collect()
    }
}

/// A stream that says where it was made.
struct Fake(tokio::io::DuplexStream);

impl tokio::io::AsyncRead for Fake {
    fn poll_read(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.0).poll_read(cx, buf)
    }
}

impl tokio::io::AsyncWrite for Fake {
    fn poll_write(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &[u8],
    ) -> std::task::Poll<std::io::Result<usize>> {
        std::pin::Pin::new(&mut self.0).poll_write(cx, buf)
    }
    fn poll_flush(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.0).poll_flush(cx)
    }
    fn poll_shutdown(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.0).poll_shutdown(cx)
    }
}

struct Ended;

impl StreamEnd for Ended {
    fn destroy(&self) {}
    fn exited(&self) -> Boxed<'_, Option<String>> {
        Box::pin(std::future::ready(None))
    }
    fn closed(&self) -> Boxed<'_, ()> {
        Box::pin(std::future::ready(()))
    }
    fn broken(&self) -> Boxed<'_, ()> {
        Box::pin(std::future::pending())
    }
}

impl RouteStream for Fake {
    fn handle(&self) -> Arc<dyn StreamEnd> {
        Arc::new(Ended)
    }
}

struct Io(Arc<StandIn>);

impl Forwards for Io {
    fn open(&self, target: Object, places: Vec<Place>, options: ForwardOptions) -> Boxed<'static, ForwardOpen> {
        let me = self.0.clone();
        let name = target["name"].as_str().unwrap().to_owned();
        me.log.lock().unwrap().push(format!("open {name}"));
        me.opens.lock().unwrap().push(OpenedWith {
            target: name,
            places: places.len(),
            session_dir: options.session_dir.clone(),
            own_tunnel: options.own_tunnel,
            version: options.version,
            keys: options.keys.as_ref().map(|keys| keys.name.clone()),
            looks_up: options.keys.as_ref().is_some_and(|keys| keys.access.is_some()),
            start_ms: options.start_ms,
            again: options.again,
            stop: options.stop.clone(),
            password: options.password.is_some(),
        });
        let (wait, panics) = {
            let mut state = me.state();
            (state.wait.clone(), std::mem::take(&mut state.panics))
        };
        Box::pin(async move {
            assert!(!panics, "a start that panics");
            if let Some(gate) = wait {
                gate.wait().await;
            }
            if me.state().looks_up
                && let Some(password) = &options.password
            {
                password.access.lookup("B2_PASSWORD", &password.name).await.ok();
            }
            let mut state = me.state();
            if let Some(next) = &state.next {
                return next.clone();
            }
            state.made += 1;
            ForwardOpen::up(ForwardHandle::stand_in(&format!("/s/kfw-{}", state.made)))
        })
    }

    fn close(&self, handle: Arc<ForwardHandle>) -> Boxed<'static, ()> {
        let me = self.0.clone();
        let wait = me.state().close_wait.clone();
        me.log.lock().unwrap().push(format!("close {}", handle.socket()));
        let panics = std::mem::take(&mut me.state().close_panics);
        Box::pin(async move {
            assert!(!panics, "a close that panics");
            if let Some(gate) = wait {
                gate.wait().await;
            }
            me.state().closed += 1;
        })
    }

    fn health(&self, handle: Arc<ForwardHandle>, place: Place, stop: Option<Stop>) -> Boxed<'static, Option<String>> {
        let me = self.0.clone();
        me.log
            .lock()
            .unwrap()
            .push(format!("health {} {}", handle.socket(), place.service));
        let (answer, wait) = {
            let mut state = me.state();
            state.seen.push(stop);
            let wait = state.health_wait.clone();
            let answer = if let Some(problem) = state.by_namespace.get(&place.namespace) {
                Answer::Now(Some(problem))
            } else if let Some(answer) = state.answers.pop_front() {
                answer
            } else {
                Answer::Now(state.healthy)
            };
            // The answer of the moment the question was asked: a later change of `healthy` is not it.
            (answer, wait)
        };
        Box::pin(async move {
            if let Some(gate) = wait {
                gate.wait().await;
            }
            match answer {
                Answer::Now(said) => said.map(str::to_owned),
                Answer::Later(gate, said) => {
                    gate.wait().await;
                    said.map(str::to_owned)
                }
            }
        })
    }

    fn stream(&self, socket: &str, place: &Place) -> Box<dyn RouteStream> {
        self.0.log.lock().unwrap().push(format!(
            "stream {socket} {} {} {:?} {}",
            place.namespace, place.service, place.pod, place.port
        ));
        Box::new(Fake(tokio::io::duplex(16).0))
    }
}

struct World {
    clusters: ClusterForwards,
    io: Arc<StandIn>,
    clock: Arc<AtomicU64>,
}

struct Options {
    passwords: Option<Arc<dyn Passwords>>,
    run_stop: Option<Stop>,
    own: bool,
    places: Vec<Object>,
    tunnel: Option<Value>,
    own_tunnel: bool,
    /// The clock is moved by the test only; else it moves ASK_REUSE_MS at each reading, so that each check asks again.
    fixed_clock: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            passwords: None,
            run_stop: None,
            own: false,
            places: vec![route()],
            tunnel: None,
            own_tunnel: false,
            fixed_clock: false,
        }
    }
}

fn world(options: Options) -> World {
    let io = Arc::new(StandIn {
        state: Mutex::new(State {
            own: options.own,
            open: true,
            ..State::default()
        }),
        log: Mutex::default(),
        opens: Mutex::default(),
    });
    let clock = Arc::new(AtomicU64::new(0));
    let (at, tunnel, places, fixed) = (clock.clone(), options.tunnel, options.places, options.fixed_clock);
    let found = io.clone();
    let mut setup = Setup::new(
        Env::from_iter([("KSPROXY_STATE_DIR".to_owned(), "/st".to_owned())]),
        "/st/session",
        Arc::new(move |name: &str, again: bool| {
            let mut state = found.state();
            state.again.push(again);
            let problem = match (&state.again_problem, again) {
                (Some(problem), true) => Some(problem.clone()),
                _ => state.problem.clone(),
            };
            let mut target = object(json!({ "name": name, "kubeconfig": "/k.yaml" }));
            if let Some(tunnel) = &tunnel {
                target.insert("tunnel".into(), tunnel.clone());
            }
            Cluster {
                target,
                open: state.open,
                own: state.own,
                problem,
            }
        }),
        Arc::new(move |_: &str| places.clone()),
        Arc::new(Io(io.clone())),
    );
    setup.own_tunnel = options.own_tunnel;
    setup.passwords = options.passwords;
    setup.stop = options.run_stop;
    setup.now = Arc::new(move || {
        if fixed {
            at.load(Ordering::SeqCst)
        } else {
            at.fetch_add(ASK_REUSE_MS, Ordering::SeqCst) + ASK_REUSE_MS
        }
    });
    World {
        clusters: ClusterForwards::new(setup),
        io,
        clock,
    }
}

/// Waits until `check` is true, within 10 s: never a fixed pause that a slow machine could outrun.
async fn until(check: impl Fn() -> bool) {
    for _ in 0..2000 {
        if check() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("not within 10 s");
}

fn ok() -> Proxy {
    Ok(None)
}

fn refused(error: impl Into<String>) -> Proxy {
    Err(error.into())
}

fn closed() -> Proxy {
    refused("the forwards are closed")
}

fn open_of(world: &World, at: usize) -> std::sync::MutexGuard<'_, Vec<OpenedWith>> {
    let opens = world.io.opens.lock().unwrap();
    assert!(opens.len() > at);
    opens
}

fn connect(world: &World, route: &Object, to: &str) -> Result<(), String> {
    world.clusters.connector(route, to)?().map(drop)
}

#[tokio::test]
async fn a_cluster_for_the_port_forwards_only_opens_its_tunnel_and_checks_the_version() {
    let w = world(Options {
        own: true,
        ..Options::default()
    });
    let problem = "port 16443 is also used by project ops; give each project its own port";
    w.io.state().problem = Some(problem.into());
    let said = refused(format!("the forwards of k8s-dev: {problem}"));
    assert_eq!(w.clusters.open("k8s-dev", None).await, said);
    assert_eq!(w.clusters.open_again("k8s-dev", None, None, None).await, said);
    assert!(w.io.log().is_empty(), "nothing was opened");
    w.io.state().problem = None;
    let mut up = ForwardOpen::up(ForwardHandle::stand_in("/s/own"));
    up.version = Some("v1.31.2".into());
    w.io.state().next = Some(up);
    assert_eq!(w.clusters.open("k8s-dev", None).await, Ok(Some("v1.31.2".into())));
    {
        let opens = open_of(&w, 0);
        let first = &opens[0];
        assert_eq!(
            (
                first.target.as_str(),
                first.places,
                first.session_dir.as_str(),
                first.own_tunnel,
                first.version
            ),
            ("k8s-dev", 1, "/st/session", true, true)
        );
        assert_eq!(
            (first.start_ms, first.again, first.password),
            (ksp_kube::forward::FORWARD_START_MS, false, false)
        );
        assert!(!*first.stop.borrow());
    }
    // A reconnect that opens it again: again, so that the ssh of its tunnel cannot ask a question.
    {
        let mut state = w.io.state();
        state.healthy = Some("the cluster does not answer");
        state.next = None;
    }
    let (_send, stop) = watch::channel(false);
    assert_eq!(w.clusters.open_again("k8s-dev", Some(stop), None, None).await, ok());
    assert!(w.io.opens.lock().unwrap().last().unwrap().again);
    // Its DOWN text names the line, whose reconnect opens the cluster again; that of a kubernetes target names it.
    assert_eq!(
        w.clusters.gone_text("k8s-dev", "cache-ui"),
        own_cluster_down("cache-ui")
    );
    assert_eq!(
        own_cluster_down("cache-ui"),
        "its cluster does not answer: if it stays down, run ksproxy reconnect cache-ui or ksproxy start again"
    );
    assert_eq!(
        world(Options::default()).clusters.gone_text("k8s-dev", "cache-ui"),
        cluster_down("k8s-dev")
    );
}

#[tokio::test]
async fn a_cluster_that_is_not_open_is_said_each_time_then_one_proxy_and_its_result_is_kept() {
    let w = world(Options::default());
    w.io.state().open = false;
    assert_eq!(w.clusters.open("k8s-dev", None).await, refused(not_open("k8s-dev")));
    w.io.state().open = true;
    let (a, b) = (w.clusters.open("k8s-dev", None), w.clusters.open("k8s-dev", None));
    assert_eq!((a.await, b.await), (ok(), ok()));
    assert_eq!(w.io.log(), ["open k8s-dev"]);
    let opens = open_of(&w, 0);
    let first = &opens[0];
    assert_eq!(
        (
            first.places,
            first.session_dir.as_str(),
            first.own_tunnel,
            first.version,
            first.again
        ),
        (1, "/st/session", false, false, false)
    );
    assert!(!*first.stop.borrow());
    drop(opens);
    assert_eq!(w.clusters.socket_for("k8s-dev").unwrap(), "/st/s/kfw-k8s-dev");
}

#[tokio::test]
async fn a_reconnect_asks_the_problem_of_an_own_cluster_again_only_when_its_proxy_opens_again() {
    let w = world(Options {
        own: true,
        ..Options::default()
    });
    assert_eq!(w.clusters.open("k8s-dev", None).await, ok());
    let problem = "port 16443 is also used by project ops; give each project its own port";
    w.io.state().again_problem = Some(problem.into());
    w.io.state().again.clear();
    let (_send, stop) = watch::channel(false);
    assert_eq!(
        w.clusters.open_again("k8s-dev", Some(stop.clone()), None, None).await,
        ok()
    );
    assert_eq!(w.io.state().again, [false]);
    assert_eq!(w.io.count("open "), 1);
    // One that does not answer is closed, and its problem asked again before it opens: kept for open too.
    w.io.state().healthy = Some("the cluster does not answer");
    let said = refused(format!("the forwards of k8s-dev: {problem}"));
    assert_eq!(
        w.clusters.open_again("k8s-dev", Some(stop.clone()), None, None).await,
        said
    );
    assert_eq!(w.io.state().again, [false, false, true]);
    assert_eq!(w.io.count("open "), 1);
    assert_eq!(w.io.log().last().unwrap(), "close /s/kfw-1");
    assert_eq!(w.clusters.open("k8s-dev", None).await, said);
    // Once the port is free again, the next reconnect opens it.
    w.io.state().again_problem = None;
    assert_eq!(w.clusters.open_again("k8s-dev", Some(stop), None, None).await, ok());
    assert_eq!(w.io.count("open "), 2);
}

#[tokio::test]
async fn a_failure_and_a_first_problem_are_kept_until_open_again_and_the_problem_closes_the_proxy() {
    let w = world(Options::default());
    w.io.state().next = Some(ForwardOpen::failed(
        "the kubectl proxy of the forwards did not start; see fwd-k8s-dev.log",
    ));
    assert_eq!(
        w.clusters.open("k8s-dev", None).await,
        refused("the forwards of k8s-dev: the kubectl proxy of the forwards did not start; see fwd-k8s-dev.log")
    );
    let mut bad = ForwardOpen::up(ForwardHandle::stand_in("/s/bad"));
    bad.problem = Some("the login of the cluster was refused or failed".into());
    w.io.state().next = Some(bad);
    assert!(w.clusters.open("k8s-dev", None).await.is_err(), "kept");
    assert_eq!(
        w.clusters.open_again("k8s-dev", None, None, None).await,
        refused("the forwards of k8s-dev: the login of the cluster was refused or failed")
    );
    assert_eq!(w.io.log().last().unwrap(), "close /s/bad");
    w.io.state().next = None;
    assert_eq!(w.clusters.open_again("k8s-dev", None, None, None).await, ok());
}

#[tokio::test]
async fn open_asks_each_namespace_once_and_a_route_gets_the_problem_of_its_own() {
    let w = world(Options {
        places: vec![route(), web(), web2()],
        ..Options::default()
    });
    w.io.state().by_namespace.insert("web".into(), FORBIDDEN);
    assert_eq!(w.clusters.open("k8s-dev", Some(&route())).await, ok());
    let forbidden = refused(format!("the forwards of k8s-dev: {FORBIDDEN}"));
    assert_eq!(w.clusters.open("k8s-dev", Some(&web())).await, forbidden);
    assert_eq!(w.clusters.open("k8s-dev", Some(&web2())).await, forbidden);
    assert_eq!(
        w.clusters.open("k8s-dev", None).await,
        ok(),
        "without a route, the proxy alone"
    );
    assert_eq!(w.io.health_services(), ["web1"]);
    // A reconnect that keeps the proxy asks the namespaces again: the role was fixed meanwhile.
    w.io.state().by_namespace.clear();
    assert_eq!(w.clusters.open_again("k8s-dev", None, Some(&web()), None).await, ok());
    assert_eq!(w.clusters.open("k8s-dev", Some(&web2())).await, ok());
    // And one that opens a new proxy asks them anew too.
    w.io.state().by_namespace.insert("web".into(), FORBIDDEN);
    w.io.state().healthy = Some("gone");
    assert_eq!(
        w.clusters.open_again("k8s-dev", None, Some(&web()), None).await,
        forbidden
    );
    assert_eq!(w.clusters.open_again("k8s-dev", None, Some(&route()), None).await, ok());
}

#[tokio::test]
async fn a_stop_while_the_namespaces_are_asked_closes_the_new_proxy_and_keeps_nothing() {
    let w = world(Options {
        places: vec![route(), web()],
        ..Options::default()
    });
    let gate = Gate::new();
    w.io.state().health_wait = Some(gate.clone());
    let opening = tokio::spawn(w.clusters.open("k8s-dev", Some(&web())));
    until(|| w.io.count("health ") == 1).await;
    let closing = tokio::spawn(w.clusters.close_all());
    until(|| w.io.state().seen[0].clone().is_some_and(|s| *s.borrow())).await;
    gate.go();
    assert_eq!(opening.await.unwrap(), closed());
    closing.await.unwrap();
    assert_eq!(w.io.count("close "), 1);
    assert_eq!(w.io.count("close /s/kfw-1"), 1);
}

#[tokio::test]
async fn the_stop_reaches_each_ask_of_a_namespace_and_none_is_asked_after_it() {
    let w = world(Options {
        places: vec![route(), web(), ops()],
        ..Options::default()
    });
    let gate = Gate::new();
    w.io.state().health_wait = Some(gate.clone());
    let opening = tokio::spawn(w.clusters.open("k8s-dev", None));
    until(|| w.io.health_services().len() == 1).await;
    let first = w.io.state().seen[0].clone().unwrap();
    assert!(!*first.borrow());
    let closing = tokio::spawn(w.clusters.close_all());
    until(|| *first.borrow()).await;
    gate.go();
    assert_eq!(opening.await.unwrap(), closed());
    closing.await.unwrap();
    assert_eq!(w.io.health_services(), ["web1"], "ops is not asked once the stop came");

    // A reconnect that keeps its proxy: its health and its asks get the signal of the reconnect.
    let again = world(Options {
        places: vec![route(), web(), ops()],
        ..Options::default()
    });
    assert_eq!(again.clusters.open("k8s-dev", None).await, ok());
    assert_eq!(again.io.health_services(), ["web1", "ops1"]);
    let next = Gate::new();
    again.io.state().health_wait = Some(next.clone());
    let (send, stop) = watch::channel(false);
    let reopening = tokio::spawn(again.clusters.open_again("k8s-dev", Some(stop), None, None));
    until(|| again.io.health_services().len() == 3).await;
    let asked = again.io.state().seen[2].clone().unwrap();
    assert!(!*asked.borrow());
    send.send_replace(true);
    until(|| *asked.borrow()).await;
    next.go();
    reopening.await.unwrap().ok();
    assert_eq!(
        again.io.health_services(),
        ["web1", "ops1", "cache", "web1"],
        "ops is not asked once the stop came"
    );
    until(|| again.io.state().seen[3].clone().is_some_and(|s| *s.borrow())).await;
}

#[derive(Default)]
struct Side {
    calls: Arc<Mutex<Vec<String>>>,
}

impl Side {
    fn call(&self, what: String) {
        self.calls.lock().unwrap().push(what);
    }
}

impl Masters for Side {
    fn socket_for(&self, host: &str) -> Result<String, String> {
        self.call(format!("ssh socketFor {host}"));
        Ok("ssh:socketFor".into())
    }
    fn open(&self, route: &Object, label: Option<&str>) -> Boxed<'static, RouteOpen> {
        self.call(format!("ssh open {} {label:?}", js::to_text(&route["host"])));
        Box::pin(std::future::ready(RouteOpen::failed("ssh:open")))
    }
    fn open_again(
        &self,
        route: &Object,
        _: Option<Stop>,
        again: Option<ksp_kube::routes::Again>,
    ) -> Boxed<'static, RouteOpen> {
        let name = again.and_then(|again| again.name);
        let named = name.map(|name| format!(" for {name}")).unwrap_or_default();
        self.call(format!("ssh openAgain {}{named}", js::to_text(&route["host"])));
        Box::pin(std::future::ready(RouteOpen::failed("ssh:openAgain")))
    }
    fn check(&self, host: &str) -> Boxed<'static, bool> {
        self.call(format!("ssh check {host}"));
        Box::pin(std::future::ready(true))
    }
    fn answers(&self, host: &str) -> Boxed<'static, bool> {
        self.call(format!("ssh answers {host}"));
        Box::pin(std::future::ready(true))
    }
    fn connector(&self, route: &Object, to: &str) -> Result<ksp_kube::routes::Connect, String> {
        self.call(format!("ssh connector {} {to}", js::to_text(&route["host"])));
        Err("ssh:connector".into())
    }
    fn close_all(&self) -> Boxed<'static, ()> {
        self.call("ssh closeAll".into());
        Box::pin(std::future::ready(()))
    }
}

#[tokio::test]
async fn route_masters_send_a_cluster_host_to_the_forwards_and_every_other_to_ssh() {
    let w = world(Options {
        places: vec![route()],
        ..Options::default()
    });
    let side = Arc::new(Side::default());
    let calls = side.calls.clone();
    let m = RouteMasters::new(side, w.clusters.clone());
    let kube = "kubernetes:k8s-dev";
    assert_eq!(m.socket_for(kube).unwrap(), "/st/s/kfw-k8s-dev");
    assert_eq!(m.socket_for("bastion1").unwrap(), "ssh:socketFor");
    assert!(m.open(&route(), None).await.is_ok());
    let ssh = object(json!({ "host": "bastion1", "jumps": [] }));
    assert_eq!(m.open(&ssh, Some("label")).await.error.as_deref(), Some("ssh:open"));
    assert!(m.open_again(&route(), None, None).await.is_ok());
    assert_eq!(
        m.open_again(&ssh, None, None).await.error.as_deref(),
        Some("ssh:openAgain")
    );
    assert!(m.check(kube).await);
    assert!(m.check("bastion1").await);
    assert!(m.answers(kube).await);
    assert!(m.answers("bastion1").await);
    assert_eq!(m.gone_text(kube, "cache-ui").unwrap(), cluster_down("k8s-dev"));
    assert_eq!(m.gone_text("bastion1", "web1"), None);
    assert!(m.connector(&route(), "cache.billing.svc:6379").unwrap()().is_ok());
    assert_eq!(m.connector(&ssh, "x").err().unwrap(), "ssh:connector");
    assert!(m.close_cluster("k8s-dev").await);
    m.close_forwards().await;
    assert_eq!(
        m.open(&route(), None).await.error.as_deref(),
        Some("the forwards are closed")
    );
    m.close_all().await;
    let seen = calls.lock().unwrap().clone();
    assert_eq!(
        seen,
        [
            "ssh socketFor bastion1",
            "ssh open bastion1 Some(\"label\")",
            "ssh openAgain bastion1",
            "ssh check bastion1",
            "ssh answers bastion1",
            "ssh connector bastion1 x",
            "ssh closeAll",
        ]
    );
    // The routes through a cluster went to the forwards, with the route: the proxy was opened once and asked.
    assert_eq!(w.io.count("open "), 1);
}

#[tokio::test]
async fn only_a_cluster_with_a_tunnel_of_its_own_proxy_may_start_an_ssh_that_asks() {
    let tunnel = json!({ "host": "bastion2.example.com", "localPort": 16443, "remote": "127.0.0.1:6443" });
    let with_tunnel = |own, own_tunnel| {
        world(Options {
            own,
            own_tunnel,
            tunnel: Some(tunnel.clone()),
            ..Options::default()
        })
    };
    assert!(with_tunnel(true, false).clusters.asks("k8s-dev"));
    assert!(
        !world(Options {
            own: true,
            ..Options::default()
        })
        .clusters
        .asks("k8s-dev"),
        "no tunnel"
    );
    assert!(
        !with_tunnel(false, false).clusters.asks("k8s-dev"),
        "a target of the start opened its tunnel before"
    );
    assert!(
        with_tunnel(false, true).clusters.asks("k8s-dev"),
        "doctor opens every tunnel itself"
    );
    let m = RouteMasters::new(Arc::new(Side::default()), with_tunnel(true, false).clusters.clone());
    assert!(m.asks("kubernetes:k8s-dev"));
    assert!(!m.asks("bastion1"), "a first server is said by route_asks");
    let first = object(json!({ "host": "bastion1" }));
    assert!(open_may_ask(&first, None));
    assert!(!open_may_ask(&route(), None), "masters without asks");
    assert!(open_may_ask(&route(), Some(&|host: &str| m.asks(host))));
    let other = RouteMasters::new(Arc::new(Side::default()), with_tunnel(false, false).clusters.clone());
    assert!(!open_may_ask(&route(), Some(&|host: &str| other.asks(host))));
}

#[tokio::test]
async fn socket_for_checks_the_socket_of_the_tunnel_of_a_cluster_that_opens_it() {
    let tunnel = json!({ "host": "bastion2.example.com", "localPort": 16443, "remote": "127.0.0.1:6443" });
    let folder = format!("/{}", "d".repeat(80));
    let forwards = |own: bool| {
        let tunnel = tunnel.clone();
        ClusterForwards::new(Setup::new(
            Env::from_iter([("KSPROXY_STATE_DIR".to_owned(), folder.clone())]),
            "/st/session",
            Arc::new(move |name: &str, _: bool| Cluster {
                target: object(json!({ "name": name, "kubeconfig": "/k.yaml", "tunnel": tunnel })),
                open: true,
                own,
                problem: None,
            }),
            Arc::new(|_: &str| vec![route()]),
            Arc::new(Io(Arc::new(StandIn {
                state: Mutex::default(),
                log: Mutex::default(),
                opens: Mutex::default(),
            }))),
        ))
    };
    assert_eq!(
        forwards(false).socket_for("k8s-dev").unwrap(),
        format!("{folder}/s/kfw-k8s-dev")
    );
    let error = forwards(true).socket_for("k8s-dev").unwrap_err();
    assert!(
        error.starts_with("socket path too long (") && error.contains(", limit 83)"),
        "{error}"
    );
}

#[tokio::test]
async fn connector_needs_the_address_of_the_route_and_a_proxy_that_is_open_and_well() {
    let w = world(Options::default());
    assert_eq!(
        w.clusters.connector(&route(), "other.billing.svc:6379").err().unwrap(),
        "its address is not the one of portforward cache-k8s"
    );
    assert_eq!(
        connect(&w, &route(), "CACHE.billing.svc:6379"),
        Err(cluster_down("k8s-dev"))
    );
    assert_eq!(w.clusters.open("k8s-dev", None).await, ok());
    assert_eq!(connect(&w, &route(), "CACHE.billing.svc:6379"), Ok(()));
    assert_eq!(w.io.log().last().unwrap(), "stream /s/kfw-1 billing cache None 6379");
    let pod = with(&route(), json!({ "pod": "cache-0" }));
    assert_eq!(connect(&w, &pod, "cache.billing.svc:6379"), Ok(()));
    assert_eq!(
        w.io.log().last().unwrap(),
        "stream /s/kfw-1 billing cache Some(\"cache-0\") 6379"
    );
    w.io.state().healthy = Some("the kubectl proxy of the forwards does not answer");
    assert!(!w.clusters.check("k8s-dev").await);
    assert_eq!(
        connect(&w, &route(), "cache.billing.svc:6379"),
        Err(cluster_down("k8s-dev"))
    );
    assert!(!w.clusters.answers("k8s-dev").await);
    w.io.state().healthy = None;
    assert!(w.clusters.answers("k8s-dev").await);
    assert!(w.clusters.check("k8s-dev").await);
    assert_eq!(connect(&w, &route(), "cache.billing.svc:6379"), Ok(()));
}

#[tokio::test]
async fn check_is_false_without_a_proxy_and_a_check_that_a_reopen_overtook_keeps_what_the_reopen_set() {
    let w = world(Options::default());
    assert!(!w.clusters.check("k8s-dev").await);
    assert!(!w.clusters.answers("k8s-dev").await);
    assert_eq!(w.clusters.open("k8s-dev", None).await, ok());
    let gate = Gate::new();
    w.io.state().health_wait = Some(gate.clone());
    w.io.state().healthy = Some("the kubectl proxy of the forwards does not answer");
    let checking = tokio::spawn({
        let c = w.clusters.clone();
        async move { c.check("k8s-dev").await }
    });
    until(|| w.io.count("health ") == 1).await;
    w.io.state().health_wait = None;
    assert!(w.clusters.close_cluster("k8s-dev").await);
    assert_eq!(w.clusters.open_again("k8s-dev", None, None, None).await, ok());
    gate.go();
    assert!(checking.await.unwrap());
    assert_eq!(connect(&w, &route(), "cache.billing.svc:6379"), Ok(()));
    assert!(w.io.log().last().unwrap().starts_with("stream /s/kfw-2"));
}

#[tokio::test]
async fn open_again_keeps_a_proxy_that_answers_else_opens_it_again_and_a_stop_opens_nothing() {
    let w = world(Options::default());
    assert_eq!(w.clusters.open("k8s-dev", None).await, ok());
    assert_eq!(w.clusters.open_again("k8s-dev", None, None, None).await, ok());
    assert_eq!(w.io.count("open "), 1);
    w.io.state().healthy = Some("gone");
    let (_send, stop) = watch::channel(true);
    assert_eq!(w.clusters.open_again("k8s-dev", Some(stop), None, None).await, closed());
    assert_eq!(w.io.log().last().unwrap(), "close /s/kfw-1");
    w.io.state().healthy = None;
    // Two at once share one open.
    let (a, b) = (
        w.clusters.open_again("k8s-dev", None, None, None),
        w.clusters.open_again("k8s-dev", None, None, None),
    );
    assert_eq!((a.await, b.await), (ok(), ok()));
    assert_eq!(w.io.count("open "), 2);
    assert_eq!(connect(&w, &route(), "cache.billing.svc:6379"), Ok(()));
    assert!(w.io.log().last().unwrap().starts_with("stream /s/kfw-2"));
}

#[tokio::test]
async fn the_stop_reaches_the_start_of_a_proxy() {
    let w = world(Options::default());
    let go = Gate::new();
    w.io.state().wait = Some(go.clone());
    let opening = tokio::spawn(w.clusters.open("k8s-dev", None));
    until(|| w.io.count("open ") == 1).await;
    let stop = w.io.opens.lock().unwrap()[0].stop.clone();
    let closing = tokio::spawn(w.clusters.close_all());
    until(|| *stop.borrow()).await;
    w.io.state().next = Some(ForwardOpen::failed("stopped"));
    go.go();
    assert_eq!(opening.await.unwrap(), closed());
    closing.await.unwrap();
    assert_eq!(w.io.count("close "), 0);

    // A reconnect that is stopped while its new proxy starts: that start is aborted, and the new proxy is not kept.
    let again = world(Options::default());
    assert_eq!(again.clusters.open("k8s-dev", None).await, ok());
    again.io.state().healthy = Some("gone");
    let next = Gate::new();
    again.io.state().wait = Some(next.clone());
    let (send, stop) = watch::channel(false);
    let reopening = tokio::spawn(again.clusters.open_again("k8s-dev", Some(stop), None, None));
    until(|| again.io.count("open ") == 2).await;
    let second = again.io.opens.lock().unwrap()[1].stop.clone();
    assert!(!*second.borrow());
    send.send_replace(true);
    until(|| *second.borrow()).await;
    next.go();
    assert_eq!(reopening.await.unwrap(), closed());
    let log = again.io.log();
    let closes: Vec<&String> = log.iter().filter(|l| l.starts_with("close ")).collect();
    assert_eq!(closes, ["close /s/kfw-1", "close /s/kfw-2"]);
}

#[tokio::test]
async fn close_cluster_ends_the_proxy_and_the_cluster_is_down_until_open_again() {
    let w = world(Options::default());
    assert!(!w.clusters.close_cluster("k8s-dev").await);
    assert_eq!(w.clusters.open("k8s-dev", None).await, ok());
    assert!(w.clusters.close_cluster("k8s-dev").await);
    assert_eq!(w.io.log().last().unwrap(), "close /s/kfw-1");
    assert_eq!(w.clusters.open("k8s-dev", None).await, refused(cluster_down("k8s-dev")));
    assert!(!w.clusters.check("k8s-dev").await);
    assert_eq!(w.clusters.open_again("k8s-dev", None, None, None).await, ok());
}

#[tokio::test]
async fn close_all_waits_for_an_open_closes_every_proxy_and_nothing_opens_after_it() {
    let w = world(Options::default());
    let go = Gate::new();
    w.io.state().wait = Some(go.clone());
    let opening = tokio::spawn(w.clusters.open("k8s-dev", None));
    let closing = tokio::spawn(w.clusters.close_all());
    go.go();
    assert_eq!(opening.await.unwrap(), closed());
    closing.await.unwrap();
    assert_eq!(w.io.log().last().unwrap(), "close /s/kfw-1");
    assert_eq!(w.clusters.open("k8s-dev", None).await, closed());
    assert_eq!(w.clusters.open_again("k8s-dev", None, None, None).await, closed());
    assert!(!w.clusters.check("k8s-dev").await);
    assert_eq!(
        connect(&w, &route(), "cache.billing.svc:6379"),
        Err(cluster_down("k8s-dev"))
    );
    // An openAgain whose health check ends after closeAll keeps nothing.
    let late = world(Options::default());
    assert_eq!(late.clusters.open("k8s-dev", None).await, ok());
    let answer = Gate::new();
    late.io.state().health_wait = Some(answer.clone());
    let health = tokio::spawn(late.clusters.open_again("k8s-dev", None, None, None));
    until(|| late.io.count("health ") == 1).await;
    let shutting = tokio::spawn(late.clusters.close_all());
    until(|| late.io.state().seen[0].clone().is_some_and(|s| *s.borrow())).await;
    answer.go();
    assert_eq!(health.await.unwrap(), closed());
    shutting.await.unwrap();
}

#[tokio::test]
async fn an_open_again_that_keeps_a_proxy_wins_over_a_check_that_began_before_it() {
    let w = world(Options::default());
    assert_eq!(w.clusters.open("k8s-dev", None).await, ok());
    let late = Gate::new();
    let at_once = Gate::new();
    at_once.go();
    w.io.state().answers = VecDeque::from([
        Answer::Later(late.clone(), Some("the kubectl proxy of the forwards does not answer")),
        Answer::Later(at_once, None),
    ]);
    let checking = tokio::spawn({
        let c = w.clusters.clone();
        async move { c.check("k8s-dev").await }
    });
    until(|| w.io.count("health ") == 1).await;
    assert_eq!(w.clusters.open_again("k8s-dev", None, None, None).await, ok());
    late.go();
    assert!(checking.await.unwrap());
    assert_eq!(connect(&w, &route(), "cache.billing.svc:6379"), Ok(()));
}

#[tokio::test]
async fn one_health_answer_serves_every_check_for_the_reuse_time_of_a_round() {
    let w = world(Options {
        fixed_clock: true,
        ..Options::default()
    });
    assert_eq!(w.clusters.open("k8s-dev", None).await, ok());
    let release = Gate::new();
    w.io.state().health_wait = Some(release.clone());
    let both = tokio::spawn({
        let c = w.clusters.clone();
        async move { tokio::join!(c.check("k8s-dev"), c.answers("k8s-dev")) }
    });
    until(|| w.io.count("health ") == 1).await;
    release.go();
    assert_eq!(both.await.unwrap(), (true, true));
    w.io.state().health_wait = None;
    w.clock.store(ASK_REUSE_MS - 1, Ordering::SeqCst);
    w.io.state().healthy = Some("the kubectl proxy of the forwards does not answer");
    assert!(w.clusters.check("k8s-dev").await);
    assert_eq!(w.io.count("health "), 1);
    // Later, or after an open of the proxy, it asks again.
    w.clock.store(ASK_REUSE_MS, Ordering::SeqCst);
    assert!(!w.clusters.check("k8s-dev").await);
    w.io.state().healthy = None;
    assert_eq!(w.clusters.open_again("k8s-dev", None, None, None).await, ok());
    assert!(w.clusters.check("k8s-dev").await);
    assert_eq!(w.io.count("health "), 4);
}

#[test]
fn the_texts_of_a_route_and_its_places() {
    assert_eq!(
        cluster_down("k8s-dev"),
        "its cluster k8s-dev is down: run ksproxy reconnect k8s-dev"
    );
    let routes = [
        route(),
        object(json!({ "host": "bastion1", "jumps": [] })),
        with(&route(), json!({ "kubernetes": "k8s-prod" })),
    ];
    assert_eq!(places_through(routes.iter(), "k8s-dev"), [route()]);
}

#[test]
fn a_reconnect_whose_forwards_did_not_open_again_is_a_warning() {
    let mut earlier = Vec::new();
    assert_eq!(forwards_again(&mut earlier, "UP", None), "UP");
    let failed = "the forwards of k8s-dev: x";
    assert_eq!(
        forwards_again(&mut earlier, "UP", Some(failed)),
        format!("WARN {failed}")
    );
    assert!(earlier.is_empty());
    assert_eq!(
        forwards_again(&mut earlier, "WARN first", Some("second")),
        "WARN second"
    );
    assert_eq!(earlier, ["first"]);
}

/// The recorded answers of src/kinds/kubernetes/routes.js.
#[test]
fn routes_answer_as_node() {
    use ksp_base::answers;
    let module = "kinds.kubernetes.routes";
    answers::check(module, "clusterDown", |a| {
        Ok(cluster_down(a[0].as_str().unwrap_or_default()).into())
    });
    answers::check(module, "notOpen", |a| {
        Ok(not_open(a[0].as_str().unwrap_or_default()).into())
    });
    answers::check(module, "ownClusterDown", |a| {
        Ok(own_cluster_down(a[0].as_str().unwrap_or_default()).into())
    });
    answers::check(module, "forwardsAgain", |a| {
        let said = a[1].as_str().unwrap_or_default().to_owned();
        let error =
            (!a[2]["ok"].as_bool().unwrap_or_default()).then(|| a[2]["error"].as_str().unwrap_or_default().to_owned());
        let mut earlier: Vec<String> = a[0]
            .as_array()
            .map(|list| list.iter().map(js::to_text).collect())
            .unwrap_or_default();
        let got = forwards_again(&mut earlier, &said, error.as_deref());
        a[0] = json!(earlier);
        Ok(got.into())
    });
    answers::check(module, "openMayAsk", |a| {
        Ok(open_may_ask(&object(a[0].clone()), None).into())
    });
    answers::check(module, "placesThrough", |a| {
        let routes: Vec<Object> = answers::items(&a[0], "map")
            .into_iter()
            .flatten()
            .map(|pair| object(pair[1].clone()))
            .collect();
        Ok(json!(places_through(routes.iter(), a[1].as_str().unwrap_or_default())))
    });
}

/// What a run has for a tunnel with a saved password: what it said and kept.
#[derive(Default)]
struct Run {
    /// Whether the run has private files for a kubeconfig or a key from a source.
    private: bool,
    said: Mutex<Vec<String>>,
    kept: Mutex<Vec<String>>,
}

struct Helper;

impl ksp_base::traits::Askpass for Helper {
    fn login(&self, _: &str, _: &str, _: &str, _: bool) -> Result<Box<dyn ksp_base::traits::AskLogin>, String> {
        Err("not asked here".into())
    }
    fn problem(&self, _: &Object, _: bool) -> Option<String> {
        None
    }
    fn worked(&self, _: &Object) {}
    fn failed(&self, _: &Object) {}
}

impl Access for Run {
    fn lookup<'a>(
        &'a self,
        _: &'a str,
        _: &'a str,
    ) -> Boxed<'a, Result<ksp_base::password_login::Found, ksp_base::password_login::NotFound>> {
        Box::pin(std::future::ready(Ok(ksp_base::password_login::Found {
            value: "x".into(),
            from: "env".into(),
        })))
    }
    fn say(&self, line: &str, label: &str) {
        self.said.lock().unwrap().push(format!("{label}: {line}"));
    }
}

impl Passwords for Run {
    fn askpass(&self) -> Option<Arc<dyn ksp_base::traits::Askpass>> {
        Some(Arc::new(Helper))
    }
    fn remember<'a>(&'a self, names: &'a [String]) -> Boxed<'a, ()> {
        self.kept.lock().unwrap().extend_from_slice(names);
        Box::pin(std::future::ready(()))
    }
    fn private_files(&self) -> Option<Arc<dyn ksp_base::traits::SecretFiles>> {
        let files = || Arc::new(ksp_base::stand_ins::StandInFiles::default()) as Arc<dyn ksp_base::traits::SecretFiles>;
        self.private.then(files)
    }
}

fn saved(run: &Arc<Run>) -> World {
    let tunnel = json!({ "host": "bastion2.example.com", "localPort": 16443, "remote": "127.0.0.1:6443", "passwordEnv": "B2_PASSWORD" });
    world(Options {
        own: true,
        tunnel: Some(tunnel),
        passwords: Some(run.clone()),
        ..Options::default()
    })
}

#[tokio::test]
async fn a_typed_value_is_kept_after_an_open_without_a_problem_and_only_then() {
    let run = Arc::new(Run::default());
    let w = saved(&run);
    assert_eq!(w.clusters.open("k8s-dev", None).await, ok());
    assert!(w.io.opens.lock().unwrap()[0].password);
    assert_eq!(*run.kept.lock().unwrap(), ["B2_PASSWORD"]);
    // Never at a reconnect.
    run.kept.lock().unwrap().clear();
    w.io.state().healthy = Some("gone");
    let again = Again {
        access: run.clone(),
        name: None,
    };
    assert_eq!(w.clusters.open_again("k8s-dev", None, None, Some(again)).await, ok());
    assert!(w.io.opens.lock().unwrap()[1].password);
    assert!(run.kept.lock().unwrap().is_empty());
    // Not when the login did not need it, nor when the first answer has a problem.
    for unused in [true, false] {
        let w = saved(&run);
        let mut up = ForwardOpen::up(ForwardHandle::stand_in("/s/x"));
        if unused {
            up.unused_secrets = vec!["B2_PASSWORD".into()];
        } else {
            up.problem = Some("the login of the cluster was refused or failed".into());
        }
        w.io.state().next = Some(up);
        w.clusters.open("k8s-dev", None).await.ok();
        assert!(run.kept.lock().unwrap().is_empty(), "{unused}");
    }
}

#[tokio::test]
async fn the_way_out_of_a_value_that_the_server_may_have_refused_is_said() {
    let run = Arc::new(Run::default());
    let w = saved(&run);
    let mut failed = ForwardOpen::failed("ssh tunnel: refused");
    failed.gave_secret = Some("B2_PASSWORD".into());
    failed.from = Some("env".into());
    w.io.state().next = Some(failed);
    assert!(w.clusters.open("k8s-dev", None).await.is_err());
    let way = ksp_base::login_texts::way_out_of("B2_PASSWORD", "env");
    assert_eq!(*run.said.lock().unwrap(), [format!("the tunnel of k8s-dev: {way}")]);
    assert!(run.kept.lock().unwrap().is_empty());
}

#[tokio::test]
async fn the_stop_of_the_run_ends_a_start() {
    let (send, stop) = watch::channel(false);
    let w = world(Options {
        run_stop: Some(stop),
        ..Options::default()
    });
    let go = Gate::new();
    w.io.state().wait = Some(go.clone());
    let opening = tokio::spawn(w.clusters.open("k8s-dev", None));
    until(|| w.io.count("open ") == 1).await;
    let at_the_start = w.io.opens.lock().unwrap()[0].stop.clone();
    send.send_replace(true);
    until(|| *at_the_start.borrow()).await;
    go.go();
    assert_eq!(opening.await.unwrap(), closed());
    assert_eq!(w.io.state().closed, 1);
}

#[tokio::test]
async fn a_check_that_a_close_overtook_does_not_say_that_the_proxy_answers() {
    let w = world(Options::default());
    assert_eq!(w.clusters.open("k8s-dev", None).await, ok());
    let answer = Gate::new();
    w.io.state().health_wait = Some(answer.clone());
    let checking = tokio::spawn({
        let c = w.clusters.clone();
        async move { c.check("k8s-dev").await }
    });
    until(|| w.io.count("health ") == 1).await;
    assert!(w.clusters.close_cluster("k8s-dev").await);
    answer.go();
    assert!(!checking.await.unwrap());
}

#[tokio::test]
async fn close_cluster_and_close_all_wait_for_a_start_that_is_under_way() {
    for all in [false, true] {
        let w = world(Options::default());
        let go = Gate::new();
        w.io.state().wait = Some(go.clone());
        let opening = tokio::spawn(w.clusters.open("k8s-dev", None));
        until(|| w.io.count("open ") == 1).await;
        let c = w.clusters.clone();
        let closing = tokio::spawn(async move {
            if all {
                c.close_all().await;
            } else {
                assert!(c.close_cluster("k8s-dev").await);
            }
        });
        // A close that did not wait would be done long before this.
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(!closing.is_finished(), "{all}");
        go.go();
        closing.await.unwrap();
        opening.await.unwrap().ok();
        assert_eq!(w.io.state().closed, 1, "{all}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn callers_on_several_threads_start_one_proxy() {
    for round in 0..3000 {
        let w = world(Options::default());
        let start = Arc::new(tokio::sync::Barrier::new(4));
        let callers: Vec<_> = (0..4)
            .map(|i| {
                let (c, start) = (w.clusters.clone(), start.clone());
                tokio::spawn(async move {
                    start.wait().await;
                    if i % 2 == 0 {
                        c.open("k8s-dev", None).await
                    } else {
                        c.open_again("k8s-dev", None, None, None).await
                    }
                })
            })
            .collect();
        for caller in callers {
            assert_eq!(caller.await.unwrap(), ok());
        }
        w.clusters.close_all().await;
        assert_eq!(
            w.io.count("open "),
            w.io.state().closed,
            "round {round}: {:?}",
            w.io.log()
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_close_goes_on_when_its_caller_stops_waiting() {
    let w = world(Options::default());
    assert_eq!(w.clusters.open("k8s-dev", None).await, ok());
    let go = Gate::new();
    w.io.state().close_wait = Some(go.clone());
    let closing = tokio::spawn(w.clusters.close_cluster("k8s-dev"));
    until(|| w.io.count("close ") == 1).await;
    closing.abort();
    assert!(closing.await.is_err());
    go.go();
    until(|| w.io.state().closed == 1).await;
    let down = refused(cluster_down("k8s-dev"));
    let c = w.clusters.clone();
    for _ in 0..2000 {
        if c.open("k8s-dev", None).await == down {
            return;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("the cluster was not marked as down");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_start_that_panics_leaves_the_cluster_to_be_opened_again() {
    let w = world(Options::default());
    w.io.state().panics = true;
    let first = w.clusters.open("k8s-dev", None).await;
    assert_eq!(first, refused("the forwards of k8s-dev: the start failed"));
    assert_eq!(w.clusters.open_again("k8s-dev", None, None, None).await, ok());
}

// A close that panics costs its own cluster only: the others are closed, and no earlier open is told again.
#[tokio::test]
async fn a_close_that_panics_leaves_no_other_cluster_open() {
    let w = world(Options::default());
    assert_eq!(w.clusters.open("k8s-dev", None).await, ok());
    assert_eq!(w.clusters.open("k8s-test", None).await, ok());
    w.io.state().close_panics = true;
    w.clusters.close_all().await;
    assert_eq!((w.io.count("close "), w.io.state().closed), (2, 1));
}

#[tokio::test]
async fn a_close_that_panics_leaves_no_open_that_reads_as_done() {
    let w = world(Options::default());
    assert_eq!(w.clusters.open("k8s-dev", None).await, ok());
    w.io.state().close_panics = true;
    assert!(w.clusters.close_cluster("k8s-dev").await);
    assert_eq!(w.clusters.open("k8s-dev", None).await, refused(cluster_down("k8s-dev")));
    assert_eq!(w.clusters.open_again("k8s-dev", None, None, None).await, ok());
}

#[tokio::test]
async fn a_run_with_private_files_gives_the_open_the_name_they_are_written_under() {
    let run = Arc::new(Run {
        private: true,
        ..Run::default()
    });
    let w = saved(&run);
    assert_eq!(w.clusters.open("k8s-dev", None).await, ok());
    assert_eq!(
        w.io.opens.lock().unwrap()[0].keys.as_deref(),
        Some("the tunnel of k8s-dev")
    );
    let side = Arc::new(Side::default());
    let m = RouteMasters::new(side.clone(), w.clusters.clone());
    assert!(
        Arc::ptr_eq(m.masters(), &side),
        "the runner of the JavaScript is that of the masters"
    );
}

// src/start.js, openAgain: the name of what is opened again goes to the ssh connections with the route.
#[tokio::test]
async fn the_name_of_a_reconnect_reaches_the_ssh_connections() {
    let w = world(Options::default());
    let side = Arc::new(Side::default());
    let calls = side.calls.clone();
    let m = RouteMasters::new(side, w.clusters.clone());
    let ssh = object(json!({ "host": "bastion1", "jumps": [] }));
    let again = Again {
        access: Arc::new(Run::default()),
        name: Some("web1".into()),
    };
    m.open_again(&ssh, None, Some(again)).await;
    assert_eq!(*calls.lock().unwrap(), ["ssh openAgain bastion1 for web1"]);
}

// The terminal of a process whose input holds one Ctrl-C, and the Ctrl-C that it passed on to the process.
#[derive(Default)]
struct Typed {
    interrupts: AtomicUsize,
}

struct OneCtrlC(bool);

impl Keys for OneCtrlC {
    fn next(&mut self) -> Boxed<'_, std::io::Result<Cleared>> {
        Box::pin(async move {
            if std::mem::replace(&mut self.0, true) {
                std::future::pending::<()>().await;
            }
            Ok(Cleared::from("\u{3}".to_owned()))
        })
    }
    fn end(&mut self) -> Vec<Cleared> {
        Vec::new()
    }
}

impl Console for Typed {
    fn is_terminal(&self) -> bool {
        true
    }
    fn raw(&self) -> std::io::Result<Box<dyn std::any::Any + Send>> {
        Ok(Box::new(()))
    }
    fn keys(&self) -> std::io::Result<Box<dyn Keys>> {
        Ok(Box::new(OneCtrlC(false)))
    }
    fn write(&self, _: &str) {}
    fn interrupt(&self) {
        self.interrupts.fetch_add(1, Ordering::SeqCst);
    }
    fn hung_up(&self) -> Boxed<'_, ()> {
        Box::pin(std::future::pending())
    }
}

// The lookup asks a question, as that of a store that is locked does.
struct Asks {
    terminal: Arc<Terminal>,
    answered: Mutex<Vec<String>>,
}

impl Access for Asks {
    fn lookup<'a>(&'a self, _: &'a str, _: &'a str) -> Boxed<'a, Result<Found, NotFound>> {
        Box::pin(async move {
            let (_keep, stop) = watch::channel(false);
            let answer = self.terminal.ask_alone("passphrase: ", stop).await;
            let kind = match answer {
                ksp_base::traits::Typed::Cancelled => "cancelled",
                _ => "answered",
            };
            self.answered.lock().unwrap().push(kind.to_owned());
            Err(NotFound {
                error: "locked".into(),
                unasked: true,
            })
        })
    }
    fn say(&self, _: &str, _: &str) {}
}

#[tokio::test]
async fn a_password_that_the_proxy_looks_up_at_a_reconnect_is_asked_inside_the_scope_of_the_reconnect() {
    let w = saved(&Arc::new(Run::default()));
    assert_eq!(w.clusters.open("k8s-dev", None).await, ok());
    w.io.state().healthy = Some("gone");
    w.io.state().looks_up = true;
    let console = Arc::new(Typed::default());
    let asks = Arc::new(Asks {
        terminal: Arc::new(Terminal::with(console.clone())),
        answered: Mutex::default(),
    });
    let again = Again {
        access: asks.clone(),
        name: None,
    };
    let terminal = asks.terminal.clone();
    let clusters = &w.clusters;
    let work = Box::pin(async move {
        clusters.open_again("k8s-dev", None, None, Some(again)).await.ok();
    });
    terminal.ctrl_c_cancels(None, None, work).await;
    assert_eq!(*asks.answered.lock().unwrap(), ["cancelled"]);
    // The Ctrl-C cancelled the question and nothing else.
    assert_eq!(console.interrupts.load(Ordering::SeqCst), 0);
}

// test/private-files-errors.test.js, "an open again of the forwards without a lookup gives the proxy none".
#[tokio::test]
async fn an_open_again_without_a_lookup_gives_the_proxy_none() {
    let run = Arc::new(Run {
        private: true,
        ..Run::default()
    });
    let w = saved(&run);
    assert_eq!(w.clusters.open("k8s-dev", None).await, ok());
    assert!(w.clusters.close_cluster("k8s-dev").await);
    assert_eq!(w.clusters.open_again("k8s-dev", None, None, None).await, ok());
    let opens = w.io.opens.lock().unwrap();
    assert_eq!(opens.len(), 2);
    assert!(opens[1].keys.is_some() && !opens[1].looks_up);
}
