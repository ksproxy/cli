//! The routes through a cluster (src/kinds/kubernetes/routes.js): a port forward through a cluster, and a target that
//! uses one, reach its service over a pod stream, through the second kubectl proxy of that cluster. `ClusterForwards`
//! keeps that proxy, one per cluster, and `RouteMasters` puts it and the ssh connections behind one set of calls.

use crate::forward::{FORWARD_START_MS, ForwardHandle, ForwardOptions, Forwards, Keys, Place, TunnelPassword};
use ksp_base::checks::CLUSTER_HOST;
use ksp_base::password_login::{Found, NotFound};
use ksp_base::traits::{Askpass, Boxed, RouteStream, SecretFiles, Stop, stopped};
use ksp_base::{Env, Object, allowlist, js, login_texts, paths};
use serde_json::Value;
use std::future::Future;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use tokio::sync::watch;

/// How long one health answer of a proxy serves every target and port through its cluster.
pub const ASK_REUSE_MS: u64 = 2000;
const CLOSED: &str = "the forwards are closed";

fn is_cluster(host: &str) -> bool {
    host.starts_with(CLUSTER_HOST)
}

fn name_of(host: &str) -> &str {
    host.strip_prefix(CLUSTER_HOST).unwrap_or(host)
}

fn text_of<'a>(object: &'a Object, key: &str) -> &'a str {
    object.get(key).and_then(Value::as_str).unwrap_or_default()
}

pub fn not_open(name: &str) -> String {
    format!("its cluster {name} is not open")
}

pub fn cluster_down(name: &str) -> String {
    format!("its cluster {name} is down: run ksproxy reconnect {name}")
}

/// The DOWN text of a line whose route goes through a cluster that is open for the port forwards only: no target of
/// the start is that cluster, so the reconnect is that of the line itself.
pub fn own_cluster_down(named: &str) -> String {
    format!("its cluster does not answer: if it stays down, run ksproxy reconnect {named} or ksproxy start again")
}

/// The cluster of a name: the kubernetes target of that name, or the new cluster of the port forwards.
#[derive(Clone)]
pub struct Cluster {
    pub target: Object,
    /// The cluster can take the proxy.
    pub open: bool,
    /// Open for the port forwards only.
    pub own: bool,
    /// What keeps it from opening.
    pub problem: Option<String>,
}

/// Where the values of a tunnel with a saved password, or of a key from a source, come from: the begin of a run, or a
/// reconnect.
pub trait Access: Send + Sync {
    fn lookup<'a>(&'a self, name: &'a str, label: &'a str) -> Boxed<'a, Result<Found, NotFound>>;
    /// The way out of a value that the server may have refused.
    fn say(&self, line: &str, label: &str);
}

/// What a run has for the routes with a saved password or a key from a source.
pub trait Passwords: Access {
    fn askpass(&self) -> Option<Arc<dyn Askpass>>;
    /// Keeps a typed value once the proxy opened without a problem (start only).
    fn remember<'a>(&'a self, names: &'a [String]) -> Boxed<'a, ()>;
    fn private_files(&self) -> Option<Arc<dyn SecretFiles>>;
}

/// What a reconnect opens with.
#[derive(Clone)]
pub struct Again {
    pub access: Arc<dyn Access>,
}

/// The result of an open: `{ ok, version? }` or `{ ok: false, error }`.
pub type Proxy = Result<Option<String>, String>;

pub type ClusterOf = Arc<dyn Fn(&str, bool) -> Cluster + Send + Sync>;
/// The places of the routes through a cluster, as the routes themselves.
pub type PlacesOf = Arc<dyn Fn(&str) -> Vec<Object> + Send + Sync>;

/// What `clusterForwards` is made with.
pub struct Setup {
    pub env: Env,
    pub session_dir: String,
    pub cluster: ClusterOf,
    pub places: PlacesOf,
    pub forwards: Arc<dyn Forwards>,
    /// For `ksproxy doctor`: every proxy opens the ssh tunnel of its cluster itself.
    pub own_tunnel: bool,
    /// The clock of the reuse of a health answer, in ms.
    pub now: Arc<dyn Fn() -> u64 + Send + Sync>,
    /// The stop of the run.
    pub stop: Option<Stop>,
    pub start_ms: u64,
    pub passwords: Option<Arc<dyn Passwords>>,
}

