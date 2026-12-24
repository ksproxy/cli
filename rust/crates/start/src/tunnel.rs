//! The service tunnel of one target (`openTunnel`, `streamTunnel`, `runTunnel` and the trial of src/start.js): the first
//! server, the connector and the listener or the runs, then one check of the service through it.

use std::any::Any;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use ksp_agent::tools::{TunnelControl, keep_tunnel};
use ksp_base::command::Output;
use ksp_base::text::clip;
use ksp_base::traits::{
    Boxed, CheckCtx, Checkup, Duplex, Kind, Opened, Performed, RouteStream, Stop, StreamEnd, Tunnel, TunnelWay, stopped,
};
use ksp_base::{Env, Object, js};
use ksp_inventory::portforward::route_said;
use ksp_kube::routes::{Connect, route_asks};
use ksp_ssh::listener::Listener;
use ksp_ssh::shared::{RunOptions, Runner, TunnelRoute};
use serde_json::Value;
use tokio::sync::watch;

use crate::routes::Routes;

// The time limit of the trial is this for the first server and for each jump, and this much more.
const STEP: Duration = Duration::from_millis(10000);
// After a failed trial, how long each of its streams is given to end, so that its reason is known.
const EXIT_WAIT: Duration = Duration::from_millis(3000);
const REASON_MAX: usize = 300;
const NOT_ANSWERING: &str = "the shared connection of its tunnel does not answer";

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The DOWN text of a target whose route does not answer: that of its cluster, of its port forward, or of its first
/// server. It names the target of its line for the reconnect, and never the first server.
fn gone_text(route: &Object, name: &str, masters: &Routes) -> String {
    let host = route.get("host").and_then(Value::as_str).unwrap_or_default();
    if let Some(text) = masters.gone_text(host, name) {
        return text;
    }
    let tail = format!("if it stays down, run ksproxy reconnect {name} or ksproxy start again");
    match route.get("forward").and_then(Value::as_str) {
        Some(forward) => format!("the route of portforward {forward} does not answer: {tail}"),
        None => format!("{NOT_ANSWERING}: {tail}"),
    }
}

// The reason of a trial whose shared connection does not answer: the text of its cluster, else of its port forward or
// of its first server, which is never named.
fn unanswered(forward: Option<&str>, host: &str, name: &str, masters: &Routes) -> String {
    masters.gone_text(host, name).unwrap_or_else(|| match forward {
        Some(forward) => format!("the route of portforward {forward} does not answer"),
        None => NOT_ANSWERING.to_owned(),
    })
}

// What the trial sees of its streams and runs: the errors of those that could not be made, and why each of the others
// ended.
#[derive(Default)]
struct Seen {
    errors: Vec<String>,
    reasons: Vec<Reason>,
}

enum Reason {
    Stream(Arc<dyn StreamEnd>),
    Run(watch::Receiver<Option<Option<String>>>),
}

impl Reason {
    async fn wait(self) -> Option<String> {
        match self {
            Reason::Stream(end) => end.exited().await,
            Reason::Run(mut ended) => {
                let ended = ended.wait_for(Option::is_some).await.ok()?;
                ended.clone().flatten()
            }
        }
    }
}

#[derive(Default)]
struct Watch(Mutex<Option<Seen>>);

impl Watch {
    fn see(&self, note: impl FnOnce(&mut Seen)) {
        if let Some(seen) = lock(&self.0).as_mut() {
            note(seen);
        }
    }
}

// The streams of a tunnel that are still open.
#[derive(Default)]
struct Streams {
    live: Mutex<BTreeMap<u64, Arc<dyn StreamEnd>>>,
    next: AtomicU64,
}

// The runs of a tunnel that are still going.
struct Runs {
    stop: watch::Sender<bool>,
    going: watch::Sender<usize>,
}

impl Default for Runs {
    fn default() -> Self {
        Runs {
            stop: watch::Sender::new(false),
            going: watch::Sender::new(0),
        }
    }
}

// Counts one run while it is going, also one whose future is dropped.
struct Going(Arc<Runs>);

impl Drop for Going {
    fn drop(&mut self) {
        self.0.going.send_modify(|going| *going -= 1);
    }
}

