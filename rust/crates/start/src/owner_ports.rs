//! src/owner-ports.js: the port forwards with a `localPort`, for the owner's own programs: a listener on 127.0.0.1 with
//! no gate. No rule binds it, and the log has no word of what is sent. It is here and not in the commands because
//! `start` opens them too.

use std::collections::HashMap;
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use ksp_base::opening_line::{Opening, notice_of};
use ksp_base::traits::{Boxed, RouteStream, Stop};
use ksp_base::{Object, audit, js, started};
use ksp_inventory::inventory::Inventory;
use ksp_inventory::portforward::{FORWARD_KEY, hide_route};
use ksp_kube::cluster::port_listening;
use ksp_kube::pod_stream::reasons;
use ksp_kube::routes::{Again, Connect, RouteOpen, open_may_ask};
use ksp_wire::control::Message;
use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf, copy_bidirectional};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tokio::task::JoinSet;

use crate::routes::Routes;

/// The kind column of their lines.
pub const OWNER_LABEL: &str = audit::PORT_KIND;
// The connections of one port at once: through ssh with jumps fewer, as one server takes few, and an open browser must
// not starve the targets.
const JUMP_CONNECTIONS: usize = 2;
const BACK: &str = "its route answers again";
// A stream of a port that failed with a fixed reason is said once; the same reason of the same port again within this
// time is not said again.
const FAILED_MS: u64 = 60_000;
// The text of an ssh that failed may name a host, so only this is said of it.
const SSH_FAILED: &str = "the stream through ssh failed";
const STOPPED: &str = "stopped";
// The loopback addresses that are held at the port too, with no connection ever joined: so that no other program can
// listen there and get what a browser sends to localhost, which it may try as ::1 first.
const GUARDS: [&str; 1] = ["::1"];
// The longest wait of the try of a port: on loopback an answer or a refusal comes at once.
const PROBE: Duration = Duration::from_millis(2000);

#[derive(Clone)]
pub struct OwnerForward {
    pub name: String,
    pub description: String,
    /// None for a forward with a connection of its own and no `localPort`, which `doctor` alone selects, to try it.
    pub local_port: Option<u16>,
    /// Never shown.
    pub route: Object,
}

/// `ownerForwards`: those with a `localPort`.
pub fn owner_forwards(inventory: &Inventory) -> Vec<OwnerForward> {
    let listens = inventory.forwards().iter().filter(|f| f.local_port.is_some());
    listens
        .filter_map(|f| {
            // Every entry has a route; one without would be left out, never connected straight from here.
            let route = inventory.route(FORWARD_KEY, &f.name)?.clone();
            Some(OwnerForward {
                name: f.name.clone(),
                description: f.description.clone(),
                local_port: f.local_port,
                route,
            })
        })
        .collect()
}

/// `withoutLocalPort`: the refusal of the first of `names` that is a forward without `localPort`. A name that is not in
/// the section is left to the refusal of an unknown name.
pub(crate) fn without_local_port(inventory: &Inventory, names: &[String]) -> Option<String> {
    let forwards = inventory.forwards();
    let listens = |name: &String| forwards.iter().any(|f| f.name == *name && f.local_port.is_some());
    let wrong = names.iter().find(|name| !listens(name))?;
    let plain = forwards.iter().any(|f| f.name == *wrong);
    plain.then(|| format!("{FORWARD_KEY} \"{wrong}\" has no localPort, so it opens with the target that uses it"))
}

// `portBusy` with the bind of the check as given: held, else answering a connection, as a program on 0.0.0.0 does on
// macOS. Only a port whose bind works is tried with a connection.
async fn busy_with(port: u16, held: impl Fn(u16) -> bool) -> bool {
    held(port) || port_listening(port, PROBE).await
}

/// `portBusy`: something holds the port or answers on it.
pub async fn port_busy(port: u16) -> bool {
    busy_with(port, started::port_is_held).await
}

/// What a connection that ended gave: its time and the bytes each way, and the fixed reason of a stream that failed.
pub(crate) type Ended = Arc<dyn Fn(Sizes, Option<&'static str>) + Send + Sync>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Sizes {
    pub(crate) ms: u64,
    pub(crate) bytes_in: u64,
    pub(crate) bytes_out: u64,
}