impl Setup {
    pub fn new(
        env: Env,
        session_dir: &str,
        cluster: ClusterOf,
        places: PlacesOf,
        forwards: Arc<dyn Forwards>,
    ) -> Setup {
        let started = std::time::Instant::now();
        Setup {
            env,
            session_dir: session_dir.to_owned(),
            cluster,
            places,
            forwards,
            own_tunnel: false,
            now: Arc::new(move || u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX)),
            stop: None,
            start_ms: FORWARD_START_MS,
            passwords: None,
        }
    }
}

/// An answer that is still waited for, or there.
type Shared<T> = watch::Receiver<Option<T>>;

/// What a start gave, with the problems of the namespaces as they were then: a later start may have others.
type Done = (Proxy, Vec<(String, String)>);

fn over(proxy: Proxy) -> Done {
    (proxy, Vec::new())
}

struct Asked {
    round: u64,
    at: u64,
    answer: Shared<bool>,
}

#[derive(Default)]
struct Entry {
    opening: Option<Shared<Done>>,
    busy: bool,
    handle: Option<Arc<ForwardHandle>>,
    ok: bool,
    round: u64,
    last: Option<Asked>,
    problems: Vec<(String, String)>,
}

struct Inner {
    setup: Setup,
    /// In the order of the first open.
    proxies: Mutex<Vec<(String, Entry)>>,
    /// True once `close_all` was called: it opens nothing more.
    shut: watch::Sender<bool>,
}

impl Inner {
    fn proxies(&self) -> MutexGuard<'_, Vec<(String, Entry)>> {
        self.proxies.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn is_shut(&self) -> bool {
        *self.shut.borrow()
    }

    /// Works on the entry of `name`, made when there is none.
    fn entry<T>(&self, name: &str, work: impl FnOnce(&mut Entry) -> T) -> T {
        let mut proxies = self.proxies();
        let at = proxies.iter().position(|(n, _)| n == name).unwrap_or_else(|| {
            proxies.push((name.to_owned(), Entry::default()));
            proxies.len() - 1
        });
        match proxies.get_mut(at) {
            Some((_, entry)) => work(entry),
            None => work(&mut Entry::default()),
        }
    }

    /// Works on the entry of `name` when there is one.
    fn known<T>(&self, name: &str, work: impl FnOnce(&mut Entry) -> T) -> Option<T> {
        let mut proxies = self.proxies();
        proxies
            .iter_mut()
            .find(|(n, _)| n == name)
            .map(|(_, entry)| work(entry))
    }
}

/// Waits for the value that a task of its own sends; `gone` when it ended without one.
async fn shared<T: Clone>(mut of: Shared<T>, gone: T) -> T {
    match of.wait_for(Option::is_some).await {
        Ok(value) => value.clone().unwrap_or(gone),
        Err(_) => gone,
    }
}

fn done<T>(value: T) -> Shared<T> {
    watch::channel(Some(value)).1
}

/// The stops of a run, of `close_all` and of a reconnect.
#[derive(Clone)]
struct Stops(Vec<Stop>);

impl Stops {
    fn aborted(&self) -> bool {
        self.0.iter().any(|stop| *stop.borrow())
    }

    /// One stop that is true once one of them is. Its task ends when nothing watches it any more.
    fn one(&self) -> Stop {
        let (send, receive) = watch::channel(self.aborted());
        if !*receive.borrow() {
            let stops = self.0.clone();
            tokio::spawn(async move {
                let at = |i: usize| {
                    let stop = stops.get(i).cloned();
                    async move {
                        match stop {
                            Some(stop) => stopped(stop).await,
                            None => std::future::pending().await,
                        }
                    }
                };
                tokio::select! {
                    () = at(0) => { send.send_replace(true); }
                    () = at(1) => { send.send_replace(true); }
                    () = at(2) => { send.send_replace(true); }
                    () = send.closed() => {}
                }
            });
        }
        receive
    }
}

/// The proxies of the forwards of one start (or one doctor run, or one `ksproxy portforward`), one per cluster.
///
/// A start or a close runs in a task of its own, so a caller that stops waiting leaves nothing half done. When the last
/// clone is dropped without `close_all`, the handles are dropped with their processes.
#[derive(Clone)]
pub struct ClusterForwards(Arc<Inner>);