/// The state of the tunnel of one target, which nothing of a kind can reach.
pub(crate) struct TunnelState {
    route: Object,
    masters: Weak<Routes>,
    down: AtomicBool,
    closed: AtomicBool,
    listener: Mutex<Option<Arc<Listener>>>,
    streams: Arc<Streams>,
    runs: Arc<Runs>,
}

impl TunnelState {
    /// The state of a tunnel through `host`, with nothing open.
    #[cfg(test)]
    pub(crate) fn through(host: &str, masters: &Arc<Routes>) -> Arc<TunnelState> {
        let mut route = Object::new();
        route.insert("host".into(), host.into());
        Arc::new(TunnelState {
            route,
            masters: Arc::downgrade(masters),
            down: AtomicBool::new(false),
            closed: AtomicBool::new(false),
            listener: Mutex::default(),
            streams: Arc::default(),
            runs: Arc::default(),
        })
    }

    fn host(&self) -> &str {
        self.route.get("host").and_then(Value::as_str).unwrap_or_default()
    }

    /// `check` of the control and `tunnelChecked`: down while the check of the shared connection fails, and always down
    /// once the tunnel was closed, so that a check that ends late never makes a closed tunnel look up again.
    pub(crate) async fn check(&self) -> bool {
        let ok = match self.masters.upgrade() {
            Some(masters) => masters.check(self.host()).await,
            None => false,
        };
        self.marked(ok)
    }

    // A close between the look at `closed` and the store would leave a closed tunnel up: it is looked at again.
    fn marked(&self, ok: bool) -> bool {
        self.down
            .store(self.closed.load(Ordering::SeqCst) || !ok, Ordering::SeqCst);
        if self.closed.load(Ordering::SeqCst) {
            self.down.store(true, Ordering::SeqCst);
        }
        self.down.load(Ordering::SeqCst)
    }

    /// The DOWN text of the target `name`.
    pub(crate) fn gone(&self, name: &str) -> String {
        match self.masters.upgrade() {
            Some(masters) => gone_text(&self.route, name, &masters),
            None => NOT_ANSWERING.to_owned(),
        }
    }

    fn shut(&self) {
        self.closed.store(true, Ordering::SeqCst);
        self.down.store(true, Ordering::SeqCst);
    }

    // Everything that can be ended without waiting.
    fn drop_now(&self) {
        self.shut();
        drop(lock(&self.listener).take());
        for end in lock(&self.streams.live).values() {
            end.destroy();
        }
        self.runs.stop.send_replace(true);
    }

    // The listener, which waits for its holds, then every stream still open and every run, until their ssh is gone.
    async fn end(&self) {
        let listener = lock(&self.listener).take();
        if let Some(listener) = listener {
            listener.close().await;
        }
        let live: Vec<_> = lock(&self.streams.live).values().cloned().collect();
        for end in &live {
            end.destroy();
        }
        for end in &live {
            end.closed().await;
        }
        self.runs.stop.send_replace(true);
        self.runs.going.subscribe().wait_for(|going| *going == 0).await.ok();
    }
}

impl TunnelControl for TunnelState {
    fn down(&self) -> bool {
        self.down.load(Ordering::SeqCst)
    }

    fn hold(&self) -> Option<Box<dyn Any + Send>> {
        if self.down() {
            return None;
        }
        let listener = lock(&self.listener);
        listener
            .as_ref()
            .map(|listener| Box::new(listener.hold()) as Box<dyn Any + Send>)
    }
}

/// An open tunnel, with what ends it. **Drop** ends what it can without waiting.
pub(crate) struct TunnelGuard {
    object: Arc<dyn Tunnel>,
    state: Arc<TunnelState>,
    closed: bool,
}

impl TunnelGuard {
    pub(crate) fn object(&self) -> Arc<dyn Tunnel> {
        self.object.clone()
    }

    pub(crate) fn state(&self) -> &Arc<TunnelState> {
        &self.state
    }

    pub(crate) fn hold(&self) -> Option<Box<dyn Any + Send>> {
        self.state.hold()
    }

