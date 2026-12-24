//! The shared connections of one start, of one doctor run of a project or of `ksproxy portforward` (`sharedMasters` of
//! src/kinds/engines/tunnel.js): at most one per first server, for the tunnels of the targets.

use crate::fault::{Panicked, caught, caught_call};
use crate::master::{CloseTimes, GivenUp, OPEN_LIMIT, check_master, close_master, listed_pid, open_master_within};
use crate::stream::{Place, TunnelStream};
use crate::tunnel::{jumps_of, not_looked_up, run_args, stream_args};
use ksp_base::command::{Client, Output, run_client};
use ksp_base::login_texts::{key_alone_text, not_needed, way_out_of};
use ksp_base::password_login::{Found, LookUp, Next, NotFound, look_up_login};
use ksp_base::refs::is_secret_ref;
use ksp_base::traits::{Askpass, Boxed, MasterOpen, PasswordLogin, SecretFiles, Stop, fetch_private};
use ksp_base::{Env, Object, exec, js, paths, rules_id};
use ksp_secrets::terminal::spawn_within;
use serde_json::{Value, json};
use std::io;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use tokio::sync::watch;

/// The most sessions with jumps, and runs, over one shared connection.
pub const MAX_JUMP_CONNECTIONS: usize = 8;
/// The most of them for one target.
pub const MAX_TARGET_JUMP_CONNECTIONS: usize = 6;

const NOT_OPEN: &str = "the shared connection is not open";
const OPEN_FAILED: &str = "the open of the shared connection failed";

/// The route of a target to its service: the checked field `tunnel` (`checks::check_tunnel`), or a port forward.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TunnelRoute {
    /// The first server.
    pub host: String,
    pub jumps: Vec<String>,
    /// A path, or the reference of a key from a source.
    pub identity_file: Option<String>,
    pub options: Vec<String>,
    pub password_env: Option<String>,
    /// The address of the port forward that the route is, and its name.
    pub expect: Option<String>,
    pub forward: Option<String>,
}

impl TunnelRoute {
    /// Reads the field; what the check gives always fits.
    pub fn of(route: &Object) -> Result<TunnelRoute, String> {
        let text = |key: &str| match route.get(key) {
            None => Ok(None),
            Some(Value::String(text)) => Ok(Some(text.clone())),
            Some(_) => Err(format!("tunnel.{key}: must be text")),
        };
        let options = route.get("options").map(|list| {
            let list = list.as_array()?.iter();
            list.map(|item| item.as_str().map(str::to_owned)).collect::<Option<_>>()
        });
        Ok(TunnelRoute {
            host: text("host")?
                .filter(|host| !host.is_empty())
                .ok_or("tunnel.host: must be text")?,
            jumps: jumps_of(route.get("jumps").unwrap_or(&Value::Null))?,
            identity_file: text("identityFile")?,
            options: match options {
                None => Vec::new(),
                Some(list) => list.ok_or("tunnel.options: must be a list of texts")?,
            },
            password_env: text("passwordEnv")?,
            expect: text("expect")?,
            forward: text("forward")?,
        })
    }
}

/// Where a value comes from: the begin of a run, or a reconnect (`{ lookup, say }`).
pub trait Access: Send + Sync {
    /// The value of a secret or of a reference; `label` is what a question names.
    fn lookup<'a>(&'a self, name: &'a str, label: &'a str) -> Boxed<'a, Result<Found, NotFound>>;
    /// A line for the owner: the way out of a value that the server may have refused, or that one was not needed.
    fn say(&self, line: &str, label: &str);
}

/// What the run has for the routes with a saved password or a key from a source. Without it such a route opens nothing.
pub trait Passwords: Access {
    /// The helper of the run.
    fn askpass(&self) -> Option<Arc<dyn Askpass>>;
    /// Keeps a typed value once its connection opened (start only).
    fn remember<'a>(&'a self, names: &'a [String]) -> Boxed<'a, ()>;
    fn stopped(&self) -> bool;
    /// The private files of the run, where a key from a source is written for its ssh.
    fn private_files(&self) -> Option<Arc<dyn SecretFiles>>;
}