impl ClusterForwards {
    pub fn new(setup: Setup) -> ClusterForwards {
        ClusterForwards(Arc::new(Inner {
            setup,
            proxies: Mutex::default(),
            shut: watch::channel(false).0,
        }))
    }

    fn cluster(&self, name: &str, again: bool) -> Cluster {
        (self.0.setup.cluster)(name, again)
    }

    fn places(&self, name: &str) -> Vec<Object> {
        (self.0.setup.places)(name)
    }

    /// The cluster of `name` when it can take a proxy now, or why not.
    fn reach(&self, name: &str) -> Result<Cluster, Proxy> {
        if self.0.is_shut() {
            return Err(Err(CLOSED.into()));
        }
        let found = self.cluster(name, false);
        if let Some(problem) = &found.problem {
            return Err(Err(format!("the forwards of {name}: {problem}")));
        }
        if !found.open {
            return Err(Err(not_open(name)));
        }
        Ok(found)
    }

    fn stops(&self, signal: Option<Stop>) -> Stops {
        let mut stops = vec![self.0.shut.subscribe()];
        stops.extend(self.0.setup.stop.clone());
        stops.extend(signal);
        Stops(stops)
    }

    /// The namespaces of the routes through `name` after the first, each asked once by the GET of its first place: each
    /// one that has a problem with its fixed reason. Once a stop came, no other namespace is asked.
    async fn ask_namespaces(&self, name: &str, handle: &Arc<ForwardHandle>, stops: &Stops) -> Vec<(String, String)> {
        let places: Vec<Place> = self.places(name).iter().map(Place::of).collect();
        let mut asked: Vec<&str> = places.first().map(|p| p.namespace.as_str()).into_iter().collect();
        let mut problems = Vec::new();
        for place in places.iter().skip(1) {
            if asked.contains(&place.namespace.as_str()) {
                continue;
            }
            asked.push(&place.namespace);
            let forwards = &self.0.setup.forwards;
            let problem = forwards.health(handle.clone(), place.clone(), Some(stops.one())).await;
            if stops.aborted() {
                break;
            }
            if let Some(problem) = problem {
                problems.push((place.namespace.clone(), problem));
            }
        }
        problems
    }

    /// The login with a saved password of the ssh tunnel that the proxy of `name` opens itself.
    fn password_of(&self, name: &str, found: &Cluster, access: Option<&Arc<dyn Access>>) -> Option<TunnelPassword> {
        let own = self.0.setup.own_tunnel || found.own;
        let has = found
            .target
            .get("tunnel")
            .is_some_and(|tunnel| tunnel.get("passwordEnv").is_some());
        let access = access.filter(|_| own && has)?.clone();
        let askpass = self.0.setup.passwords.as_ref()?.askpass()?;
        Some(TunnelPassword {
            askpass,
            name: format!("the tunnel of {name}"),
            access,
        })
    }

    /// What the proxy of `name` needs for a kubeconfig or a key from a source; None for a run without private files.
    fn keys_of(&self, name: &str, access: Option<&Arc<dyn Access>>) -> Option<Keys> {
        let files = self.0.setup.passwords.as_ref()?.private_files()?;
        Some(Keys {
            files,
            access: access.cloned(),
            name: format!("the tunnel of {name}"),
        })
    }