    /// The close within `limit`; one that passes it runs on.
    pub(crate) async fn close(mut self, limit: Duration) {
        self.closed = true;
        self.state.shut();
        let state = self.state.clone();
        let ending = tokio::spawn(async move { state.end().await });
        tokio::time::timeout(limit, ending).await.ok();
    }
}

impl Drop for TunnelGuard {
    fn drop(&mut self) {
        if !self.closed {
            self.state.drop_now();
        }
    }
}

// The tunnel as a kind gets it.
struct Streamed {
    connect: Arc<dyn Fn() -> Result<Box<dyn RouteStream>, String> + Send + Sync>,
}

impl Tunnel for Streamed {
    fn connect(&self) -> Boxed<'_, Result<Box<dyn Duplex>, String>> {
        Box::pin(async { (self.connect)().map(|stream| stream as Box<dyn Duplex>) })
    }
}

struct Listening {
    port: u16,
    forward: Option<String>,
    state: Weak<TunnelState>,
}

impl Tunnel for Listening {
    fn address(&self) -> Option<(String, u16, Option<String>)> {
        Some((ksp_ssh::listener::HOST.to_owned(), self.port, self.forward.clone()))
    }

    fn hold(&self) -> Option<Box<dyn Any + Send>> {
        self.state.upgrade()?.hold()
    }
}

struct Ran {
    runner: Arc<Runner>,
    watch: Arc<Watch>,
    runs: Arc<Runs>,
}

impl Tunnel for Ran {
    fn run<'a>(
        &'a self,
        words: &'a [String],
        input: &'a [u8],
        time_limit: Duration,
        max_bytes: usize,
        stop: Stop,
        kill_at_limit: bool,
    ) -> Boxed<'a, Result<Performed, String>> {
        Box::pin(async move {
            // The stop of the call, or of the end of the tunnel.
            let (either, stops) = watch::channel(false);
            let ends = self.runs.stop.subscribe();
            let started = self.runner.run(
                words,
                RunOptions {
                    input: Some(input.to_vec()),
                    timeout: time_limit,
                    max_bytes,
                    stop: Some(stops),
                    kill_at_limit,
                },
            );
            let started = match started {
                Ok(started) => started,
                Err(error) => {
                    self.watch.see(|seen| seen.errors.push(error.clone()));
                    return Err(error);
                }
            };
            let (ended, reason) = watch::channel(None);
            self.watch.see(|seen| seen.reasons.push(Reason::Run(reason)));
            self.runs.going.send_modify(|going| *going += 1);
            let _going = Going(self.runs.clone());
            let mut started = std::pin::pin!(started);
            let done = tokio::select! {
                done = &mut started => done,
                () = async {
                    tokio::select! {
                        () = stopped(stop) => {}
                        () = stopped(ends) => {}
                    }
                } => {
                    either.send_replace(true);
                    started.await
                }
            };
            match done {
                Ok(done) => {
                    ended.send_replace(Some(done.reason));
                    Ok(performed(done.result))
                }
                Err(error) => {
                    ended.send_replace(Some(None));
                    Err(js::system_error(&error, "mkdtemp", &[]))
                }
            }
        })
    }
}

fn performed(output: Output) -> Performed {
    Performed {
        exit_code: output.exit_code,
        stdout: output.stdout,
        stderr: output.stderr,
        timed_out: output.timed_out,
        truncated: output.truncated,
        cut_off: output.cut_off,
        ..Performed::default()
    }
}

/// What `open_tunnel` gave.
pub(crate) enum Made {
    Open(TunnelGuard),
    Skipped {
        message: String,
        way_out: Option<String>,
        first_failed: bool,
    },
    /// The stop came: all is closed.
    Late,
}

fn skipped(message: impl Into<String>) -> Made {
    Made::Skipped {
        message: message.into(),
        way_out: None,
        first_failed: false,
    }
}

pub(crate) struct TunnelOptions<'a> {
    pub route: Object,
    pub masters: Arc<Routes>,
    pub env: &'a Env,
    pub stop: Stop,
    /// `limits.tunnelStepMs`.
    pub step: Option<Duration>,
    pub extra_ca_bundle: Option<&'a str>,
}

