//! The network listener of `ksproxy expose` (src/listen.js): MCP over HTTP, on loopback or private addresses of this
//! machine, behind the global token. Each request is checked in a fixed order before its body is read, then its one
//! message goes to the handler, with the environment of the project that its path names. Nothing here writes the token,
//! the Authorization header or a body to a log, a file, an event or an error.

mod address;
mod book;
mod claim;
mod http;
mod serve;
#[cfg(test)]
mod tests;

pub use address::{Address, Interface, allowed_hosts, own_interfaces, parse_listen};

use crate::unix::{system_text, until_ok};
use book::Book;
use claim::{Claim, live_pid};
use ksp_base::traits::{Boxed, Stop, stopped};
use ksp_base::{Env, Object, js, paths, session};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::Poll;
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::sync::watch;
use tokio::task::JoinSet;
use tokio::time::timeout;
use tokio_rustls::TlsAcceptor;

const CLIENT_MAX: usize = 64;
const UNKNOWN_CLIENT: &str = "unknown";
/// The programs of one address whose names are remembered.
const PROGRAMS_MAX: usize = 20;
// Where a request of the MCP version 2026-07-28, which has no `initialize`, names its client: this key of
// `params._meta`.
const META_CLIENT: &str = "io.modelcontextprotocol/clientInfo";

/// The limits of the listener.
#[derive(Debug, Clone)]
pub struct Limits {
    /// The open connections of all addresses, and of one.
    pub max_connections: usize,
    pub max_per_address: usize,
    /// The messages that are handled at the same time.
    pub max_calls: usize,
    /// How long a request may take to come whole, and how long a connection may wait for the next one.
    pub request: Duration,
    pub idle: Duration,
    pub max_body: usize,
    /// This many wrong tokens of one address in this time block it for that time.
    pub wrong_max: usize,
    pub wrong_window: Duration,
    pub block: Duration,
    /// How long a change waits until listen.json is written.
    pub listen_write: Duration,
    pub max_clients: usize,
    /// How long the close waits for running calls.
    pub close_wait: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            max_connections: 64,
            max_per_address: 16,
            max_calls: 16,
            request: Duration::from_secs(10),
            idle: Duration::from_secs(60),
            max_body: 262_144,
            wrong_max: 10,
            wrong_window: Duration::from_secs(60),
            block: Duration::from_secs(60),
            listen_write: Duration::from_secs(2),
            max_clients: 1000,
            close_wait: Duration::from_secs(5),
        }
    }
}

/// What the owner is told.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// The first message of an address.
    Connected {
        from: String,
        client: String,
        project: String,
    },
    /// Wrong tokens of an address, or of several (`2 other addresses`).
    Refused { from: String, count: u64 },
}

/// The texts of the certificate and the key files, PEM. No Debug: the key is a secret.
pub struct Tls {
    pub cert: Vec<u8>,
    pub key: Vec<u8>,
}

/// One message for the handler.
pub struct Handed {
    pub message: Value,
    /// The environment of the project that the path names.
    pub env: Arc<Env>,
    /// `{ from, client }`, for the log.
    pub origin: Object,
    /// The close of the listener: a call that runs a program here ends it.
    pub stop: Stop,
    /// What of the project a caller sees and calls.
    pub only: Option<Only>,
}

/// Which targets of a project are exposed, by the key of the kind and the name; `exposedOf` of src/expose.js.
pub type Only = Arc<dyn Fn(&str, &str) -> bool + Send + Sync>;

/// A project that the listener serves.
#[derive(Clone)]
pub struct Served {
    /// The environment that serves it.
    pub env: Arc<Env>,
    /// What of it is exposed; None for everything.
    pub only: Option<Only>,
}

/// What answers a message: `mcp::handle_message` of the part agent.
pub type Handle = Arc<dyn Fn(Handed) -> Boxed<'static, Option<Value>> + Send + Sync>;
/// Gets each event. An error, such as for a terminal that is gone, cuts the request that the event is of; one of the
/// report timer loses the events of that tick.
pub type OnEvent = Arc<dyn Fn(Event) -> Result<(), String> + Send + Sync>;