/// What a reconnect opens with: `lookup` and `say` of its own, and the name of what is opened.
#[derive(Clone)]
pub struct Again {
    pub access: Arc<dyn Access>,
    pub name: Option<String>,
}

/// What an open gave.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Opening {
    /// Why it failed; None when the connection is open.
    pub error: Option<String>,
    /// The saved password that the server may have refused.
    pub gave_secret: Option<String>,
    /// The saved passwords that the login did not need.
    pub unused_secrets: Vec<String>,
    /// Where the value of the saved password came from.
    pub from: Option<String>,
}

impl Opening {
    pub fn is_ok(&self) -> bool {
        self.error.is_none()
    }

    fn failed(error: impl Into<String>) -> Self {
        Opening {
            error: Some(error.into()),
            ..Opening::default()
        }
    }

    fn closed() -> Self {
        Opening::failed("the shared connections are closed")
    }
}

/// An open that runs, or what it gave.
type Running = watch::Receiver<Option<Opening>>;

struct Entry {
    host: String,
    socket: String,
    /// The last open or open again, also once it ended.
    opening: Option<Running>,
    /// One of them runs.
    busy: bool,
    /// One more each time one of them sets `ok`, so that a check that began before does not change `ok` when it ends.
    round: u64,
    ok: bool,
    opened: bool,
    /// The streams with jumps and the runs over the connection: each is one session on the first server.
    sessions: Arc<AtomicUsize>,
    pid: Option<i32>,
}

#[derive(Default)]
struct Table {
    /// `close_all` was called.
    shut: bool,
    entries: Vec<Entry>,
}

impl Table {
    fn known(&self, host: &str) -> Option<usize> {
        self.entries.iter().position(|entry| entry.host == host)
    }

    fn is_open(&self, at: usize) -> bool {
        !self.shut && self.entries.get(at).is_some_and(|entry| entry.ok)
    }
}

struct Inner {
    env: Env,
    passwords: Option<Arc<dyn Passwords>>,
    table: Mutex<Table>,
}

/// The connections that nobody closed with `close_all` are closed when the last copy goes.
impl Drop for Inner {
    fn drop(&mut self) {
        let table = std::mem::take(&mut *self.table());
        for entry in table.entries.into_iter().filter(|entry| entry.opened) {
            let one = One {
                at: 0,
                host: entry.host,
                socket: entry.socket,
            };
            self.remove_key(&one);
            drop(GivenUp::closing(&one.socket, &one.host, entry.pid, &self.env));
        }
    }
}

/// How one open logs in.
struct How {
    stop: Option<Stop>,
    reconnect: bool,
    access: Option<Arc<dyn Access>>,
    label: String,
}

/// One shared connection, as an open works on it.
struct One {
    at: usize,
    host: String,
    socket: String,
}

impl One {
    /// The name that a key from a source is written under.
    fn key_target(&self) -> String {
        format!("tunnel {}", self.host)
    }
}

type Opened = Result<(Opening, Option<i32>), Opening>;

/// The shared connections; a copy is the same ones.
#[derive(Clone)]
pub struct SharedMasters(Arc<Inner>);

impl Inner {
    fn table(&self) -> MutexGuard<'_, Table> {
        self.table.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The entry of a host, made at its first use.
    fn entry(&self, table: &mut Table, host: &str) -> Result<usize, String> {
        if let Some(at) = table.known(host) {
            return Ok(at);
        }
        let hash = rules_id::sha256(host.as_bytes())?;
        let name: String = hash.iter().take(4).map(|byte| format!("{byte:02x}")).collect();
        let socket = paths::socket_path("tnl", &name, &self.env)?;
        if let Some(other) = table.entries.iter().find(|entry| entry.socket == socket) {
            return Err(format!(
                "the shared connections to {} and {host} would use the same socket; write one of them in another form",
                other.host
            ));
        }
        table.entries.push(Entry {
            host: host.into(),
            socket,
            opening: None,
            busy: false,
            round: 0,
            ok: false,
            opened: false,
            sessions: Arc::default(),
            pid: None,
        });
        Ok(table.entries.len() - 1)
    }