/// An open port. **Drop:** it and every connection end.
pub(crate) trait Open: Send {
    /// Ends the port and every connection, and is done once they are all gone.
    fn close(self: Box<Self>) -> Boxed<'static, ()>;
}

/// `listen(port, max, connect, ended)`; the error is the code of the system, else its text.
pub(crate) type Listen =
    Arc<dyn Fn(u16, usize, Arc<Connect>, Ended) -> Boxed<'static, Result<Box<dyn Open>, String>> + Send + Sync>;

// The accepted socket, with its bytes counted.
struct Counted {
    socket: TcpStream,
    read: u64,
    written: u64,
}

impl AsyncRead for Counted {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        let before = buf.filled().len();
        let polled = Pin::new(&mut self.socket).poll_read(cx, buf);
        self.read += (buf.filled().len() - before) as u64;
        polled
    }
}

impl AsyncWrite for Counted {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<io::Result<usize>> {
        let polled = Pin::new(&mut self.socket).poll_write(cx, buf);
        if let Poll::Ready(Ok(n)) = &polled {
            self.written += *n as u64;
        }
        polled
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.socket).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.socket).poll_shutdown(cx)
    }
}

// Joins an accepted socket and a stream, both ways, each end passed on (half close), until both ended, the stream
// broke, or the port closed (`end`, also when its sender is gone). Then `ended` is told.
async fn join(socket: TcpStream, mut stream: Box<dyn RouteStream>, mut end: watch::Receiver<bool>, ended: Ended) {
    let began = Instant::now();
    let handle = stream.handle();
    let mut socket = Counted {
        socket,
        read: 0,
        written: 0,
    };
    let mut closing = false;
    tokio::select! {
        // How it ended says nothing more: the stream says why it failed.
        _ = copy_bidirectional(&mut socket, &mut stream) => {}
        () = handle.broken() => {}
        _ = end.wait_for(|end| *end) => closing = true,
    }
    if closing {
        handle.destroy();
    }
    let sizes = Sizes {
        ms: u64::try_from(began.elapsed().as_millis()).unwrap_or(u64::MAX),
        bytes_in: socket.read,
        bytes_out: socket.written,
    };
    drop((stream, socket));
    handle.closed().await;
    let why = handle.exited().await.map(|reason| {
        let fixed = reasons::ALL.into_iter().find(|fixed| *fixed == reason);
        fixed.unwrap_or(SSH_FAILED)
    });
    ended(sizes, why);
}

struct Listening {
    end: watch::Sender<bool>,
    task: tokio::task::JoinHandle<()>,
}

impl Open for Listening {
    fn close(self: Box<Self>) -> Boxed<'static, ()> {
        self.end.send_replace(true);
        let task = self.task;
        Box::pin(async move {
            // A panic of the task leaves nothing to wait for.
            let _ = task.await;
        })
    }
}