/// What the listener is started with.
pub struct ListenOptions {
    pub addresses: Vec<Address>,
    pub tls: Option<Tls>,
    /// The projects that it serves, None for the default.
    pub projects: HashMap<Option<String>, Served>,
    /// What listen.json says of what is exposed.
    pub counts: Option<Value>,
    /// The TLS key file as an absolute path, which no target may reach while the listener runs.
    pub key_file: Option<String>,
    /// The root environment, for the token and listen.json.
    pub env: Env,
    pub handle: Handle,
    pub on_event: OnEvent,
    /// The time in milliseconds since 1970.
    pub now: Arc<dyn Fn() -> i64 + Send + Sync>,
    pub limits: Limits,
}

// What every connection shares.
struct Shared {
    limits: Limits,
    book: Mutex<Book>,
    projects: HashMap<Option<String>, Served>,
    record: Record,
    hosts: HashSet<String>,
    tls: Option<TlsAcceptor>,
    env: Env,
    handle: Handle,
    on_event: OnEvent,
    now: Arc<dyn Fn() -> i64 + Send + Sync>,
    // One check of a token at a time.
    turn: Arc<tokio::sync::Mutex<()>>,
    // How many messages are handled now.
    running: watch::Sender<usize>,
    // How many answers of a handler are still to be written.
    answering: watch::Sender<usize>,
    // Something changed that listen.json shows.
    change: watch::Sender<()>,
    stop: watch::Sender<bool>,
    bound: Vec<String>,
}

impl Shared {
    fn book(&self) -> MutexGuard<'_, Book> {
        self.book.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn changed(&self) {
        self.change.send_replace(());
    }

    // Never while the book is locked: the owner may look at the clients. A panic of the owner's function is an error of
    // it: it must not end the task of the listener.
    fn tell(&self, events: impl IntoIterator<Item = Event>) -> Result<(), String> {
        events.into_iter().try_for_each(|event| {
            let told = catch_unwind(AssertUnwindSafe(|| (self.on_event)(event)));
            told.unwrap_or_else(|_| Err("the event failed inside".into()))
        })
    }

    fn text(&self) -> String {
        listen_text(&self.record, &self.bound, self.book().list())
    }
}

// The place of an open connection.
struct Seat {
    shared: Arc<Shared>,
    from: String,
}

impl Seat {
    fn take(shared: &Arc<Shared>, from: &str) -> Option<Seat> {
        let mut book = shared.book();
        let limits = &shared.limits;
        if book.open() >= limits.max_connections || book.open_of(from) >= limits.max_per_address {
            return None;
        }
        book.opened(from);
        drop(book);
        shared.changed();
        Some(Seat {
            shared: shared.clone(),
            from: from.into(),
        })
    }
}

impl Drop for Seat {
    fn drop(&mut self) {
        self.shared.book().closed(&self.from);
        self.shared.changed();
    }
}

// What listen.json says from the start to the end.
struct Record {
    started: Option<i64>,
    tls: bool,
    key_file: Option<String>,
    counts: Option<Value>,
}

fn listen_text(said: &Record, bound: &[String], clients: Vec<Value>) -> String {
    let mut record = json!({"version": 1, "pid": std::process::id()});
    if let Some(started) = said.started {
        record["processStartedAt"] = started.into();
    }
    record["addresses"] = bound.into();
    record["tls"] = said.tls.into();
    record["keyFile"] = said.key_file.clone().into();
    if let Some(counts) = &said.counts {
        record["counts"] = counts.clone();
    }
    record["clients"] = clients.into();
    js::stringify_pretty(&record) + "\n"
}

/// The file listen.json of a state folder.
pub fn listen_path(env: &Env) -> Result<String, String> {
    Ok(js::path::join(&[&paths::listen_dir(env)?, "listen.json"]))
}

/// The pid of the live listener of this state folder.
pub fn live_listener(env: &Env) -> Option<i32> {
    live_pid(&listen_path(env).ok()?)
}

/// The client name of an `initialize`: name and version of its `clientInfo`, printable ASCII, at most 64 characters.
pub fn client_name(info: Option<&Value>) -> String {
    let part = |key: &str| info?.as_object()?.get(key)?.as_str();
    let parts: Vec<&str> = ["name", "version"].into_iter().filter_map(part).collect();
    let printable = |c: &char| matches!(c, ' '..='~');
    let text: String = parts.join(" ").chars().filter(printable).take(CLIENT_MAX).collect();
    match js::trim(&text) {
        "" => UNKNOWN_CLIENT.into(),
        text => text.into(),
    }
}