    fn is_shut(&self) -> bool {
        self.table().shut
    }

    fn private_files(&self) -> Option<Arc<dyn SecretFiles>> {
        self.passwords.as_ref()?.private_files()
    }

    fn remove_key(&self, one: &One) {
        // A panic there must not keep the connection itself, or the next ones, from their close.
        let _ = caught_call(|| {
            if let Some(files) = self.private_files() {
                files.remove_target(&one.key_target());
            }
        });
    }

    /// The path of the key: that of its private file for a key from a source, written from the value that is looked up,
    /// before each open and reconnect.
    async fn key_path(&self, one: &One, file: &str, how: &How) -> Result<String, String> {
        let files = self.private_files();
        let lookup = how.access.as_ref().map(|access| {
            move |reference: String| async move {
                let found = access.lookup(&reference, &how.label).await;
                found.map(|found| found.value).map_err(|missing| missing.error)
            }
        });
        let (target, stop) = (one.key_target(), how.stop.clone());
        fetch_private(files.as_deref(), &target, "tunnel.identityFile", file, lookup, stop).await
    }

    async fn open_with(
        &self,
        one: &One,
        route: &TunnelRoute,
        how: &How,
        batch: bool,
        login: Option<PasswordLogin<'_>>,
    ) -> Opened {
        let files = self.private_files();
        let hide = move |text: &str| files.as_ref().map_or_else(|| text.to_owned(), |files| files.hide(text));
        let open = MasterOpen {
            socket: &one.socket,
            host: &one.host,
            extra: &[],
            identity_file: route.identity_file.as_deref(),
            options: &route.options,
            stop: how.stop.clone(),
            batch,
            login,
            hide: Arc::new(hide),
        };
        match open_master_within(open, OPEN_LIMIT, &self.env).await {
            Ok(master) => {
                let opening = Opening {
                    unused_secrets: master.unused_secrets,
                    ..Opening::default()
                };
                Ok((opening, master.pid))
            }
            Err(failed) => Err(Opening {
                error: Some(failed.error),
                gave_secret: failed.gave_secret,
                ..Opening::default()
            }),
        }
    }

    /// The login of a route with a saved password: the value is looked up, then one login of the helper. Without the
    /// value a route with a key opens as one without the field, the key alone and `batch`, so that it cannot send a
    /// password; its failure says why.
    async fn saved_login(&self, one: &One, route: &TunnelRoute, name: &str, how: &How) -> Opened {
        let passwords = self.passwords.as_ref();
        let askpass = passwords.and_then(|passwords| passwords.askpass());
        let (Some(passwords), Some(access), Some(askpass)) = (passwords, &how.access, askpass) else {
            return Err(Opening::failed(not_looked_up(name)));
        };
        let way = json!({ "name": how.label, "host": one.host, "options": route.options, "passwordEnv": name });
        let way = way.as_object().cloned().unwrap_or_default();
        let with = LookUp {
            askpass: askpass.as_ref(),
            way: &way,
            reconnect: how.reconnect,
            has_key: route.identity_file.is_some(),
            stop: how.stop.as_ref(),
            stopped: &|| self.is_shut() || (!how.reconnect && passwords.stopped()),
        };
        let found = match look_up_login(with, access.lookup(name, &how.label)).await {
            Next::Fail(error) => return Err(Opening::failed(error)),
            Next::KeyAlone(missing) => {
                let opened = self.open_with(one, route, how, true, None).await;
                return opened.map_err(|opening| Opening {
                    error: opening.error.map(|error| key_alone_text(&error, &missing)),
                    ..opening
                });
            }
            Next::Value(found) => found,
        };
        let login = PasswordLogin {
            askpass: askpass.as_ref(),
            way: &way,
            value: &found.value,
            reconnect: how.reconnect,
        };
        let mut opened = self.open_with(one, route, how, false, Some(login)).await;
        let (Ok((opening, _)) | Err(opening)) = &mut opened;
        opening.from = Some(found.from.clone());
        if let Some(gave) = &opening.gave_secret {
            access.say(&way_out_of(gave, &found.from), &how.label);
        } else if !opening.unused_secrets.is_empty() {
            access.say(&format!("{}: {}", how.label, not_needed(name)), &how.label);
        } else if opening.is_ok() && !how.reconnect {
            passwords.remember(&[name.to_owned()]).await;
        }
        opened
    }