    /// The start of a proxy: it gets the stop of `close_all`, of the run and of a reconnect; once one is true, what it
    /// started is closed and nothing is kept.
    async fn opened(
        self,
        name: String,
        found: Cluster,
        signal: Option<Stop>,
        again: bool,
        given: Option<Again>,
    ) -> Proxy {
        let stops = self.stops(signal);
        let setup = &self.0.setup;
        let access: Option<Arc<dyn Access>> = if again {
            given.map(|given| given.access)
        } else {
            setup.passwords.clone().map(|p| p as Arc<dyn Access>)
        };
        let password = self.password_of(&name, &found, access.as_ref());
        let label = password.as_ref().map(|p| p.name.clone());
        let places: Vec<Place> = self.places(&name).iter().map(Place::of).collect();
        let options = ForwardOptions {
            session_dir: setup.session_dir.clone(),
            own_tunnel: setup.own_tunnel || found.own,
            version: found.own,
            start_ms: setup.start_ms,
            stop: stops.one(),
            again,
            keys: self.keys_of(&name, access.as_ref()),
            password,
        };
        let had_password = options.password.is_some();
        let r = setup.forwards.open(found.target.clone(), places, options).await;
        if let (Some(gave), Some(access), Some(label)) = (&r.gave_secret, &access, &label) {
            access.say(
                &login_texts::way_out_of(gave, r.from.as_deref().unwrap_or_default()),
                label,
            );
        }
        if had_password && !again && r.handle.is_some() && r.problem.is_none() && r.unused_secrets.is_empty() {
            let env = found.target.get("tunnel").and_then(|t| t.get("passwordEnv"));
            let env = env.and_then(Value::as_str).unwrap_or_default().to_owned();
            if let Some(passwords) = &setup.passwords {
                passwords.remember(&[env]).await;
            }
        }
        self.0.entry(&name, |proxy| proxy.round += 1);
        let Some(handle) = r.handle else {
            return Err(if stops.aborted() {
                CLOSED.into()
            } else {
                format!("the forwards of {name}: {}", r.error)
            });
        };
        if let Some(problem) = r.problem {
            setup.forwards.close(handle).await;
            return Err(format!("the forwards of {name}: {problem}"));
        }
        let problems = self.ask_namespaces(&name, &handle, &stops).await;
        if stops.aborted() {
            setup.forwards.close(handle).await;
            return Err(CLOSED.into());
        }
        self.0.entry(&name, |proxy| {
            proxy.handle = Some(handle);
            proxy.ok = true;
            proxy.problems = problems;
        });
        Ok(r.version)
    }

    /// The start of `name` that there is when `takes` accepts it, else one of `work` in a task of its own, whose
    /// result is kept for `name`. The look and the mark are one step: two callers on two threads start one proxy.
    fn begin<W>(&self, name: &str, takes: impl FnOnce(&Entry) -> bool, work: impl FnOnce() -> W) -> Shared<Done>
    where
        W: Future<Output = Proxy> + Send + 'static,
    {
        let (send, result) = watch::channel(None);
        let found = self.0.entry(name, |proxy| {
            // Looked at under this lock: `close_all` takes the names under it, after it shut.
            if self.0.is_shut() {
                return Err(done(over(Err(CLOSED.into()))));
            }
            if let Some(opening) = proxy.opening.clone().filter(|_| takes(proxy)) {
                return Err(opening);
            }
            proxy.busy = true;
            proxy.opening = Some(result.clone());
            Ok(work())
        });
        let work = match found {
            Ok(work) => work,
            Err(there) => return there,
        };
        let (inner, name) = (self.0.clone(), name.to_owned());
        tokio::spawn(async move {
            // In a task inside: a start that panics still ends, and the cluster can be opened again.
            let proxy = tokio::spawn(work)
                .await
                .unwrap_or_else(|_| Err(format!("the forwards of {name}: the start failed")));
            let problems = inner.entry(&name, |entry| {
                entry.busy = false;
                entry.problems.clone()
            });
            send.send_replace(Some((proxy, problems)));
        });
        result
    }

