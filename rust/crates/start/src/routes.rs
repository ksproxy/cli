//! The routes of a run: the shared connections to the first servers and the proxies of the clusters, as `start`,
//! `doctor` and `portforward` make them (`sharedMasters`, `clusterForwards`, `routeMasters` and what src/start.js has
//! around them).

use std::sync::Arc;

use ksp_base::password_login::{Found, NotFound};
use ksp_base::traits::{Askpass, Boxed, Kinds, RouteStream, SecretFiles, Stop};
use ksp_base::{Env, Object};
use ksp_inventory::inventory::Inventory;
use ksp_kube::forward::{FORWARD_START_MS, KubeForwards};
use ksp_kube::routes::{
    Again, ClusterForwards, Connect, Masters, RouteMasters, RouteOpen, Setup, places_through, route_asks,
};
use ksp_secrets::secret_sources::SecretSources;
use ksp_ssh::master;
use ksp_ssh::shared::{self, SharedMasters, TunnelRoute};
use ksp_ssh::tunnel::not_looked_up;
use serde_json::Value;

use crate::targets::Selection;

// The key of the ports of the owner (`FORWARD_KEY` of src/portforward.js).
const FORWARD_KEY: &str = "portforward";

/// The routes, by `KIND:NAME`, in the order start opens them (`routesOf`).
pub type RouteList = Vec<(String, Object)>;

/// `ksp_ssh::shared::SharedMasters` behind `ksp_kube::routes::Masters`.
pub struct SshHosts(pub(crate) SharedMasters);

fn of_ssh(opening: shared::Opening) -> RouteOpen {
    RouteOpen {
        error: opening.error,
        version: None,
        gave_secret: opening.gave_secret,
        unused_secrets: opening.unused_secrets,
        from: opening.from,
    }
}

// The route as ssh takes it, or the failed open of one that is not whole.
fn ssh_open(
    route: &Object,
    open: impl FnOnce(&TunnelRoute) -> Boxed<'static, shared::Opening>,
) -> Boxed<'static, RouteOpen> {
    match TunnelRoute::of(route) {
        Ok(route) => {
            let opening = open(&route);
            Box::pin(async move { of_ssh(opening.await) })
        }
        Err(error) => Box::pin(async move { RouteOpen::failed(error) }),
    }
}

// The lookup and the way out of a reconnect, which a shared ssh connection takes in its own trait.
struct AgainOfCluster(Arc<dyn ksp_kube::routes::Access>);

impl shared::Access for AgainOfCluster {
    fn lookup<'a>(&'a self, name: &'a str, label: &'a str) -> Boxed<'a, Result<Found, NotFound>> {
        self.0.lookup(name, label)
    }

    fn say(&self, line: &str, label: &str) {
        self.0.say(line, label);
    }
}

impl Masters for SshHosts {
    fn socket_for(&self, host: &str) -> Result<String, String> {
        self.0.socket_for(host)
    }
    fn open(&self, route: &Object, label: Option<&str>) -> Boxed<'static, RouteOpen> {
        ssh_open(route, |route| self.0.open(route, label))
    }
    fn open_again(&self, route: &Object, stop: Option<Stop>, again: Option<Again>) -> Boxed<'static, RouteOpen> {
        let again = again.map(|again| shared::Again {
            access: Arc::new(AgainOfCluster(again.access)),
            name: again.name,
        });
        ssh_open(route, |route| self.0.open_again(route, stop, again))
    }
    fn check(&self, host: &str) -> Boxed<'static, bool> {
        let (masters, host) = (self.0.clone(), host.to_owned());
        Box::pin(async move { masters.check(&host).await })
    }
    fn answers(&self, host: &str) -> Boxed<'static, bool> {
        let (masters, host) = (self.0.clone(), host.to_owned());
        Box::pin(async move { masters.answers(&host).await })
    }
    fn connector(&self, route: &Object, to: &str) -> Result<Connect, String> {
        let connector = self.0.connector(&TunnelRoute::of(route)?, to)?;
        Ok(Box::new(move || {
            connector
                .connect()
                .map(|stream| Box::new(stream) as Box<dyn RouteStream>)
        }))
    }
    fn close_all(&self) -> Boxed<'static, ()> {
        Box::pin(self.0.close_all())
    }
}