    async fn login(&self, one: &One, route: &TunnelRoute, how: &How) -> Opened {
        let mut route = route.clone();
        if let Some(file) = &route.identity_file {
            let path = self.key_path(one, file, how).await;
            if is_secret_ref(&file.as_str().into()) && self.is_shut() {
                return Err(Opening::closed());
            }
            route.identity_file = Some(path.map_err(Opening::failed)?);
        }
        match &route.password_env {
            Some(name) => self.saved_login(one, &route, name, how).await,
            None => self.open_with(one, &route, how, how.reconnect, None).await,
        }
    }

    async fn opened(&self, one: &One, route: &TunnelRoute, how: &How) -> Opening {
        let (opening, pid) = match self.login(one, route, how).await {
            Ok(opened) => opened,
            Err(opening) => {
                self.remove_key(one);
                (opening, None)
            }
        };
        let mut table = self.table();
        if let Some(entry) = table.entries.get_mut(one.at) {
            entry.ok = opening.is_ok();
            entry.opened = opening.is_ok();
            entry.pid = pid;
            entry.round += 1;
        }
        opening
    }

    /// The open of a reconnect: a connection that opened and answers is kept, and is open again; else the one that
    /// opened is closed by its pid, and a new one is opened, unless a close or the stop came meanwhile.
    async fn reopened(&self, one: &One, route: &TunnelRoute, how: &How) -> Opening {
        let was_opened = self.table().entries.get(one.at).is_some_and(|entry| entry.opened);
        if was_opened {
            let answers = check_master(&one.socket, &one.host, &self.env).await;
            let pid = {
                let mut table = self.table();
                let shut = table.shut;
                let Some(entry) = table.entries.get_mut(one.at).filter(|_| !shut) else {
                    return Opening::closed();
                };
                entry.ok = answers;
                if answers {
                    entry.round += 1;
                    return Opening::default();
                }
                entry.opened = false;
                entry.pid.take()
            };
            close_master(&one.socket, &one.host, pid, &self.env, CloseTimes::default()).await;
        }
        if self.is_shut() || how.stop.as_ref().is_some_and(|stop| *stop.borrow()) {
            return Opening::closed();
        }
        self.opened(one, route, how).await
    }

    /// The end of an open that panicked: whatever it made goes, so that the next one begins anew.
    async fn broken(&self, one: &One) -> Opening {
        self.remove_key(one);
        // The pid went with the panic; an ssh that does not hear `-O exit` is ended by the one in the list.
        let pid = listed_pid(&one.socket);
        close_master(&one.socket, &one.host, pid, &self.env, CloseTimes::default()).await;
        if let Some(entry) = self.table().entries.get_mut(one.at) {
            (entry.ok, entry.opened, entry.pid) = (false, false, None);
            entry.round += 1;
        }
        Opening::failed(OPEN_FAILED)
    }

    /// Waits for an open that runs, or gives what the last one gave.
    async fn wait(mut opening: Running) -> Opening {
        let ended = opening.wait_for(Option::is_some).await;
        // The sender goes without a word only with the runtime.
        let ended = ended.ok().and_then(|ended| ended.clone());
        ended.unwrap_or_else(Opening::closed)
    }

    /// Runs an open as the one of the entry, whoever waits for it.
    fn begin(self: &Arc<Self>, table: &mut Table, at: usize, route: &TunnelRoute, how: How, again: bool) -> Running {
        let (done, opening) = watch::channel(None);
        if let Some(entry) = table.entries.get_mut(at) {
            entry.busy = true;
            entry.opening = Some(opening.clone());
            let one = One {
                at,
                host: entry.host.clone(),
                socket: entry.socket.clone(),
            };
            let (inner, route) = (self.clone(), route.clone());
            // Within the scope of a reconnect: the open looks up its password and its key.
            spawn_within(async move {
                let work = async {
                    if again {
                        inner.reopened(&one, &route, &how).await
                    } else {
                        inner.opened(&one, &route, &how).await
                    }
                };
                let opening = match caught(work).await {
                    Ok(opening) => opening,
                    Err(Panicked) => inner.broken(&one).await,
                };
                if let Some(entry) = inner.table().entries.get_mut(at) {
                    entry.busy = false;
                }
                done.send_replace(Some(opening));
            });
        }
        opening
    }
}