// The client name that a message gives, unknown when it gives none: the `clientInfo` of an `initialize`, or the one in
// the `_meta` of any other request.
fn named_by(message: &Value) -> String {
    let params = message.get("params");
    let info = if message.get("method").and_then(Value::as_str) == Some("initialize") {
        params.and_then(|params| params.get("clientInfo"))
    } else {
        params
            .and_then(|params| params.get("_meta"))
            .and_then(|meta| meta.get(META_CLIENT))
    };
    client_name(info)
}

fn origin(from: &str, client: &str) -> Object {
    [("from", from), ("client", client)]
        .map(|(key, value)| (key.to_owned(), value.into()))
        .into_iter()
        .collect()
}

// The errors are those of Node's OpenSSL, and name no file and no part of the key.
pub(crate) fn tls_acceptor(tls: &Tls) -> Result<TlsAcceptor, String> {
    const NO_CERTIFICATE: &str = "error:0480006C:PEM routines::no start line";
    const BAD_CERTIFICATE: &str = "error:068000A8:asn1 encoding routines::wrong tag";
    const BAD_KEY: &str = "error:1E08010C:DECODER routines::unsupported";
    const MISMATCH: &str = "error:05800074:x509 certificate routines::key values mismatch";
    let chain: Result<Vec<_>, _> = CertificateDer::pem_slice_iter(&tls.cert).collect();
    let chain = chain.map_err(|_| BAD_CERTIFICATE)?;
    if chain.is_empty() {
        return Err(NO_CERTIFICATE.into());
    }
    let read = |certificate| rustls::server::ParsedCertificate::try_from(certificate).is_ok();
    if !chain.iter().all(read) {
        return Err(BAD_CERTIFICATE.into());
    }
    let key = PrivateKeyDer::from_pem_slice(&tls.key).map_err(|_| BAD_KEY)?;
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let mut config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|error| error.to_string())?
        .with_no_client_auth()
        .with_single_cert(chain, key)
        .map_err(|error| match error {
            rustls::Error::InconsistentKeys(_) => MISMATCH,
            _ => BAD_KEY,
        })?;
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(Arc::new(config).into())
}

fn listen_error(address: &Address, error: &io::Error) -> String {
    let number = error.raw_os_error().unwrap_or(libc::EINVAL);
    format!("listen {} {}:{}", system_text(number), address.host, address.port)
}

async fn listen_on(address: &Address) -> Result<(TcpListener, u16), String> {
    let failed = |error: io::Error| listen_error(address, &error);
    let Some(socket) = address.to_socket() else {
        return Err(failed(io::Error::from_raw_os_error(libc::EINVAL)));
    };
    let listener = TcpListener::bind(socket).await.map_err(failed)?;
    let port = listener.local_addr().map_err(failed)?.port();
    Ok((listener, port))
}

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    let done = tokio::task::spawn_blocking(work).await;
    done.unwrap_or_else(|_| Err("the listener failed inside".into()))
}

/// The listener that runs. Its drop ends it as `close` does, without waiting.
pub struct Listener {
    shared: Arc<Shared>,
    end: watch::Sender<bool>,
    ended: watch::Receiver<bool>,
}

impl Listener {
    /// Listens on every address. listen.json is claimed before anything listens; when that fails, nothing listens. Any
    /// failure after the claim gives it back before the error is there.
    pub async fn start(options: ListenOptions) -> Result<Listener, String> {
        let ListenOptions {
            addresses,
            tls,
            projects,
            counts,
            key_file,
            env,
            handle,
            on_event,
            now,
            limits,
        } = options;
        let (file, has_tls) = (listen_path(&env)?, tls.is_some());
        let claim = move || {
            let started = i32::try_from(std::process::id()).ok();
            let started = started.and_then(session::process_start_time);
            let record = Record {
                started,
                tls: has_tls,
                key_file,
                counts,
            };
            let claim = Claim::new(&file, &listen_text(&record, &[], Vec::new()))?;
            Ok((claim, record))
        };
        let (claim, record) = blocking(claim).await?;
        let tls = tls.map(|tls| tls_acceptor(&tls)).transpose()?;
        let (mut listeners, mut bound, mut hosts) = (Vec::new(), Vec::new(), HashSet::new());
        for address in &addresses {
            let (listener, port) = listen_on(address).await?;
            listeners.push(listener);
            bound.push(address.bound(port));
            hosts.extend(allowed_hosts(address, port));
        }
        let shared = Arc::new(Shared {
            book: Mutex::new(Book::new(&limits)),
            limits,
            projects,
            hosts,
            tls,
            env,
            handle,
            on_event,
            now,
            turn: Arc::default(),
            running: watch::Sender::new(0),
            answering: watch::Sender::new(0),
            change: watch::Sender::new(()),
            stop: watch::Sender::new(false),
            bound,
            record,
        });
        let claim = Arc::new(claim);
        write(&shared, &claim).await;
        let (end, end_said) = watch::channel(false);
        let (done, ended) = watch::channel(false);
        tokio::spawn(run(shared.clone(), listeners, claim, end_said, done));
        Ok(Listener { shared, end, ended })
    }