// The streams of a kind that makes its own connections, or that a listener joins to each of its connections. A throw
// of the connector and the reason of each stream are seen by the trial.
fn connector_of(
    raw: Connect,
    watch: Arc<Watch>,
    streams: Arc<Streams>,
) -> Arc<dyn Fn() -> Result<Box<dyn RouteStream>, String> + Send + Sync> {
    Arc::new(move || {
        let stream = raw().inspect_err(|error| watch.see(|seen| seen.errors.push(error.clone())))?;
        let end = stream.handle();
        let id = streams.next.fetch_add(1, Ordering::SeqCst);
        lock(&streams.live).insert(id, end.clone());
        watch.see(|seen| seen.reasons.push(Reason::Stream(end.clone())));
        let kept = streams.clone();
        tokio::spawn(async move {
            end.closed().await;
            lock(&kept.live).remove(&id);
        });
        Ok(stream)
    })
}

/// The tunnel of one target before its kind's open. Kept with `keep_tunnel`.
pub(crate) async fn open_tunnel(
    kind: &Arc<dyn Kind>,
    target: &Object,
    secrets: &Env,
    options: TunnelOptions<'_>,
) -> Made {
    let TunnelOptions {
        route,
        masters,
        env,
        stop,
        step,
        extra_ca_bundle,
    } = options;
    let first = masters.open(&route, None).await;
    // No first server is named. The error of the route of a port forward is said without a host either.
    if let Some(error) = first.error {
        return Made::Skipped {
            message: route_said(&route, &error),
            way_out: None,
            first_failed: route_asks(&route),
        };
    }
    let watch = Arc::new(Watch::default());
    let state = Arc::new(TunnelState {
        route: route.clone(),
        masters: Arc::downgrade(&masters),
        down: AtomicBool::new(false),
        closed: AtomicBool::new(false),
        listener: Mutex::default(),
        streams: Arc::default(),
        runs: Arc::default(),
    });
    let way = match TunnelRoute::of(&route) {
        Ok(way) => way,
        Err(error) => return skipped(error),
    };
    let object: Arc<dyn Tunnel> = if kind.tunnel_way() == TunnelWay::Runs {
        match masters.masters().0.runner(&way) {
            Ok(runner) => Arc::new(Ran {
                runner: Arc::new(runner),
                watch: watch.clone(),
                runs: state.runs.clone(),
            }),
            Err(error) => return skipped(error),
        }
    } else {
        // The kind gives the address, or its refusal; the text of that holds no secret.
        let address = match kind.tunnel_to(target, secrets) {
            Ok(address) => address,
            Err(refusal) => return skipped(refusal),
        };
        let raw = match masters.connector(&route, &address) {
            Ok(raw) => raw,
            Err(error) => return skipped(error),
        };
        let connect = connector_of(raw, watch.clone(), state.streams.clone());
        if kind.tunnel_way() == TunnelWay::Listener {
            let listener = match Listener::open(connect).await {
                Ok(listener) => listener,
                Err(error) => return skipped(format!("the loopback port could not be opened: {error}")),
            };
            let port = listener.port();
            *lock(&state.listener) = Some(Arc::new(listener));
            Arc::new(Listening {
                port,
                forward: route.get("forward").and_then(Value::as_str).map(str::to_owned),
                state: Arc::downgrade(&state),
            })
        } else {
            Arc::new(Streamed { connect })
        }
    };
    // From here the drop of the guard ends the tunnel, also when this future is dropped in the trial.
    let guard = TunnelGuard {
        object,
        state: state.clone(),
        closed: false,
    };
    keep_tunnel(&guard.object(), state.clone());

    *lock(&watch.0) = Some(Seen::default());
    let probe = Opened {
        target: target.clone(),
        tunnel: Some(guard.object()),
        ..Opened::default()
    };
    let step = step.unwrap_or(STEP);
    let jumps = u32::try_from(way.jumps.len()).unwrap_or(u32::MAX);
    let limit = step.saturating_mul(jumps.saturating_add(1)).saturating_add(step);
    let held = guard.hold();
    let trial = trial_of(&**kind, &probe, env, secrets, extra_ca_bundle, limit, stop.clone()).await;
    drop(held);
    let seen = lock(&watch.0).take().unwrap_or_default();
    if *stop.borrow() {
        guard.close(EXIT_WAIT).await;
        return Made::Late;
    }
    if trial.ok {
        return Made::Open(guard);
    }
    let mut reason = route_failure(seen).await;
    // No reason from the route: its streams may still have ended because the shared connection stopped answering, which
    // one check of that connection tells. The check only asks: its answer is not kept.
    let host = way.host.as_str();
    if reason.is_none() && !*stop.borrow() && !masters.answers(host).await {
        let name = target.get("name").and_then(Value::as_str).unwrap_or_default();
        reason = Some(unanswered(way.forward.as_deref(), host, name, &masters));
    }
    guard.close(EXIT_WAIT).await;
    // A stop during the wait for the reason: nothing more is said.
    if *stop.borrow() {
        return Made::Late;
    }
    if let Some(reason) = reason {
        return skipped(format!("the route failed: {}", route_said(&route, &one_line(&reason))));
    }
    // A trial with a way out failed as open would: its reason as it is, and the way out for a line of its own.
    if let Some(way_out) = trial.way_out.clone() {
        return Made::Skipped {
            message: one_line(&trial.detail),
            way_out: Some(way_out),
            first_failed: false,
        };
    }
    // A client on a server reaches no service through the route: its reason as it is.
    if kind.tunnel_way() == TunnelWay::Runs {
        return skipped(one_line(&trial.detail));
    }
    skipped(format!(
        "the service did not answer through the tunnel: {}",
        one_line(&trial.detail)
    ))
}