impl SharedMasters {
    pub fn new(env: Env, passwords: Option<Arc<dyn Passwords>>) -> Self {
        SharedMasters(Arc::new(Inner {
            env,
            passwords,
            table: Mutex::default(),
        }))
    }

    /// The path of the socket, before anything opens; an error when it is too long for ssh.
    pub fn socket_for(&self, host: &str) -> Result<String, String> {
        let mut table = self.0.table();
        let at = self.0.entry(&mut table, host)?;
        Ok(table
            .entries
            .get(at)
            .map(|entry| entry.socket.clone())
            .unwrap_or_default())
    }

    /// Opens the connection to the first server of the route once: every later call gives the same result. It begins
    /// with the call, and goes on when the caller waits no more. The inventory gives every route to one server the same
    /// key, options and password, so those of the first call are those of all. `label` is what the questions and lines
    /// name. While an `open_again` runs, and after it, its result is given.
    pub fn open(&self, route: &TunnelRoute, label: Option<&str>) -> Boxed<'static, Opening> {
        self.start(route, |table, at| {
            let known = table.entries.get(at).and_then(|entry| entry.opening.clone());
            known.unwrap_or_else(|| {
                let named = route.forward.as_ref().map(|forward| format!("portforward {forward}"));
                let label = label.map(str::to_owned).or(named);
                let how = How {
                    stop: None,
                    reconnect: false,
                    access: self.0.passwords.clone().map(|passwords| passwords as Arc<dyn Access>),
                    label: label.unwrap_or_else(|| "a tunnel".into()),
                };
                self.0.begin(table, at, route, how, false)
            })
        })
    }

    /// The open of a reconnect, asked by the owner. An open that runs is shared. A connection that still answers is
    /// kept; else the one that opened is closed by its pid, and one is opened that cannot ask a question. `stop` ends
    /// its ssh at once. A route with a saved password needs `again`; a failure is kept until a later call works.
    pub fn open_again(&self, route: &TunnelRoute, stop: Option<Stop>, again: Option<Again>) -> Boxed<'static, Opening> {
        self.start(route, |table, at| {
            let running = table.entries.get(at).filter(|entry| entry.busy);
            running.and_then(|entry| entry.opening.clone()).unwrap_or_else(|| {
                let (access, name) = again.map_or((None, None), |again| (Some(again.access), again.name));
                let how = How {
                    stop,
                    reconnect: true,
                    access,
                    label: name.unwrap_or_else(|| "a tunnel".into()),
                };
                self.0.begin(table, at, route, how, true)
            })
        })
    }

    /// The open that `begin` gives for the entry of the route, or the failure without one.
    fn start(&self, route: &TunnelRoute, begin: impl FnOnce(&mut Table, usize) -> Running) -> Boxed<'static, Opening> {
        let mut table = self.0.table();
        let opening = if table.shut {
            Err(Opening::closed())
        } else {
            let at = self.0.entry(&mut table, &route.host).map_err(Opening::failed);
            at.map(|at| begin(&mut table, at))
        };
        Box::pin(async move {
            match opening {
                Ok(opening) => Inner::wait(opening).await,
                Err(failed) => failed,
            }
        })
    }

    /// The streams of one target to the service at `to`. The words are checked now. The address is never in an error:
    /// it may come from a secret.
    pub fn connector(&self, route: &TunnelRoute, to: &str) -> Result<Connector, String> {
        let mut table = self.0.table();
        let at = self.0.entry(&mut table, &route.host)?;
        let entry = table.entries.get(at).ok_or(NOT_OPEN)?;
        let args = stream_args(&entry.socket, &route.jumps, to)?;
        if route
            .expect
            .as_ref()
            .is_some_and(|expect| js::lower(expect) != js::lower(to))
        {
            let forward = route.forward.as_deref().unwrap_or("undefined");
            return Err(format!("its address is not the one of portforward {forward}"));
        }
        Ok(Connector {
            inner: self.0.clone(),
            at,
            args,
            jumped: !route.jumps.is_empty(),
            sessions: entry.sessions.clone(),
            mine: Arc::default(),
        })
    }

    /// The runs of one target on the last server of the route.
    pub fn runner(&self, route: &TunnelRoute) -> Result<Runner, String> {
        let mut table = self.0.table();
        let at = self.0.entry(&mut table, &route.host)?;
        let entry = table.entries.get(at).ok_or(NOT_OPEN)?;
        Ok(Runner {
            inner: self.0.clone(),
            at,
            socket: entry.socket.clone(),
            jumps: route.jumps.clone(),
            sessions: entry.sessions.clone(),
            mine: Arc::default(),
        })
    }

    /// Whether the connection still answers; false for one that never opened or that is closed. The answer is kept: no
    /// stream is given while the last check failed. It never opens anything.
    pub async fn check(&self, host: &str) -> bool {
        let Some((at, socket, round)) = self.checkable(host) else {
            return false;
        };
        let answers = check_master(&socket, host, &self.0.env).await;
        let mut table = self.0.table();
        let shut = table.shut;
        table.entries.get_mut(at).is_some_and(|entry| {
            if entry.round == round {
                entry.ok = answers && !shut;
            }
            entry.ok
        })
    }

    /// The same check, but its answer is not kept, so that one that is too slow on a busy machine never closes the
    /// connection for the targets after it.
    pub async fn answers(&self, host: &str) -> bool {
        match self.checkable(host) {
            Some((_, socket, _)) => check_master(&socket, host, &self.0.env).await,
            None => false,
        }
    }

    fn checkable(&self, host: &str) -> Option<(usize, String, u64)> {
        let table = self.0.table();
        let at = table.known(host).filter(|_| !table.shut)?;
        let entry = table.entries.get(at).filter(|entry| entry.opened)?;
        Some((at, entry.socket.clone(), entry.round))
    }

    /// From the call on no connection is open and none is opened. Then closes every connection that was opened or
    /// tried, one at a time, each after its open has ended.
    pub fn close_all(&self) -> impl Future<Output = ()> + Send + use<> {
        let inner = self.0.clone();
        {
            let mut table = inner.table();
            table.shut = true;
            for entry in &mut table.entries {
                entry.ok = false;
            }
        }
        async move {
            let mut at = 0;
            while let Some((one, opening)) = inner.nth(at) {
                at += 1;
                let Some(opening) = opening else {
                    continue;
                };
                Inner::wait(opening).await;
                let pid = inner.table().entries.get_mut(one.at).and_then(|entry| {
                    (entry.ok, entry.opened) = (false, false);
                    entry.pid
                });
                close_master(&one.socket, &one.host, pid, &inner.env, CloseTimes::default()).await;
                inner.remove_key(&one);
            }
        }
    }
}

