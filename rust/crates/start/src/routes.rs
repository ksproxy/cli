//! The routes of a run: the shared connections to the first servers and the proxies of the clusters, as `start`,
//! `doctor` and `portforward` make them (`sharedMasters`, `clusterForwards`, `routeMasters` and what src/start.js has
//! around them).

use std::sync::Arc;

use ksp_base::password_login::{Found, NotFound};
use ksp_base::traits::{Askpass, Boxed, Kinds, SecretFiles, Stop};
use ksp_base::{Env, Object};
use ksp_inventory::inventory::Inventory;
use ksp_kube::routes::{Again, Connect, Masters, RouteMasters, RouteOpen};
use ksp_secrets::secret_sources::SecretSources;
use ksp_ssh::shared::SharedMasters;

use crate::targets::Selection;

/// The routes, by `KIND:NAME`, in the order start opens them (`routesOf`).
pub type RouteList = Vec<(String, Object)>;

/// `ksp_ssh::shared::SharedMasters` behind `ksp_kube::routes::Masters`.
pub struct SshHosts(SharedMasters);

impl Masters for SshHosts {
    fn socket_for(&self, host: &str) -> Result<String, String> {
        todo!()
    }
    fn open(&self, route: &Object, label: Option<&str>) -> Boxed<'static, RouteOpen> {
        todo!()
    }
    fn open_again(&self, route: &Object, stop: Option<Stop>, again: Option<Again>) -> Boxed<'static, RouteOpen> {
        todo!()
    }
    fn check(&self, host: &str) -> Boxed<'static, bool> {
        todo!()
    }
    fn answers(&self, host: &str) -> Boxed<'static, bool> {
        todo!()
    }
    fn connector(&self, route: &Object, to: &str) -> Result<Connect, String> {
        todo!()
    }
    fn close_all(&self) -> Boxed<'static, ()> {
        todo!()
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

impl ksp_ssh::shared::Access for Logins {
    fn lookup<'a>(&'a self, name: &'a str, label: &'a str) -> Boxed<'a, Result<Found, NotFound>> {
        todo!()
    }
    fn say(&self, line: &str, label: &str) {
        todo!()
    }
}

impl ksp_ssh::shared::Passwords for Logins {
    fn askpass(&self) -> Option<Arc<dyn Askpass>> {
        todo!()
    }
    fn remember<'a>(&'a self, names: &'a [String]) -> Boxed<'a, ()> {
        todo!()
    }
    fn stopped(&self) -> bool {
        todo!()
    }
    fn private_files(&self) -> Option<Arc<dyn SecretFiles>> {
        todo!()
    }
}

impl ksp_kube::routes::Access for Logins {
    fn lookup<'a>(&'a self, name: &'a str, label: &'a str) -> Boxed<'a, Result<Found, NotFound>> {
        todo!()
    }
    fn say(&self, line: &str, label: &str) {
        todo!()
    }
}

impl ksp_kube::routes::Passwords for Logins {
    fn askpass(&self) -> Option<Arc<dyn Askpass>> {
        todo!()
    }
    fn remember<'a>(&'a self, names: &'a [String]) -> Boxed<'a, ()> {
        todo!()
    }
    fn private_files(&self) -> Option<Arc<dyn SecretFiles>> {
        todo!()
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
    todo!()
}

/// `routesOf`.
pub fn routes_of(kinds: &Kinds, inventory: &Inventory, selection: &Selection) -> RouteList {
    todo!()
}

/// `clustersOf`: the clusters that the routes go through, each once.
pub fn clusters_of(inventory: &Inventory, routes: &RouteList) -> Vec<Object> {
    todo!()
}

/// `checkRouteSockets`, before anything opens.
pub fn check_route_sockets(routes: &RouteList, masters: &Routes) -> Result<(), String> {
    todo!()
}

/// `openFirstServers`.
pub async fn open_first_servers(routes: &RouteList, masters: &Routes, stopped: &(dyn Fn() -> bool + Send + Sync)) {
    todo!()
}