// The trial: the doctor hook of the kind, run once through the tunnel, within the limit and until the stop. A way out
// counts only when it and the reason are texts that are not empty.
async fn trial_of(
    kind: &dyn Kind,
    probe: &Opened,
    env: &Env,
    secrets: &Env,
    extra_ca_bundle: Option<&str>,
    limit: Duration,
    stop: Stop,
) -> Checkup {
    let failed = |detail: String| Checkup {
        ok: false,
        detail,
        way_out: None,
    };
    let (end, ended) = watch::channel(false);
    let checked = kind.doctor(CheckCtx {
        env,
        secrets,
        time_limit: limit,
        stop: ended,
        opened: probe,
        extra_ca_bundle,
    });
    let mut checked = std::pin::pin!(checked);
    let got = tokio::select! {
        biased;
        () = stopped(stop) => failed("stopped".to_owned()),
        got = tokio::time::timeout(limit, &mut checked) => got.unwrap_or_else(|_| {
            let seconds = js::to_text(&Value::from(limit.as_secs_f64()));
            failed(format!("the check did not finish within {seconds} seconds"))
        }),
    };
    end.send_replace(true);
    let said = |text: &str| !js::trim(text).is_empty();
    Checkup {
        way_out: got.way_out.clone().filter(|way_out| said(way_out) && said(&got.detail)),
        ..got
    }
}

// Why the route of a failed trial failed, or None when it did not: the error of a connection or a run that could not be
// made, else the first reason of one that ended with an error, each given some time to end.
async fn route_failure(seen: Seen) -> Option<String> {
    if let Some(first) = seen.errors.into_iter().next() {
        return Some(first);
    }
    let waits: Vec<_> = seen
        .reasons
        .into_iter()
        .map(|reason| tokio::spawn(async move { tokio::time::timeout(EXIT_WAIT, reason.wait()).await.ok().flatten() }))
        .collect();
    let mut first = None;
    for wait in waits {
        first = first.or(wait.await.ok().flatten());
    }
    first
}