impl Inner {
    fn nth(&self, at: usize) -> Option<(One, Option<Running>)> {
        let table = self.table();
        let entry = table.entries.get(at)?;
        let one = One {
            at,
            host: entry.host.clone(),
            socket: entry.socket.clone(),
        };
        Some((one, entry.opening.clone()))
    }
}

/// Gives the streams of one target.
pub struct Connector {
    inner: Arc<Inner>,
    at: usize,
    args: Vec<String>,
    jumped: bool,
    sessions: Arc<AtomicUsize>,
    mine: Arc<AtomicUsize>,
}

impl Connector {
    /// One stream over the shared connection, or why there is none. A stream with jumps counts until it is closed.
    pub fn connect(&self) -> Result<TunnelStream, String> {
        // Held to the end, so that no stream starts once `close_all` was called.
        let table = self.inner.table();
        if !table.is_open(self.at) {
            return Err(NOT_OPEN.into());
        }
        if !self.jumped {
            return Ok(TunnelStream::open(&self.args, &self.inner.env));
        }
        if self.mine.load(Ordering::SeqCst) >= MAX_TARGET_JUMP_CONNECTIONS {
            return Err(format!(
                "at most {MAX_TARGET_JUMP_CONNECTIONS} connections with jumps may be open at once for one target"
            ));
        }
        if self.sessions.load(Ordering::SeqCst) >= MAX_JUMP_CONNECTIONS {
            return Err(format!(
                "at most {MAX_JUMP_CONNECTIONS} connections with jumps may be open at once over one shared connection"
            ));
        }
        let place = Place::take(&[&self.sessions, &self.mine]);
        Ok(TunnelStream::with_place(&self.args, &self.inner.env, Some(place)))
    }
}