/// `masters` of the JavaScript. **Who makes one awaits `close_all` on every way out, before the runtime ends:** a
/// dropped task closes nothing.
pub type Routes = RouteMasters<SshHosts>;

/// `say(line, label)`.
pub type SayLabelled = Arc<dyn Fn(&str, &str) + Send + Sync>;

/// `lookup(name, label)`. `doctor` wraps that of its sources, so that it hides each value in its later lines.
pub type LoginLookup = Arc<dyn Fn(&str, &str) -> Boxed<'static, Result<Found, NotFound>> + Send + Sync>;

/// What the login of a connection without a target of its own needs (`passwords`): it is `Access` and `Passwords` of
/// both ksp-ssh and ksp-kube.
pub struct Logins {
    /// The lookup of the run. None when `every_credential` gave an error: then no value is looked up, and no command
    /// and no keychain program runs.
    pub lookup: Option<LoginLookup>,
    /// What a value that logged in is remembered in; None: nothing is written to the store (`doctor`, `portforward`).
    pub remember: Option<Arc<SecretSources>>,
    pub private_files: Option<Arc<dyn SecretFiles>>,
    /// The helper of the saved passwords, once it is open.
    pub askpass: Arc<dyn Fn() -> Option<Arc<dyn Askpass>> + Send + Sync>,
    /// The way out of a refused value.
    pub say: SayLabelled,
    pub stopped: Arc<dyn Fn() -> bool + Send + Sync>,
}

impl Logins {
    fn looked_up<'a>(&'a self, name: &'a str, label: &'a str) -> Boxed<'a, Result<Found, NotFound>> {
        match &self.lookup {
            Some(lookup) => lookup(name, label),
            None => Box::pin(async move {
                Err(NotFound {
                    error: not_looked_up(name),
                    unasked: false,
                })
            }),
        }
    }

    fn keep<'a>(&'a self, names: &'a [String]) -> Boxed<'a, ()> {
        Box::pin(async move {
            if let Some(sources) = &self.remember {
                sources.remember(names).await;
            }
        })
    }
}

impl ksp_ssh::shared::Access for Logins {
    fn lookup<'a>(&'a self, name: &'a str, label: &'a str) -> Boxed<'a, Result<Found, NotFound>> {
        self.looked_up(name, label)
    }
    fn say(&self, line: &str, label: &str) {
        (self.say)(line, label);
    }
}

impl ksp_ssh::shared::Passwords for Logins {
    fn askpass(&self) -> Option<Arc<dyn Askpass>> {
        (self.askpass)()
    }
    fn remember<'a>(&'a self, names: &'a [String]) -> Boxed<'a, ()> {
        self.keep(names)
    }
    fn stopped(&self) -> bool {
        (self.stopped)()
    }
    fn private_files(&self) -> Option<Arc<dyn SecretFiles>> {
        self.private_files.clone()
    }
}

impl ksp_kube::routes::Access for Logins {
    fn lookup<'a>(&'a self, name: &'a str, label: &'a str) -> Boxed<'a, Result<Found, NotFound>> {
        self.looked_up(name, label)
    }
    fn say(&self, line: &str, label: &str) {
        (self.say)(line, label);
    }
}

impl ksp_kube::routes::Passwords for Logins {
    fn askpass(&self) -> Option<Arc<dyn Askpass>> {
        (self.askpass)()
    }
    fn remember<'a>(&'a self, names: &'a [String]) -> Boxed<'a, ()> {
        self.keep(names)
    }
    fn private_files(&self) -> Option<Arc<dyn SecretFiles>> {
        self.private_files.clone()
    }
}

/// What `route_masters` makes the routes from.
pub struct RoutesSetup {
    pub env: Env,
    pub session_dir: String,
    pub logins: Option<Arc<Logins>>,
    /// `placesThrough` reads them.
    pub routes: RouteList,
    /// `cluster(name, again)`.
    pub cluster: ksp_kube::routes::ClusterOf,
    pub stop: Option<Stop>,
    /// The proxy of a cluster opens its ssh tunnel itself (`doctor`).
    pub own_tunnel: bool,
    /// `limits.forwardStartMs`.
    pub start_ms: Option<u64>,
}