async fn accept(
    listener: TcpListener,
    guards: Vec<TcpListener>,
    max: usize,
    connect: Arc<Connect>,
    ended: Ended,
    mut end: watch::Receiver<bool>,
) {
    let mut pairs = JoinSet::new();
    let mut guarded = JoinSet::new();
    for guard in guards {
        // Each connection to a guard is closed at once.
        guarded.spawn(async move {
            loop {
                if guard.accept().await.is_err() {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
            }
        });
    }
    loop {
        let accepted = tokio::select! {
            biased;
            _ = end.wait_for(|end| *end) => break,
            Some(_) = pairs.join_next() => continue,
            accepted = listener.accept() => accepted,
        };
        match accepted {
            Ok((socket, _)) => {
                if pairs.len() >= max {
                    continue;
                }
                // A connect that fails or panics closes this connection alone, as a throw of Node.
                let Ok(Ok(stream)) = catch_unwind(AssertUnwindSafe(|| connect())) else {
                    continue;
                };
                pairs.spawn(join(socket, stream, end.clone(), ended.clone()));
            }
            // Such as no free file descriptor: the next try must not turn in circles.
            Err(_) => tokio::time::sleep(Duration::from_millis(50)).await,
        }
    }
    drop(listener);
    guarded.shutdown().await;
    while pairs.join_next().await.is_some() {}
}

fn code_of(error: &io::Error) -> String {
    js::error_code(error).map_or_else(|| error.to_string(), str::to_owned)
}

// The errors of a guard address that this machine does not have: no IPv6, or no such address.
fn is_absent(error: &io::Error) -> bool {
    matches!(error.raw_os_error(), Some(libc::EAFNOSUPPORT | libc::EADDRNOTAVAIL))
}

/// `listenOwner`: 127.0.0.1 only, at `port`, and the same port of each address of `guards`.
pub(crate) async fn listen_owner(
    port: u16,
    max: usize,
    connect: Arc<Connect>,
    ended: Ended,
    guards: &[&str],
) -> Result<Box<dyn Open>, String> {
    if port_busy(port).await {
        return Err("EADDRINUSE".into());
    }
    let listener = TcpListener::bind(("127.0.0.1", port)).await.map_err(|e| code_of(&e))?;
    let mut held = Vec::new();
    for host in guards {
        match TcpListener::bind((*host, port)).await {
            Ok(guard) => held.push(guard),
            Err(error) if is_absent(&error) => {}
            Err(error) => return Err(code_of(&error)),
        }
    }
    let (end, ends) = watch::channel(false);
    let task = tokio::spawn(accept(listener, held, max, connect, ended, ends));
    Ok(Box::new(Listening { end, task }))
}

/// `taken(port, again)`: why the port may not open.
pub type Taken = Arc<dyn Fn(u16, bool) -> Boxed<'static, Option<String>> + Send + Sync>;

/// A lifecycle or log entry.
pub type Entry = Arc<dyn Fn(Object) + Send + Sync>;

pub struct PortsSetup {
    pub masters: Arc<Routes>,
    pub lifecycle: Entry,
    /// An entry that is only logged.
    pub record: Entry,
    /// The state of a port changed.
    pub changed: Arc<dyn Fn() + Send + Sync>,
    pub opening: Option<Opening>,
    pub stop: Stop,
    pub taken: Taken,
    /// The DOWN text in place of that of `start`.
    pub gone: Option<String>,
}

/// `PortsSetup` without the routes.
pub(crate) struct PortsParts {
    pub(crate) lifecycle: Entry,
    pub(crate) record: Entry,
    pub(crate) changed: Arc<dyn Fn() + Send + Sync>,
    pub(crate) opening: Option<Opening>,
    pub(crate) stop: Stop,
    pub(crate) taken: Taken,
    pub(crate) gone: Option<String>,
}

/// What the ports use of the routes of a run.
pub(crate) trait Ways: Send + Sync {
    fn open(&self, route: &Object) -> Boxed<'static, RouteOpen>;
    fn open_again(&self, route: &Object, stop: Stop, again: Option<Again>) -> Boxed<'static, RouteOpen>;
    fn check(&self, host: &str) -> Boxed<'static, bool>;
    fn connector(&self, route: &Object, to: &str) -> Result<Connect, String>;
    fn gone_text(&self, host: &str, named: &str) -> Option<String>;
    fn asks(&self, host: &str) -> bool;
}

impl Ways for Arc<Routes> {
    fn open(&self, route: &Object) -> Boxed<'static, RouteOpen> {
        Routes::open(self, route, None)
    }
    fn open_again(&self, route: &Object, stop: Stop, again: Option<Again>) -> Boxed<'static, RouteOpen> {
        Routes::open_again(self, route, Some(stop), again)
    }
    fn check(&self, host: &str) -> Boxed<'static, bool> {
        Routes::check(self, host)
    }
    fn connector(&self, route: &Object, to: &str) -> Result<Connect, String> {
        Routes::connector(self, route, to)
    }
    fn gone_text(&self, host: &str, named: &str) -> Option<String> {
        Routes::gone_text(self, host, named)
    }
    fn asks(&self, host: &str) -> bool {
        Routes::asks(self, host)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Up,
    Down,
    Skipped,
}

impl State {
    fn word(self) -> &'static str {
        match self {
            State::Up => "up",
            State::Down => "down",
            State::Skipped => "skipped",
        }
    }
}

struct One {
    state: State,
    port: Option<Box<dyn Open>>,
    // What the last health round saw.
    up: bool,
    // A reconnect of it runs.
    busy: bool,
    // Goes up at each reconnect: an answer that one overtook is passed over.
    round: u64,
}