    /// The result of an open for `route`: the problem of the namespace of the route, when it had one at the last ask.
    fn for_route(
        opening: Shared<Done>,
        name: &str,
        route: Option<&Object>,
    ) -> impl Future<Output = Proxy> + Send + 'static {
        let name = name.to_owned();
        let namespace = route.map(|route| text_of(route, "namespace").to_owned());
        async move {
            let (result, problems) = shared(opening, over(Err(CLOSED.into()))).await;
            let Some(namespace) = namespace.filter(|_| result.is_ok()) else {
                return result;
            };
            match problems.into_iter().find(|(n, _)| *n == namespace) {
                Some((_, problem)) => Err(format!("the forwards of {name}: {problem}")),
                None => result,
            }
        }
    }

    /// Opens the proxy once, while the cluster is open; its result is given to every later call, until `open_again`.
    /// The start runs from this call on, also when the answer is not waited for.
    pub fn open(&self, name: &str, route: Option<&Object>) -> impl Future<Output = Proxy> + Send + 'static {
        let opening = self.reach(name).map(|found| {
            self.begin(
                name,
                |_| true,
                || self.clone().opened(name.to_owned(), found, None, false, None),
            )
        });
        let found = opening.map(|opening| Self::for_route(opening, name, route));
        async move {
            match found {
                Ok(result) => result.await,
                Err(refused) => refused,
            }
        }
    }

    /// Keeps a proxy that answers well, and asks its other namespaces again, else closes it and opens a new one; two
    /// calls at once share one.
    pub fn open_again(
        &self,
        name: &str,
        signal: Option<Stop>,
        route: Option<&Object>,
        again: Option<Again>,
    ) -> impl Future<Output = Proxy> + Send + 'static {
        let opening = self.reach(name).map(|found| {
            self.begin(
                name,
                |proxy| proxy.busy,
                || self.clone().again_work(name.to_owned(), found, signal, again),
            )
        });
        let found = opening.map(|opening| Self::for_route(opening, name, route));
        async move {
            match found {
                Ok(result) => result.await,
                Err(refused) => refused,
            }
        }
    }

    async fn again_work(self, name: String, found: Cluster, signal: Option<Stop>, again: Option<Again>) -> Proxy {
        let stops = self.stops(signal.clone());
        let handle = self.0.entry(&name, |proxy| proxy.handle.clone());
        if let Some(handle) = handle {
            let first = self.places(&name).first().map(Place::of);
            let problem = match first {
                Some(place) => {
                    let forwards = &self.0.setup.forwards;
                    forwards.health(handle.clone(), place, Some(stops.one())).await
                }
                None => Some(String::new()),
            };
            if problem.is_none() {
                let problems = self.ask_namespaces(&name, &handle, &stops).await;
                let shut = self.0.is_shut();
                self.0.entry(&name, |proxy| {
                    proxy.problems = problems;
                    proxy.ok = !shut;
                    proxy.round += 1;
                });
                return if shut { Err(CLOSED.into()) } else { Ok(None) };
            }
        }
        self.ended(&name).await;
        if self.0.is_shut() || signal.as_ref().is_some_and(|stop| *stop.borrow()) {
            return Err(CLOSED.into());
        }
        // The cluster is asked again first, so that the problem of a cluster for the port forwards only is found with
        // the ports that the other projects name now.
        if let Some(problem) = self.cluster(&name, true).problem {
            return Err(format!("the forwards of {name}: {problem}"));
        }
        self.clone().opened(name, found, signal, true, again).await
    }

    /// Ends the proxy of an entry, if it has one; its streams end with it.
    async fn ended(&self, name: &str) {
        let handle = self.0.entry(name, |proxy| {
            proxy.ok = false;
            proxy.round += 1;
            proxy.handle.take()
        });
        if let Some(handle) = handle {
            // In a task of its own: a close that panics costs this proxy only, and its caller goes on.
            let forwards = self.0.setup.forwards.clone();
            let _ = tokio::spawn(async move { forwards.close(handle).await }).await;
        }
    }

    /// Closes the proxy of a cluster that is reconnected, so that its streams end first; false when it had none. It goes
    /// on when its future is dropped.
    pub fn close_cluster(&self, name: &str) -> impl Future<Output = bool> + Send + 'static {
        let work = self.0.known(name, |proxy| proxy.opening.clone()).map(|opening| {
            let me = self.clone();
            let name = name.to_owned();
            tokio::spawn(async move {
                if let Some(opening) = opening {
                    shared(opening, over(Err(CLOSED.into()))).await.0.ok();
                }
                me.ended(&name).await;
                me.0.entry(&name, |proxy| {
                    proxy.opening = Some(done(over(Err(cluster_down(&name)))));
                });
            })
        });
        async move {
            match work {
                // A close that panicked has nothing more to tell.
                Some(work) => {
                    let _ = work.await;
                    true
                }
                None => false,
            }
        }
    }

    /// The answer of the proxy of `name`, with its round before the question; None when it has no proxy. The last
    /// question of the same round, asked less than `ASK_REUSE_MS` ago, gives its answer again.
    async fn asked(&self, name: &str) -> Option<(u64, bool)> {
        if self.0.is_shut() {
            return None;
        }
        let first = self.places(name).first().map(Place::of);
        let now = (self.0.setup.now)();
        let (round, answer) = self.0.known(name, |proxy| {
            let handle = proxy.handle.clone()?;
            let round = proxy.round;
            let fresh = proxy
                .last
                .as_ref()
                .filter(|last| last.round == round && now.saturating_sub(last.at) < ASK_REUSE_MS);
            let answer = match fresh {
                Some(last) => last.answer.clone(),
                None => {
                    let place = first?;
                    let (send, answer) = watch::channel(None);
                    let health = self.0.setup.forwards.health(handle, place, None);
                    tokio::spawn(async move {
                        send.send_replace(Some(health.await.is_none()));
                    });
                    proxy.last = Some(Asked {
                        round,
                        at: now,
                        answer: answer.clone(),
                    });
                    answer
                }
            };
            Some((round, answer))
        })??;
        Some((round, shared(answer, false).await))
    }

    /// Asks the proxy and keeps the answer: a connector gives no stream while it failed.
    pub fn check(&self, name: &str) -> impl Future<Output = bool> + Send + 'static {
        let me = self.clone();
        let name = name.to_owned();
        async move {
            let Some((round, ok)) = me.asked(&name).await else {
                return false;
            };
            let shut = me.0.is_shut();
            me.0.entry(&name, |proxy| {
                if proxy.round == round {
                    proxy.ok = ok && !shut;
                }
                proxy.ok
            })
        }
    }

    /// Only asks.
    pub fn answers(&self, name: &str) -> impl Future<Output = bool> + Send + 'static {
        let me = self.clone();
        let name = name.to_owned();
        async move { me.asked(&name).await.is_some_and(|(_, ok)| ok) }
    }

    /// Whether an open of the proxy of `name` may start the ssh of a tunnel that asks its own question.
    pub fn asks(&self, name: &str) -> bool {
        let found = self.cluster(name, false);
        (self.0.setup.own_tunnel || found.own) && found.target.get("tunnel").is_some_and(js::is_truthy)
    }

    /// The socket of the proxy of `name`; for a cluster that opens its ssh tunnel itself, that of the tunnel is checked
    /// first, as its limit is smaller.
    pub fn socket_for(&self, name: &str) -> Result<String, String> {
        if self.asks(name) {
            paths::socket_path("tun", name, &self.0.setup.env)?;
        }
        paths::socket_path("kfw", name, &self.0.setup.env)
    }

    /// Checks the address now, and gives what makes one stream to the service of the route.
    pub fn connector(&self, route: &Object, to: &str) -> Result<Connect, String> {
        if js::lower(to) != js::lower(text_of(route, "expect")) {
            return Err(format!(
                "its address is not the one of portforward {}",
                text_of(route, "forward")
            ));
        }
        let name = text_of(route, "kubernetes").to_owned();
        let place = Place::of(route);
        let inner = self.0.clone();
        Ok(Box::new(move || {
            let shut = inner.is_shut();
            let handle = inner.known(&name, |proxy| proxy.handle.clone().filter(|_| proxy.ok));
            match handle.flatten() {
                Some(handle) if !shut => Ok(inner.setup.forwards.stream(handle.socket(), &place)),
                _ => Err(cluster_down(&name)),
            }
        }))
    }

    /// The DOWN text of the line `named` whose route goes through the cluster `name`.
    pub fn gone_text(&self, name: &str, named: &str) -> String {
        if self.cluster(name, false).own {
            own_cluster_down(named)
        } else {
            cluster_down(name)
        }
    }

    /// Stops a start under way, closes every proxy and opens nothing more. It goes on when its future is dropped.
    pub fn close_all(&self) -> impl Future<Output = ()> + Send + 'static {
        self.0.shut.send_replace(true);
        let me = self.clone();
        let work = tokio::spawn(async move {
            let names: Vec<String> = me.0.proxies().iter().map(|(name, _)| name.clone()).collect();
            for name in names {
                if let Some(Some(opening)) = me.0.known(&name, |proxy| proxy.opening.clone()) {
                    shared(opening, over(Err(CLOSED.into()))).await.0.ok();
                }
                me.ended(&name).await;
            }
        });
        async move {
            // A close that panicked has nothing more to tell.
            let _ = work.await;
        }
    }
}