/// `routeMasters(sharedMasters(env, passwords), clusterForwards(...))`.
pub fn route_masters(setup: RoutesSetup) -> Routes {
    let RoutesSetup {
        env,
        session_dir,
        logins,
        routes,
        cluster,
        stop,
        own_tunnel,
        start_ms,
    } = setup;
    let passwords = logins.clone().map(|logins| logins as Arc<dyn shared::Passwords>);
    let masters = SshHosts(SharedMasters::new(env.clone(), passwords));
    let places = Arc::new(move |name: &str| places_through(routes.iter().map(|(_, route)| route), name));
    let forwards = Arc::new(KubeForwards::new(Arc::new(master::Masters), env.clone()));
    let mut clusters = Setup::new(env, &session_dir, cluster, places, forwards);
    clusters.own_tunnel = own_tunnel;
    clusters.stop = stop;
    clusters.start_ms = start_ms.unwrap_or(FORWARD_START_MS);
    clusters.passwords = logins.map(|logins| logins as Arc<dyn ksp_kube::routes::Passwords>);
    RouteMasters::new(Arc::new(masters), ClusterForwards::new(clusters))
}

/// `routesOf`.
pub fn routes_of(kinds: &Kinds, inventory: &Inventory, selection: &Selection) -> RouteList {
    let mut routes = RouteList::new();
    // `kinds` are those of ksproxy; the inventory adds its own.
    for kind in inventory.kinds(kinds).iter() {
        let key = kind.names().key;
        for (_, target) in selection.targets.iter().filter(|(of, _)| of.names().key == key) {
            let name = target.get("name").and_then(Value::as_str).unwrap_or_default();
            if let Some(route) = inventory.route(key, name) {
                routes.push((format!("{key}:{name}"), route.clone()));
            }
        }
    }
    // The ports of the owner last: their routes count for the sockets and, through a cluster, for its accept paths.
    let ports = selection.ports.iter();
    routes.extend(ports.map(|port| (format!("{FORWARD_KEY}:{}", port.name), port.route.clone())));
    routes
}

/// `clustersOf`: the clusters that the routes go through, each once.
pub fn clusters_of(inventory: &Inventory, routes: &RouteList) -> Vec<Object> {
    let mut names: Vec<&str> = Vec::new();
    for (_, route) in routes {
        if let Some(name) = route.get("kubernetes").and_then(Value::as_str)
            && !names.contains(&name)
        {
            names.push(name);
        }
    }
    let clusters = names.into_iter().filter_map(|name| inventory.forward_cluster(name));
    clusters.cloned().collect()
}

/// `checkRouteSockets`, before anything opens.
pub fn check_route_sockets(routes: &RouteList, masters: &Routes) -> Result<(), String> {
    for (_, route) in routes {
        masters.socket_for(host_of(route))?;
    }
    Ok(())
}

fn host_of(route: &Object) -> &str {
    route.get("host").and_then(Value::as_str).unwrap_or_default()
}

/// What the lines and the questions of the login of a first server name: the first route to it, by its key
/// `KIND:NAME`, as the tunnel of that target, or the port forward. Never the host.
pub fn first_server_label(key: &str) -> String {
    let name = key.split_once(':').map_or(key, |(_, name)| name);
    if key.starts_with(&format!("{FORWARD_KEY}:")) {
        format!("{FORWARD_KEY} {name}")
    } else {
        format!("the tunnel of {name}")
    }
}

/// What the OPENING line adds for a route: the port forward that it is, which names no host, else the first server and
/// the number of jumps when there are some.
pub fn route_text(route: &Object) -> String {
    if let Some(forward) = route.get("forward").and_then(Value::as_str) {
        return format!("through {FORWARD_KEY} {forward}");
    }
    let host = host_of(route);
    match route.get("jumps").and_then(Value::as_array).map_or(0, Vec::len) {
        0 => format!("through {host}"),
        1 => format!("through {host}, then 1 jump"),
        count => format!("through {host}, then {count} jumps"),
    }
}

/// `openFirstServers`: each distinct first server of the routes, one at a time in their order, with the label of its
/// first route; `stopped` is asked before each. A failure is kept by the connections.
pub async fn open_first_servers(routes: &RouteList, masters: &Routes, stopped: &(dyn Fn() -> bool + Send + Sync)) {
    let mut seen: Vec<&str> = Vec::new();
    for (key, route) in routes {
        if !route_asks(route) || seen.contains(&host_of(route)) {
            continue;
        }
        seen.push(host_of(route));
        if stopped() {
            return;
        }
        masters.open(route, Some(&first_server_label(key))).await;
    }
}