// What the connections of one port say. It is theirs as well, so that each is logged also when the ports are gone.
struct Told {
    name: String,
    lifecycle: Entry,
    record: Entry,
    shut: Arc<AtomicBool>,
    now: Arc<dyn Fn() -> u64 + Send + Sync>,
    // When each reason was last said.
    said: Mutex<HashMap<&'static str, u64>>,
}

fn entry(event: &str, name: &str) -> Object {
    let entry = json!({"event": event, "kind": OWNER_LABEL, "target": name});
    entry.as_object().cloned().unwrap_or_default()
}

impl Told {
    fn line(&self, event: &str, message: Option<&str>) {
        let mut line = entry(event, &self.name);
        if let Some(message) = message {
            line.insert("message".into(), message.into());
        }
        (self.lifecycle)(line);
    }

    // A connection that ended is logged with its sizes only; a failed stream gets a WARN, unless the reason was said
    // within `FAILED_MS`, or the ports are closing.
    fn ended(&self, sizes: Sizes, reason: Option<&'static str>) {
        let mut line = entry("forward_connection", &self.name);
        for (key, value) in [
            ("ms", sizes.ms),
            ("bytesIn", sizes.bytes_in),
            ("bytesOut", sizes.bytes_out),
        ] {
            line.insert(key.into(), value.into());
        }
        (self.record)(line);
        let Some(reason) = reason else {
            return;
        };
        if self.shut.load(Ordering::SeqCst) {
            return;
        }
        let at = (self.now)();
        {
            let mut said = self.said.lock().unwrap_or_else(PoisonError::into_inner);
            if said
                .get(reason)
                .is_some_and(|last| at.saturating_sub(*last) < FAILED_MS)
            {
                return;
            }
            said.insert(reason, at);
        }
        self.line("target_warn", Some(&format!("a connection failed: {reason}")));
    }
}

struct Port {
    forward: OwnerForward,
    told: Arc<Told>,
    one: Mutex<One>,
}

impl Port {
    fn one(&self) -> MutexGuard<'_, One> {
        self.one.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn host(&self) -> &str {
        self.forward
            .route
            .get("host")
            .and_then(Value::as_str)
            .unwrap_or_default()
    }

    async fn close(&self) {
        let port = self.one().port.take();
        if let Some(port) = port {
            port.close().await;
        }
    }
}

// The reconnect of a port is over, also one that was dropped.
struct Busy<'a>(&'a Port);

impl Drop for Busy<'_> {
    fn drop(&mut self) {
        self.0.one().busy = false;
    }
}

// A reconnect dropped while the old port closes would leave `up` with no listener. Node lists `up` during the close,
// so only the drop changes it.
struct Dropped<'a> {
    port: &'a Port,
    changed: &'a Arc<dyn Fn() + Send + Sync>,
    closed: bool,
}

impl Dropped<'_> {
    fn disarm(mut self) {
        self.closed = true;
    }
}

impl Drop for Dropped<'_> {
    fn drop(&mut self) {
        if !self.closed {
            self.port.one().state = State::Skipped;
            (self.changed)();
        }
    }
}

/// The ports of one run. **Drop:** every listener and every joined connection ends; `close_all` waits for them.
pub struct OwnerPorts {
    ports: Vec<Port>,
    ways: Arc<dyn Ways>,
    listen: Listen,
    changed: Arc<dyn Fn() + Send + Sync>,
    opening: Option<Opening>,
    stop: Stop,
    taken: Taken,
    gone: Option<String>,
    shut: Arc<AtomicBool>,
}

impl OwnerPorts {
    pub fn new(forwards: Vec<OwnerForward>, setup: PortsSetup) -> OwnerPorts {
        let parts = PortsParts {
            lifecycle: setup.lifecycle,
            record: setup.record,
            changed: setup.changed,
            opening: setup.opening,
            stop: setup.stop,
            taken: setup.taken,
            gone: setup.gone,
        };
        let listen: Listen = Arc::new(|port, max, connect, ended| {
            Box::pin(async move { listen_owner(port, max, connect, ended, &GUARDS).await })
        });
        let since = Instant::now();
        let now = Arc::new(move || u64::try_from(since.elapsed().as_millis()).unwrap_or(u64::MAX));
        OwnerPorts::with(forwards, parts, Arc::new(setup.masters), listen, now)
    }