/// The standard error of a run whose ssh failed: the text of an ssh on the route can name a server of it, so it never
/// reaches the kind, whose answer goes to the agent.
pub const RUN_FAILED: &str = "the route to the server failed, or the program there ended with code 255";
const SSH_FAILED: i32 = 255;

/// What a run gave.
#[derive(Debug, PartialEq, Eq)]
pub struct RunEnd {
    /// For the kind.
    pub result: Output,
    /// Why the route failed, for the owner only.
    pub reason: Option<String>,
}

/// A run that ended with code 255, or that its time limit or its stop ended, has `RUN_FAILED` as its standard error: ssh
/// failed on the route, or was stopped after it may have named a server of it.
fn ran_over(mut result: Output) -> RunEnd {
    if result.exit_code != Some(SSH_FAILED) && !result.timed_out {
        return RunEnd { result, reason: None };
    }
    let wrote = std::mem::replace(&mut result.stderr, RUN_FAILED.into());
    let reason = (!result.timed_out).then(|| match js::trim(&wrote) {
        "" => format!("ssh exited with code {SSH_FAILED}"),
        text => text.to_owned(),
    });
    RunEnd { result, reason }
}

/// The limits and the input of one run.
pub struct RunOptions {
    /// For standard input; without it that is /dev/null.
    pub input: Option<Vec<u8>>,
    pub timeout: Duration,
    pub max_bytes: usize,
    pub stop: Option<Stop>,
    /// As `Client::kill_at_limit`.
    pub kill_at_limit: bool,
}

/// Runs the client of one target on the last server of its route.
pub struct Runner {
    inner: Arc<Inner>,
    at: usize,
    socket: String,
    jumps: Vec<String>,
    sessions: Arc<AtomicUsize>,
    mine: Arc<AtomicUsize>,
}

impl Runner {
    /// One run, or why it cannot start: nothing ran then. It counts from the call until it is over, with or without
    /// jumps, as each run is one session on the first server. It starts when it is awaited.
    pub fn run(
        &self,
        words: &[String],
        options: RunOptions,
    ) -> Result<impl Future<Output = io::Result<RunEnd>> + Send + use<>, String> {
        let args = run_args(&self.socket, &self.jumps, words)?;
        let table = self.inner.table();
        if !table.is_open(self.at) {
            return Err(NOT_OPEN.into());
        }
        if self.mine.load(Ordering::SeqCst) >= MAX_TARGET_JUMP_CONNECTIONS {
            return Err(format!(
                "at most {MAX_TARGET_JUMP_CONNECTIONS} runs may be open at once for one target"
            ));
        }
        if self.sessions.load(Ordering::SeqCst) >= MAX_JUMP_CONNECTIONS {
            return Err(format!(
                "at most {MAX_JUMP_CONNECTIONS} runs and connections with jumps may be open at once over one shared connection"
            ));
        }
        let place = Place::take(&[&self.sessions, &self.mine]);
        let inner = self.inner.clone();
        Ok(async move {
            let _place = place;
            let env = &inner.env;
            let client = Client {
                program: &paths::ssh_bin(env),
                fixed_args: &args,
                words: &[],
                env,
                child_env: &exec::minimal_env(env, &Env::new(), true),
                folder_paths: &[],
                home_in_work_folder: false,
                timeout: options.timeout,
                max_bytes: options.max_bytes,
                kill_at_limit: options.kill_at_limit,
                stop: options.stop,
                files: &[],
                input: options.input,
            };
            Ok(ran_over(run_client(client).await?))
        })
    }
}