    /// HOST:PORT of each address, with the port that it listens on.
    pub fn bound(&self) -> &[String] {
        &self.shared.bound
    }

    /// The records of the clients, as listen.json shows them.
    pub fn clients(&self) -> Vec<Value> {
        self.shared.book().list()
    }

    /// Tells every running call that it ends, waits until none runs, at most `close_wait`, then cuts every connection
    /// and removes listen.json. Every caller waits for the same close.
    pub async fn close(&self) {
        self.end.send_replace(true);
        // It is gone when its task is.
        self.ended.clone().wait_for(|ended| *ended).await.ok();
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.end.send_replace(true);
    }
}

async fn write(shared: &Arc<Shared>, claim: &Arc<Claim>) {
    let (text, claim) = (shared.text(), claim.clone());
    let write = move || {
        claim.write(&text);
        Ok(())
    };
    blocking(write).await.ok();
}

// Writes listen.json a little after a change; the changes until then are written with it.
async fn keep_written(shared: &Arc<Shared>, claim: &Arc<Claim>) {
    let mut change = shared.change.subscribe();
    loop {
        // Its sender lives as long as this.
        change.changed().await.ok();
        tokio::time::sleep(shared.limits.listen_write).await;
        change.mark_unchanged();
        write(shared, claim).await;
    }
}

async fn report(shared: &Arc<Shared>) {
    let mut ticks = tokio::time::interval(shared.limits.wrong_window);
    ticks.tick().await;
    loop {
        ticks.tick().await;
        let events = shared.book().report();
        // The next tick reports what comes after.
        shared.tell(events).ok();
    }
}

// Takes connections and serves each on a task of its own, so that one that fails harms no other; one over a limit is
// closed unread.
async fn accept(shared: &Arc<Shared>, listeners: &[TcpListener], open: &mut JoinSet<()>) {
    loop {
        let next = until_ok(|context| {
            let mut ready = listeners.iter().map(|listener| listener.poll_accept(context));
            ready.find(Poll::is_ready).unwrap_or(Poll::Pending)
        });
        tokio::select! {
            biased;
            Some(_) = open.join_next() => {}
            (stream, peer) = next => {
                let from = address::peer_text(peer);
                if let Some(seat) = Seat::take(shared, &from) {
                    let shared = shared.clone();
                    open.spawn(async move {
                        let _seat = seat;
                        serve::connection(shared, stream, from).await;
                    });
                }
            }
        }
    }
}

async fn run(
    shared: Arc<Shared>,
    listeners: Vec<TcpListener>,
    claim: Arc<Claim>,
    end: watch::Receiver<bool>,
    done: watch::Sender<bool>,
) {
    let mut open = JoinSet::new();
    let ended = async {
        stopped(end).await;
        shared.stop.send_replace(true);
        // The calls that end at the stop are answered, and their answers written, before the connections are cut.
        let (mut running, mut answering) = (shared.running.subscribe(), shared.answering.subscribe());
        let none = async {
            running.wait_for(|running| *running == 0).await.ok();
            answering.wait_for(|answering| *answering == 0).await.ok();
        };
        timeout(shared.limits.close_wait, none).await.ok();
    };
    let files = async {
        // No write and no event after the end was said.
        tokio::select! {
            biased;
            () = stopped(shared.stop.subscribe()) => {}
            () = keep_written(&shared, &claim) => {}
            () = report(&shared) => {}
        }
    };
    tokio::select! {
        biased;
        () = ended => {}
        _ = async { tokio::join!(files, accept(&shared, &listeners, &mut open)) } => {}
    }
    // Every connection is cut, one whose call still runs too: its answer is never sent.
    drop(listeners);
    open.shutdown().await;
    claim.release();
    done.send_replace(true);
}