/// Gives one stream of a route, or why there is none.
pub type Connect = Box<dyn Fn() -> Result<Box<dyn RouteStream>, String> + Send + Sync>;

/// What an open of a route gave.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RouteOpen {
    /// Why it failed; None when it is open.
    pub error: Option<String>,
    /// The version of a cluster that is open for the port forwards only.
    pub version: Option<String>,
    pub gave_secret: Option<String>,
    pub unused_secrets: Vec<String>,
    pub from: Option<String>,
}

impl RouteOpen {
    pub fn failed(error: impl Into<String>) -> RouteOpen {
        RouteOpen {
            error: Some(error.into()),
            ..RouteOpen::default()
        }
    }

    pub fn is_ok(&self) -> bool {
        self.error.is_none()
    }

    fn of(proxy: Proxy) -> RouteOpen {
        match proxy {
            Ok(version) => RouteOpen {
                version,
                ..RouteOpen::default()
            },
            Err(error) => RouteOpen::failed(error),
        }
    }
}

/// The calls of the shared ssh connections that a route needs (`sharedMasters`), which the part ssh has and the program
/// puts behind this.
pub trait Masters: Send + Sync + 'static {
    fn socket_for(&self, host: &str) -> Result<String, String>;
    fn open(&self, route: &Object, label: Option<&str>) -> Boxed<'static, RouteOpen>;
    fn open_again(&self, route: &Object, stop: Option<Stop>, again: Option<Again>) -> Boxed<'static, RouteOpen>;
    fn check(&self, host: &str) -> Boxed<'static, bool>;
    fn answers(&self, host: &str) -> Boxed<'static, bool>;
    fn connector(&self, route: &Object, to: &str) -> Result<Connect, String>;
    fn close_all(&self) -> Boxed<'static, ()>;
}