    // With the routes, the listener and the clock as a test gives them.
    fn with(
        forwards: Vec<OwnerForward>,
        setup: PortsParts,
        ways: Arc<dyn Ways>,
        listen: Listen,
        now: Arc<dyn Fn() -> u64 + Send + Sync>,
    ) -> OwnerPorts {
        let shut = Arc::new(AtomicBool::new(false));
        let ports = forwards.into_iter().map(|forward| Port {
            told: Arc::new(Told {
                name: forward.name.clone(),
                lifecycle: setup.lifecycle.clone(),
                record: setup.record.clone(),
                shut: shut.clone(),
                now: now.clone(),
                said: Mutex::default(),
            }),
            forward,
            one: Mutex::new(One {
                state: State::Skipped,
                port: None,
                up: true,
                busy: false,
                round: 0,
            }),
        });
        OwnerPorts {
            ports: ports.collect(),
            ways,
            listen,
            changed: setup.changed,
            opening: setup.opening,
            stop: setup.stop,
            taken: setup.taken,
            gone: setup.gone,
            shut,
        }
    }

    fn shut(&self) -> bool {
        self.shut.load(Ordering::SeqCst)
    }

    // The port of one entry: its route, then its listener. An error is why it did not open.
    async fn open_one(
        &self,
        port: &Port,
        first: RouteOpen,
        stopped: &(dyn Fn() -> bool + Send + Sync),
    ) -> Result<(), String> {
        if let Some(error) = first.error {
            return Err(hide_route(&error));
        }
        let route = &port.forward.route;
        let expect = route.get("expect").and_then(Value::as_str).unwrap_or_default();
        let connect = self.ways.connector(route, expect).map_err(|error| hide_route(&error))?;
        let jumps = route.get("jumps").and_then(Value::as_array);
        let max = match jumps.is_some_and(|jumps| !jumps.is_empty()) {
            true => JUMP_CONNECTIONS,
            false => ksp_ssh::listener::MAX_LISTENER_CONNECTIONS,
        };
        let local = port.forward.local_port.ok_or("no localPort")?;
        let told = port.told.clone();
        let ended: Ended = Arc::new(move |sizes, reason| told.ended(sizes, reason));
        let open = (self.listen)(local, max, Arc::new(connect), ended)
            .await
            .map_err(|code| format!("port {local} could not be opened: {code}"))?;
        let late = stopped();
        let mut one = port.one();
        // Looked at under the lock, so that `close_all` cannot miss the port.
        if late || self.shut() {
            drop(one);
            open.close().await;
            return Err(STOPPED.into());
        }
        one.port = Some(open);
        one.state = State::Up;
        one.up = true;
        Ok(())
    }

    // The line of one open: the result.
    fn said(&self, port: &Port, result: Result<(), String>) -> String {
        let forward = &port.forward;
        let text = match result {
            Err(reason) => {
                port.one().state = State::Skipped;
                port.told.line("target_skipped", Some(&reason));
                format!("SKIPPED {reason}")
            }
            Ok(()) => {
                let address = format!("127.0.0.1:{}", forward.local_port.unwrap_or_default());
                let mut line = entry("target_up", &forward.name);
                if !forward.description.is_empty() {
                    line.insert("description".into(), forward.description.as_str().into());
                }
                line.insert("count".into(), address.as_str().into());
                (port.told.lifecycle)(line);
                format!("UP on {address}")
            }
        };
        (self.changed)();
        text
    }

    /// Each port in order, unless `stopped`.
    pub async fn open_all(&self, stopped: &(dyn Fn() -> bool + Send + Sync)) {
        for port in &self.ports {
            if stopped() || self.shut() {
                return;
            }
            let forward = &port.forward;
            let description = forward.description.as_str();
            port.told
                .line("target_opening", Some(description).filter(|text| !text.is_empty()));
            let blocked = (self.taken)(forward.local_port.unwrap_or_default(), false).await;
            // A stop that came while `taken` was asked: nothing more is said of this port.
            if stopped() || self.shut() {
                return;
            }
            if let Some(why) = blocked {
                self.said(port, Err(why));
                continue;
            }
            let notice = notice_of(
                OWNER_LABEL,
                &forward.name,
                &description.into(),
                self.opening.as_ref(),
                self.stop.clone(),
            );
            if open_may_ask(&forward.route, Some(&|host| self.ways.asks(host))) {
                notice.now().await;
            }
            if *self.stop.borrow() {
                return;
            }
            notice.start();
            let first = self.ways.open(&forward.route).await;
            let result = self.open_one(port, first, stopped).await;
            notice.end();
            self.said(port, result);
        }
    }