// The text on one line, cut.
fn one_line(text: &str) -> String {
    let trimmed = js::trim(text);
    let mut out = String::new();
    // Each run of white space that holds a new line is "; ".
    let mut space = String::new();
    for c in trimmed.chars() {
        if js::is_space(c) {
            space.push(c);
            continue;
        }
        if space.contains('\n') {
            out.push_str("; ");
        } else {
            out.push_str(&space);
        }
        space.clear();
        out.push(c);
    }
    clip(&out, REASON_MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ksp_base::checks::CLUSTER_HOST;
    use ksp_kube::routes::{Cluster, ClusterOf};

    // Routes that open nothing, and whose clusters have no kubernetes target of the start.
    fn routes(own: bool) -> Routes {
        let cluster: ClusterOf = Arc::new(move |_, _| Cluster {
            target: Object::new(),
            open: false,
            own,
            problem: None,
        });
        crate::routes::route_masters(crate::routes::RoutesSetup {
            env: Env::new(),
            session_dir: String::new(),
            logins: None,
            routes: Vec::new(),
            cluster,
            stop: None,
            own_tunnel: false,
            start_ms: None,
        })
    }

    fn route(host: &str, forward: Option<&str>) -> Object {
        let mut route = Object::new();
        route.insert("host".into(), host.into());
        if let Some(forward) = forward {
            route.insert("forward".into(), forward.into());
        }
        route
    }

    fn state() -> TunnelState {
        TunnelState {
            route: route("bastion1", None),
            masters: Weak::new(),
            down: AtomicBool::new(false),
            closed: AtomicBool::new(false),
            listener: Mutex::default(),
            streams: Arc::default(),
            runs: Arc::default(),
        }
    }

    #[test]
    fn a_check_that_ends_after_the_close_leaves_the_tunnel_down() {
        let state = state();
        assert!(!state.marked(true));
        assert!(state.marked(false));
        assert!(!state.marked(true));
        state.shut();
        assert!(state.marked(true));
        assert!(state.down());
    }

    // The close can come between the look of a check at `closed` and its store. By chance, so many times.
    #[test]
    fn a_close_that_meets_a_check_leaves_the_tunnel_down() {
        for round in 0..20_000 {
            let tunnel = Arc::new(state());
            let go = Arc::new(std::sync::Barrier::new(2));
            let (other, start) = (tunnel.clone(), go.clone());
            let closes = std::thread::spawn(move || {
                start.wait();
                other.shut();
            });
            go.wait();
            tunnel.marked(true);
            closes.join().expect("closed");
            assert!(tunnel.down(), "round {round}");
        }
    }

    #[tokio::test]
    async fn a_tunnel_that_is_down_is_not_held() {
        let state = state();
        let none: Connect = Box::new(|| Err("nothing connects".to_owned()));
        let watch = Arc::new(Watch::default());
        let listener = Listener::open(connector_of(none, watch, Arc::default())).await;
        *lock(&state.listener) = Some(Arc::new(listener.expect("a port")));
        assert!(state.hold().is_some());
        state.marked(false);
        assert!(state.hold().is_none());
        state.marked(true);
        assert!(state.hold().is_some());
    }

    #[test]
    fn a_route_that_does_not_answer_is_named_by_what_it_is() {
        let cluster = format!("{CLUSTER_HOST}prod");
        let tail = "if it stays down, run ksproxy reconnect db1 or ksproxy start again";
        let masters = routes(false);
        assert_eq!(
            gone_text(&route("bastion1", None), "db1", &masters),
            format!("the shared connection of its tunnel does not answer: {tail}")
        );
        assert_eq!(
            gone_text(&route("bastion1", Some("db-port")), "db1", &masters),
            format!("the route of portforward db-port does not answer: {tail}")
        );
        assert_eq!(
            gone_text(&route(&cluster, None), "db1", &masters),
            "its cluster prod is down: run ksproxy reconnect prod"
        );
        assert_eq!(
            gone_text(&route(&cluster, None), "db1", &routes(true)),
            format!("its cluster does not answer: {tail}")
        );
        // The reason of a trial, which has no way out of its own.
        assert_eq!(
            unanswered(None, "bastion1", "db1", &masters),
            "the shared connection of its tunnel does not answer"
        );
        assert_eq!(
            unanswered(Some("db-port"), "bastion1", "db1", &masters),
            "the route of portforward db-port does not answer"
        );
        assert_eq!(
            unanswered(Some("db-port"), &cluster, "db1", &masters),
            "its cluster prod is down: run ksproxy reconnect prod"
        );
    }

    #[test]
    fn a_reason_is_put_on_one_line() {
        assert_eq!(one_line("  a \r\n \n b  c\n"), "a; b  c");
        assert_eq!(one_line(&"x".repeat(400)), ksp_base::text::clip(&"x".repeat(400), 300));
    }
}