/// The calls of the ssh connections for the routes of a start or a doctor run: those to the host of a cluster go to the
/// forwards, every other to the ssh connections. `runner` of the JavaScript is that of `masters()`.
pub struct RouteMasters<M: Masters> {
    masters: Arc<M>,
    clusters: ClusterForwards,
}

impl<M: Masters> RouteMasters<M> {
    pub fn new(masters: Arc<M>, clusters: ClusterForwards) -> Self {
        RouteMasters { masters, clusters }
    }

    pub fn masters(&self) -> &Arc<M> {
        &self.masters
    }

    pub fn socket_for(&self, host: &str) -> Result<String, String> {
        if is_cluster(host) {
            self.clusters.socket_for(name_of(host))
        } else {
            self.masters.socket_for(host)
        }
    }

    pub fn open(&self, route: &Object, label: Option<&str>) -> Boxed<'static, RouteOpen> {
        let host = text_of(route, "host");
        if is_cluster(host) {
            let opening = self.clusters.open(name_of(host), Some(route));
            Box::pin(async move { RouteOpen::of(opening.await) })
        } else {
            self.masters.open(route, label)
        }
    }

    pub fn open_again(&self, route: &Object, stop: Option<Stop>, again: Option<Again>) -> Boxed<'static, RouteOpen> {
        let host = text_of(route, "host");
        if is_cluster(host) {
            let opening = self.clusters.open_again(name_of(host), stop, Some(route), again);
            Box::pin(async move { RouteOpen::of(opening.await) })
        } else {
            self.masters.open_again(route, stop, again)
        }
    }

    pub fn check(&self, host: &str) -> Boxed<'static, bool> {
        if is_cluster(host) {
            Box::pin(self.clusters.check(name_of(host)))
        } else {
            self.masters.check(host)
        }
    }

    pub fn answers(&self, host: &str) -> Boxed<'static, bool> {
        if is_cluster(host) {
            Box::pin(self.clusters.answers(name_of(host)))
        } else {
            self.masters.answers(host)
        }
    }

    /// The DOWN text of the line `named` whose route goes to `host`, for a cluster; None for an ssh connection, whose
    /// text is the caller's.
    pub fn gone_text(&self, host: &str, named: &str) -> Option<String> {
        is_cluster(host).then(|| self.clusters.gone_text(name_of(host), named))
    }

    /// Whether the open of a route to `host` may start the ssh of a tunnel of a cluster that asks on the terminal.
    pub fn asks(&self, host: &str) -> bool {
        is_cluster(host) && self.clusters.asks(name_of(host))
    }

    pub fn connector(&self, route: &Object, to: &str) -> Result<Connect, String> {
        if is_cluster(text_of(route, "host")) {
            self.clusters.connector(route, to)
        } else {
            self.masters.connector(route, to)
        }
    }

    pub fn close_cluster(&self, name: &str) -> Boxed<'static, bool> {
        Box::pin(self.clusters.close_cluster(name))
    }

    /// Closes the proxies of the forwards alone, which start does before it closes its targets.
    pub fn close_forwards(&self) -> Boxed<'static, ()> {
        Box::pin(self.clusters.close_all())
    }

    pub fn close_all(&self) -> Boxed<'static, ()> {
        let forwards = self.clusters.close_all();
        let masters = self.masters.clone();
        Box::pin(async move {
            forwards.await;
            masters.close_all().await;
        })
    }
}