    /// One health round.
    pub async fn check(&self) {
        for port in &self.ports {
            let round = {
                let one = port.one();
                if self.shut() || one.state == State::Skipped || one.busy {
                    continue;
                }
                one.round
            };
            let up = self.ways.check(port.host()).await;
            {
                let mut one = port.one();
                if self.shut() || one.round != round || one.state == State::Skipped || up == one.up {
                    continue;
                }
                one.up = up;
                one.state = if up { State::Up } else { State::Down };
            }
            if up {
                port.told.line("target_recovered", Some(BACK));
            } else {
                let name = &port.forward.name;
                let gone = self.gone.clone().or_else(|| self.ways.gone_text(port.host(), name));
                let gone = gone.unwrap_or_else(|| {
                    format!(
                        "its route does not answer: if it stays down, run ksproxy reconnect {name} or ksproxy start again"
                    )
                });
                port.told.line("target_down", Some(&gone));
            }
            (self.changed)();
        }
    }

    /// How many are not skipped.
    pub fn count(&self) -> usize {
        self.ports
            .iter()
            .filter(|port| port.one().state != State::Skipped)
            .count()
    }

    fn port(&self, name: &str) -> Option<&Port> {
        self.ports.iter().find(|port| port.forward.name == name)
    }

    /// Whether `name` is a port of this run.
    pub(crate) fn has(&self, name: &str) -> bool {
        self.port(name).is_some()
    }

    /// `{ name, description, state }` of each, for `session.json`.
    pub(crate) fn list(&self) -> Vec<Value> {
        let shown = |port: &Port| {
            let forward = &port.forward;
            json!({"name": forward.name, "description": forward.description, "state": port.one().state.word()})
        };
        self.ports.iter().map(shown).collect()
    }

    // The result text of a reconnect of one port.
    async fn again(&self, port: &Port, stop: Stop, again: Option<Again>) -> String {
        port.told
            .line("target_reconnect", Some("the owner asked to connect this port again"));
        port.one().round += 1;
        let dropped = Dropped {
            port,
            changed: &self.changed,
            closed: false,
        };
        port.close().await;
        dropped.disarm();
        port.one().state = State::Skipped;
        (self.changed)();
        let left = || self.shut() || *stop.borrow();
        if left() {
            return format!("SKIPPED {STOPPED}");
        }
        let blocked = (self.taken)(port.forward.local_port.unwrap_or_default(), true).await;
        if left() {
            return format!("SKIPPED {STOPPED}");
        }
        if let Some(why) = blocked {
            return self.said(port, Err(why));
        }
        let first = self.ways.open_again(&port.forward.route, stop.clone(), again).await;
        let stopped = || *stop.borrow();
        let result = self.open_one(port, first, &stopped).await;
        self.said(port, result)
    }

    /// Closes the port, opens its route again and then the port; the messages for `ksproxy reconnect`.
    pub(crate) async fn reconnect(&self, name: &str, stop: Stop, again: Option<Again>) -> Vec<Message> {
        let Some(port) = self.port(name) else {
            return vec![Message::End(false)];
        };
        if std::mem::replace(&mut port.one().busy, true) {
            let busy = format!("{name} is being connected again already");
            return vec![Message::Error(busy), Message::End(false)];
        }
        let _busy = Busy(port);
        let text = self.again(port, stop, again).await;
        let well = port.one().state == State::Up;
        vec![
            Message::Line(format!("{OWNER_LABEL} {name} {text}")),
            Message::End(well),
        ]
    }

    pub async fn close_all(&self) {
        self.shut.store(true, Ordering::SeqCst);
        let mut closing = JoinSet::new();
        for port in &self.ports {
            if let Some(open) = port.one().port.take() {
                closing.spawn(open.close());
            }
        }
        while closing.join_next().await.is_some() {}
    }
}

#[cfg(test)]
#[path = "owner_ports_tests.rs"]
mod tests;