/// The result of a reconnect of a cluster once the proxy of its forwards was opened again: `said` as it was, or, when
/// that failed with `error`, a WARN with its reason; an earlier WARN text goes to `earlier`.
pub fn forwards_again(earlier: &mut Vec<String>, said: &str, error: Option<&str>) -> String {
    let Some(error) = error else {
        return said.to_owned();
    };
    if let Some(text) = said.strip_prefix("WARN ") {
        earlier.push(text.to_owned());
    }
    format!("WARN {error}")
}

/// The places of the routes through the cluster `name`.
pub fn places_through<'a>(routes: impl Iterator<Item = &'a Object>, name: &str) -> Vec<Object> {
    routes
        .filter(|route| route.get("kubernetes").and_then(Value::as_str) == Some(name))
        .cloned()
        .collect()
}

/// Whether the open of a route starts an ssh of its own that can ask a question: every route but one through a cluster.
pub fn route_asks(route: &Object) -> bool {
    !is_cluster(text_of(route, "host"))
}

/// `route_asks`, or a route through a cluster whose proxy opens its ssh tunnel itself (`RouteMasters::asks`).
pub fn open_may_ask(route: &Object, asks: Option<&dyn Fn(&str) -> bool>) -> bool {
    route_asks(route) || asks.is_some_and(|asks| asks(text_of(route, "host")))
}

fn resolved(path: &str) -> String {
    js::path::resolve(&[path]).unwrap_or_else(|_| path.to_owned())
}

/// Whether the rules of a target only read: texts that are no regex rules and start with a verb that reads.
fn reads(target: &Value) -> bool {
    target.get("allow").and_then(Value::as_array).is_some_and(|allow| {
        allow.iter().all(|rule| {
            rule.as_str().is_some_and(|rule| {
                let verb = js::split_space(js::trim(rule)).first().copied().unwrap_or_default();
                !allowlist::is_regex_rule(rule) && crate::READ_VERBS.contains(&verb)
            })
        })
    })
}

/// The warning of a target whose route goes through a cluster on which an agent may do more than read, or None.
/// `reach`: the kubernetes targets that an agent may use, every one of the file when None.
pub fn moved_warning(inventory: &Object, route: Option<&Object>, reach: Option<&[Value]>) -> Option<String> {
    let route = route?;
    let name = route.get("kubernetes")?.as_str()?;
    let all = inventory.get("kubernetes").and_then(Value::as_array)?;
    let cluster = all
        .iter()
        .find(|k| k.get("name").and_then(Value::as_str) == Some(name))?;
    let kubeconfig = |k: &Value| k.get("kubeconfig").and_then(Value::as_str).map(resolved);
    let file = kubeconfig(cluster)?;
    let mover = reach
        .unwrap_or(all)
        .iter()
        .find(|k| kubeconfig(k).as_ref() == Some(&file) && (!reads(k) || k.get("review").is_some_and(js::is_truthy)))?;
    Some(format!(
        "the rules of {} let an agent move the service of portforward {} to a pod of its own, which then gets the password",
        mover.get("name").map(js::to_text).unwrap_or_default(),
        text_of(route, "forward")
    ))
}
