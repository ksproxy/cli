//! test/owner-ports.test.js, case by case (CASES-rows.md), with stand-ins for the routes and the listener.

#[path = "../tests/support/ports.rs"]
mod pick;
use std::collections::VecDeque;
use std::future::ready;
use std::io;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Duration;

use ksp_base::js;
use ksp_base::opening_line::{Exclusive, Opening};
use ksp_base::traits::{Boxed, RouteStream, Stop, StreamEnd};
use ksp_inventory::inventory::{Inventory, validate_inventory};
use ksp_kube::pod_stream::reasons;
use ksp_kube::routes::{cluster_down, own_cluster_down};
use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, DuplexStream, ReadBuf};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Notify, oneshot, watch};

use super::*;

// Every wait has a limit, so that one check that fails never hangs the tests; long, for a slow machine.
async fn within<T>(what: &str, work: impl Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(60), work)
        .await
        .unwrap_or_else(|_| panic!("{what}: no answer"))
}

async fn until(what: &str, check: impl Fn() -> bool) {
    within(what, async {
        while !check() {
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    })
    .await;
}

fn object(value: Value) -> Object {
    value.as_object().unwrap().clone()
}

fn admin() -> Value {
    json!({"name": "admin-ui", "to": "db1.example.com:5433", "host": "bastion1", "localPort": 15433,
        "description": "the admin page"})
}

fn checked(raw: Value) -> Inventory {
    validate_inventory(&raw, &ksp_kinds::all()).unwrap_or_else(|e| panic!("{}", e.0))
}

fn inventory() -> Inventory {
    let jumped = json!({"name": "jump-ui", "to": "db1.example.com:5434", "host": "bastion1",
        "jumps": ["ssh ops@192.0.2.10"], "localPort": 15434});
    let plain = json!({"name": "billing-pg", "to": "db1.example.com:5432", "host": "bastion1"});
    let pg = json!({"name": "billing-db", "portforward": "admin-ui", "database": "billing", "user": "agent_ro",
        "passwordEnv": "PG_PW", "allow": ["select ..."]});
    checked(json!({"portforwards": {"ssh": [admin(), plain, jumped]}, "postgres": [pg]}))
}

#[test]
fn owner_forwards_are_the_entries_with_a_local_port_and_their_route() {
    let owners = owner_forwards(&inventory());
    let shown: Vec<_> = owners
        .iter()
        .map(|f| (f.name.as_str(), f.local_port, f.description.as_str()))
        .collect();
    assert_eq!(
        shown,
        [
            ("admin-ui", Some(15433), "the admin page"),
            ("jump-ui", Some(15434), "")
        ]
    );
    assert_eq!(owners[0].route["host"], "bastion1");
    assert_eq!(owners[0].route["expect"], "db1.example.com:5433");
    assert_eq!(owners[0].route["forward"], "admin-ui");
    assert_eq!(owners[1].route["jumps"], json!(["ssh ops@192.0.2.10"]));
}

#[test]
fn a_name_without_a_local_port_is_refused_and_an_unknown_one_left() {
    let inventory = inventory();
    let refusal = |names: &[&str]| {
        let names: Vec<String> = names.iter().map(|n| (*n).to_owned()).collect();
        without_local_port(&inventory, &names)
    };
    let said = r#"portforwards "billing-pg" has no localPort, so it opens with the target that uses it"#;
    let said = said.replace("portforwards", "portforward");
    assert_eq!(refusal(&["admin-ui", "billing-pg"]), Some(said.clone()));
    assert_eq!(refusal(&["billing-pg", "nope"]), Some(said));
    // The first wrong name: an unknown one is left to the refusal of an unknown name.
    assert_eq!(refusal(&["nope", "billing-pg"]), None);
    assert_eq!(refusal(&["admin-ui", "jump-ui"]), None);
    assert_eq!(refusal(&["billing-db"]), None);
    assert_eq!(refusal(&[]), None);
}

async fn free_port() -> u16 {
    pick::free_port()
}

/// A stream that reads back what is written, and a handle that says why it failed.
struct Echo {
    inner: DuplexStream,
    end: Arc<EchoEnd>,
}

struct EchoEnd {
    reason: Mutex<Option<String>>,
    broken: watch::Sender<bool>,
    destroyed: AtomicBool,
}

impl StreamEnd for EchoEnd {
    fn destroy(&self) {
        self.destroyed.store(true, Ordering::SeqCst);
    }
    fn exited(&self) -> Boxed<'_, Option<String>> {
        Box::pin(ready(self.reason.lock().unwrap().clone()))
    }
    fn closed(&self) -> Boxed<'_, ()> {
        Box::pin(ready(()))
    }
    fn broken(&self) -> Boxed<'_, ()> {
        let mut broken = self.broken.subscribe();
        Box::pin(async move {
            let _ = broken.wait_for(|b| *b).await;
        })
    }
}

impl AsyncRead for Echo {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_read(cx, buf)
    }
}

impl AsyncWrite for Echo {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.inner).poll_write(cx, buf)
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

impl RouteStream for Echo {
    fn handle(&self) -> Arc<dyn StreamEnd> {
        self.end.clone()
    }
}

fn echo(reason: Option<&str>) -> Box<dyn RouteStream> {
    let (mut here, there) = tokio::io::duplex(1024);
    let end = Arc::new(EchoEnd {
        reason: Mutex::new(reason.map(Into::into)),
        broken: watch::Sender::new(false),
        destroyed: AtomicBool::new(false),
    });
    if reason.is_some() {
        // It fails at once.
        end.broken.send_replace(true);
        drop(here);
    } else {
        tokio::spawn(async move {
            let (mut read, mut write) = tokio::io::split(&mut here);
            let _ = tokio::io::copy(&mut read, &mut write).await;
            let _ = write.shutdown().await;
        });
    }
    Box::new(Echo { inner: there, end })
}

fn connect_with(make: impl Fn() -> Result<Box<dyn RouteStream>, String> + Send + Sync + 'static) -> Arc<Connect> {
    Arc::new(Box::new(make))
}

fn echoes() -> Arc<Connect> {
    connect_with(|| Ok(echo(None)))
}

type Ends = Arc<Mutex<Vec<(Sizes, Option<&'static str>)>>>;

fn ends() -> (Ends, Ended) {
    let seen = Ends::default();
    let keep = seen.clone();
    (
        seen,
        Arc::new(move |sizes, why| keep.lock().unwrap().push((sizes, why))),
    )
}

async fn listening(port: u16, max: usize, connect: Arc<Connect>, ended: Ended) -> Box<dyn Open> {
    within("the listen", listen_owner(port, max, connect, ended, &[]))
        .await
        .unwrap_or_else(|e| panic!("{e}"))
}

async fn connected(port: u16) -> TcpStream {
    within("a connection", TcpStream::connect(("127.0.0.1", port)))
        .await
        .unwrap()
}

async fn asked(socket: &mut TcpStream, text: &[u8]) {
    socket.write_all(text).await.unwrap();
    let mut back = vec![0; text.len()];
    within("an answer", socket.read_exact(&mut back)).await.unwrap();
    assert_eq!(back, text);
}

async fn closed(socket: &mut TcpStream) {
    let mut rest = Vec::new();
    // A reset is a close too.
    let _ = within("the close of a connection", socket.read_to_end(&mut rest)).await;
}

fn refused(result: io::Result<TcpStream>) {
    assert_eq!(result.err().map(|e| e.kind()), Some(io::ErrorKind::ConnectionRefused));
}

#[tokio::test]
async fn a_port_takes_at_most_max_connections_and_tells_each_end() {
    let port = free_port().await;
    let (seen, ended) = ends();
    let fail = Arc::new(AtomicBool::new(false));
    let failing = fail.clone();
    let connect = connect_with(move || match failing.load(Ordering::SeqCst) {
        true => Err("no route".into()),
        false => Ok(echo(None)),
    });
    let listener = listening(port, 2, connect, ended.clone()).await;
    let mut a = connected(port).await;
    let mut b = connected(port).await;
    asked(&mut a, b"PING\n").await;
    asked(&mut b, b"x").await;
    let mut third = connected(port).await;
    closed(&mut third).await;
    a.shutdown().await.unwrap();
    closed(&mut a).await;
    until("the end of the first connection", || seen.lock().unwrap().len() == 1).await;
    let (sizes, why) = seen.lock().unwrap()[0];
    assert_eq!((sizes.bytes_in, sizes.bytes_out, why), (5, 5, None));
    fail.store(true, Ordering::SeqCst);
    let again = listen_owner(port, 2, echoes(), ended, &[]).await;
    assert_eq!(again.err().as_deref(), Some("EADDRINUSE"));
    let mut refused_one = connected(port).await;
    closed(&mut refused_one).await;
    within("the close of the port", listener.close()).await;
    closed(&mut b).await;
    refused(TcpStream::connect(("127.0.0.1", port)).await);
    assert_eq!(seen.lock().unwrap().len(), 2, "the second is told at the close");
}

#[tokio::test]
async fn a_port_that_is_dropped_ends_with_its_connections() {
    let port = free_port().await;
    let (_, ended) = ends();
    let listener = listening(port, 2, echoes(), ended).await;
    let mut a = connected(port).await;
    asked(&mut a, b"x").await;
    drop(listener);
    closed(&mut a).await;
    let free = within("the port", async {
        loop {
            if TcpStream::connect(("127.0.0.1", port)).await.is_err() {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    });
    assert!(free.await);
}

#[tokio::test]
async fn a_port_that_another_holds_is_taken_and_no_connection_reaches_it() {
    let other = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = other.local_addr().unwrap().port();
    let asked = Arc::new(AtomicUsize::new(0));
    let count = asked.clone();
    let server = tokio::spawn(async move {
        loop {
            let _ = other.accept().await;
            count.fetch_add(1, Ordering::SeqCst);
        }
    });
    assert!(ksp_base::started::port_is_held(port));
    let (_, ended) = ends();
    let taken = listen_owner(port, 2, echoes(), ended, &[]).await;
    assert_eq!(taken.err().as_deref(), Some("EADDRINUSE"));
    assert_eq!(asked.load(Ordering::SeqCst), 0);
    // On macOS a program on 0.0.0.0 answers at 127.0.0.1 too, while a bind there works: then only a connection tells.
    assert!(within("the check", busy_with(port, |_| false)).await);
    until("the connection at the other program", || {
        asked.load(Ordering::SeqCst) > 0
    })
    .await;
    assert_eq!(asked.load(Ordering::SeqCst), 1);
    server.abort();
}

#[tokio::test]
async fn a_free_port_is_not_busy_and_the_check_leaves_it_free() {
    let port = free_port().await;
    assert!(!within("the check", port_busy(port)).await);
    // A child that another test starts may hold the socket of the check a moment longer.
    drop(pick::once_free(port));
}

#[tokio::test]
async fn the_reason_of_a_failed_stream_is_told_only_as_a_fixed_text() {
    let port = free_port().await;
    let (seen, ended) = ends();
    let next: Arc<Mutex<Option<String>>> = Arc::default();
    let give = next.clone();
    let connect = connect_with(move || Ok(echo(give.lock().unwrap().as_deref())));
    let listener = listening(port, 2, connect, ended).await;
    let mut good = connected(port).await;
    good.shutdown().await.unwrap();
    closed(&mut good).await;
    for (at, reason) in [
        reasons::NO_POD,
        "ssh: connect to host bastion1 port 22: Connection refused",
    ]
    .into_iter()
    .enumerate()
    {
        until("the end before", || seen.lock().unwrap().len() == at + 1).await;
        *next.lock().unwrap() = Some(reason.into());
        let mut bad = connected(port).await;
        closed(&mut bad).await;
    }
    until("the ends", || seen.lock().unwrap().len() == 3).await;
    let told: Vec<_> = seen.lock().unwrap().iter().map(|(_, why)| *why).collect();
    assert_eq!(
        told,
        [
            None,
            Some("the service has no ready pod"),
            Some("the stream through ssh failed")
        ]
    );
    within("the close of the port", listener.close()).await;
}

// A second loopback address that this machine really has: ::1 (macOS, most machines), else 127.0.0.2 (Linux without
// IPv6). It is needed for the coverage of the guards.
async fn second_loopback() -> &'static str {
    for host in ["::1", "127.0.0.2"] {
        if TcpListener::bind((host, 0)).await.is_ok() {
            return host;
        }
    }
    panic!("this machine has no second loopback address: neither ::1 nor 127.0.0.2 can be bound");
}

#[tokio::test]
async fn the_guard_addresses_are_held_and_one_that_the_machine_has_not_is_passed_over() {
    let guard = second_loopback().await;
    let port = free_port().await;
    let (_, ended) = ends();
    let listener = within(
        "the listen",
        listen_owner(port, 2, echoes(), ended.clone(), &[guard, "192.0.2.1"]),
    )
    .await
    .unwrap_or_else(|e| panic!("{e}"));
    drop(connected(port).await);
    let mut at_guard = within("the guard", TcpStream::connect((guard, port))).await.unwrap();
    closed(&mut at_guard).await;
    within("the close of the port", listener.close()).await;
    refused(TcpStream::connect((guard, port)).await);

    // A guard address whose port another program holds: refused, and nothing stays open.
    // The port is one of this test on 127.0.0.1 too, so that nothing else answers there.
    let other = free_port().await;
    let _squatter = TcpListener::bind((guard, other)).await.unwrap();
    let taken = listen_owner(other, 2, echoes(), ended, &[guard]).await;
    assert_eq!(taken.err().as_deref(), Some("EADDRINUSE"));
    refused(TcpStream::connect(("127.0.0.1", other)).await);
}

/// What the routes of a test give.
#[derive(Default)]
struct Masters {
    calls: Mutex<Vec<String>>,
    open: Mutex<Option<String>>,
    open_again: Mutex<Option<String>>,
    down: AtomicBool,
    connector: Mutex<Option<String>>,
    asks: AtomicBool,
    // Held until it is told: the answer of the next check or open.
    during_check: Mutex<Option<oneshot::Receiver<()>>>,
    at_check: Notify,
}

impl Masters {
    fn call(&self, text: String) {
        self.calls.lock().unwrap().push(text);
    }
    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
}

fn answer(error: &Mutex<Option<String>>) -> RouteOpen {
    error
        .lock()
        .unwrap()
        .as_deref()
        .map_or_else(RouteOpen::default, RouteOpen::failed)
}

fn told(route: &Object) -> String {
    format!(
        "{} {}",
        route["host"].as_str().unwrap(),
        route["forward"].as_str().unwrap()
    )
}

impl Ways for Arc<Masters> {
    fn open(&self, route: &Object) -> Boxed<'static, RouteOpen> {
        self.call(format!("open {}", told(route)));
        Box::pin(ready(answer(&self.open)))
    }
    fn open_again(&self, route: &Object, stop: Stop, _: Option<Again>) -> Boxed<'static, RouteOpen> {
        self.call(format!("openAgain {} {}", told(route), *stop.borrow()));
        Box::pin(ready(answer(&self.open_again)))
    }
    fn check(&self, host: &str) -> Boxed<'static, bool> {
        self.call(format!("check {host}"));
        let masters = self.clone();
        let held = self.during_check.lock().unwrap().take();
        Box::pin(async move {
            if let Some(held) = held {
                masters.at_check.notify_one();
                let _ = held.await;
            }
            !masters.down.load(Ordering::SeqCst)
        })
    }
    fn connector(&self, route: &Object, to: &str) -> Result<Connect, String> {
        self.call(format!("connector {} {to}", route["forward"].as_str().unwrap()));
        match self.connector.lock().unwrap().clone() {
            Some(error) => Err(error),
            None => Ok(Box::new(|| Err("none".into()))),
        }
    }
    fn gone_text(&self, host: &str, named: &str) -> Option<String> {
        let cluster = host.strip_prefix("kubernetes:")?;
        Some(if named.starts_with("own") {
            own_cluster_down(named)
        } else {
            cluster_down(cluster)
        })
    }
    fn asks(&self, _: &str) -> bool {
        self.asks.load(Ordering::SeqCst)
    }
}

/// What the listener of a test does and saw.
#[derive(Default)]
struct Listens {
    listened: Mutex<Vec<(u16, usize)>>,
    closed: AtomicUsize,
    fails: Mutex<Option<String>>,
    during: Mutex<VecDeque<oneshot::Receiver<()>>>,
    at_listen: Notify,
    ended: Mutex<Option<Ended>>,
    // The next close waits for this.
    close_waits: Mutex<Option<oneshot::Receiver<()>>>,
}

impl Listens {
    fn hold_next(&self) -> oneshot::Sender<()> {
        let (release, held) = oneshot::channel();
        self.during.lock().unwrap().push_back(held);
        release
    }
    fn end(&self, sizes: (u64, u64, u64), why: Option<&'static str>) {
        let ended = self.ended.lock().unwrap().clone().unwrap();
        let (ms, bytes_in, bytes_out) = sizes;
        ended(
            Sizes {
                ms,
                bytes_in,
                bytes_out,
            },
            why,
        );
    }
}

struct Listening(Arc<Listens>);

impl Open for Listening {
    fn close(self: Box<Self>) -> Boxed<'static, ()> {
        self.0.closed.fetch_add(1, Ordering::SeqCst);
        let held = self.0.close_waits.lock().unwrap().take();
        Box::pin(async move {
            if let Some(held) = held {
                let _ = held.await;
            }
        })
    }
}

struct World {
    ports: Arc<OwnerPorts>,
    masters: Arc<Masters>,
    listen: Arc<Listens>,
    lines: Arc<Mutex<Vec<Value>>>,
    records: Arc<Mutex<Vec<Value>>>,
    states: Arc<Mutex<Vec<String>>>,
    clock: Arc<std::sync::atomic::AtomicU64>,
    stop: watch::Sender<bool>,
}

#[derive(Default)]
struct Extra {
    opening: Option<Opening>,
    taken: Option<Taken>,
    gone: Option<String>,
    stopped: bool,
}

fn keep(into: &Arc<Mutex<Vec<Value>>>) -> Entry {
    let into = into.clone();
    Arc::new(move |entry: Object| into.lock().unwrap().push(Value::Object(entry)))
}

fn not_taken() -> Taken {
    Arc::new(|_, _| Box::pin(ready(None)))
}

fn made(forwards: Vec<OwnerForward>, extra: Extra) -> World {
    let masters = Arc::new(Masters::default());
    let listen = Arc::new(Listens::default());
    let (lines, records) = (Arc::default(), Arc::default());
    let states: Arc<Mutex<Vec<String>>> = Arc::default();
    let clock = Arc::new(std::sync::atomic::AtomicU64::new(1000));
    let stop = watch::Sender::new(extra.stopped);
    let ports: Arc<std::sync::OnceLock<std::sync::Weak<OwnerPorts>>> = Arc::default();
    let (seen, held) = (states.clone(), ports.clone());
    let changed = Arc::new(move || {
        let ports = held.get().and_then(std::sync::Weak::upgrade).unwrap();
        let states: Vec<String> = ports
            .list()
            .iter()
            .map(|one| one["state"].as_str().unwrap().to_owned())
            .collect();
        seen.lock().unwrap().push(states.join(","));
    });
    let parts = PortsParts {
        lifecycle: keep(&lines),
        record: keep(&records),
        changed,
        opening: extra.opening,
        stop: stop.subscribe(),
        taken: extra.taken.unwrap_or_else(not_taken),
        gone: extra.gone,
    };
    let listens = listen.clone();
    let listener: Listen = Arc::new(move |port, max, _, ended| {
        let listens = listens.clone();
        Box::pin(async move {
            listens.listened.lock().unwrap().push((port, max));
            if let Some(code) = listens.fails.lock().unwrap().clone() {
                return Err(code);
            }
            let held = listens.during.lock().unwrap().pop_front();
            if let Some(held) = held {
                listens.at_listen.notify_one();
                let _ = held.await;
            }
            *listens.ended.lock().unwrap() = Some(ended);
            Ok(Box::new(Listening(listens.clone())) as Box<dyn Open>)
        })
    });
    let now = clock.clone();
    let ports_made = Arc::new(OwnerPorts::with(
        forwards,
        parts,
        Arc::new(masters.clone()),
        listener,
        Arc::new(move || now.load(Ordering::SeqCst)),
    ));
    ports.set(Arc::downgrade(&ports_made)).unwrap();
    World {
        ports: ports_made,
        masters,
        listen,
        lines,
        records,
        states,
        clock,
        stop,
    }
}

impl World {
    async fn open_all(&self) {
        within("the opens", self.ports.open_all(&|| false)).await;
    }
    // Each line as text: its message or, for UP, the description and the count.
    fn texts(&self) -> Vec<String> {
        let lines = self.lines.lock().unwrap();
        let part = |line: &Value, key: &str| line.get(key).and_then(Value::as_str).map(str::to_owned);
        lines
            .iter()
            .map(|line| {
                let keys = ["kind", "target", "event", "message", "description", "count"];
                keys.iter()
                    .filter_map(|key| part(line, key))
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .collect()
    }
    fn events(&self) -> Vec<String> {
        let lines = self.lines.lock().unwrap();
        lines
            .iter()
            .map(|line| line["event"].as_str().unwrap().to_owned())
            .collect()
    }
    fn clear(&self) {
        self.lines.lock().unwrap().clear();
    }
    fn warned(&self) -> Vec<String> {
        self.texts()
            .into_iter()
            .filter(|line| line.contains("a connection failed"))
            .collect()
    }
    async fn reconnect(&self) -> Vec<Message> {
        let stop = self.stop.subscribe();
        within("the reconnect", self.ports.reconnect("admin-ui", stop, None)).await
    }
    fn set(&self, what: &Mutex<Option<String>>, text: Option<&str>) {
        *what.lock().unwrap() = text.map(Into::into);
    }
}

fn result(text: &str, well: bool) -> Vec<Message> {
    vec![Message::Line(format!("fwd admin-ui {text}")), Message::End(well)]
}

fn owners() -> Vec<OwnerForward> {
    owner_forwards(&inventory())
}

fn first() -> Vec<OwnerForward> {
    owners().into_iter().take(1).collect()
}

#[tokio::test]
async fn open_all_says_opening_and_up_with_no_word_on_the_open_port() {
    let w = made(owners(), Extra::default());
    w.open_all().await;
    assert_eq!(
        w.texts(),
        [
            "fwd admin-ui target_opening the admin page",
            "fwd admin-ui target_up the admin page 127.0.0.1:15433",
            "fwd jump-ui target_opening",
            "fwd jump-ui target_up 127.0.0.1:15434",
        ]
    );
    let line = |at: usize| js::stringify(&w.lines.lock().unwrap()[at]);
    assert_eq!(
        line(1),
        r#"{"event":"target_up","kind":"fwd","target":"admin-ui","description":"the admin page","count":"127.0.0.1:15433"}"#
    );
    assert_eq!(
        line(3),
        r#"{"event":"target_up","kind":"fwd","target":"jump-ui","count":"127.0.0.1:15434"}"#
    );
    assert_eq!(line(2), r#"{"event":"target_opening","kind":"fwd","target":"jump-ui"}"#);
    assert_eq!(OWNER_LABEL, "fwd");
    assert_eq!(*w.listen.listened.lock().unwrap(), [(15433, 16), (15434, 2)]);
    let connectors: Vec<_> = w
        .masters
        .calls()
        .into_iter()
        .filter(|c| c.starts_with("connector"))
        .collect();
    assert_eq!(
        connectors,
        [
            "connector admin-ui db1.example.com:5433",
            "connector jump-ui db1.example.com:5434"
        ]
    );
    w.listen.end((12, 5, 7), None);
    assert_eq!(
        js::stringify(&w.records.lock().unwrap()[0]),
        r#"{"event":"forward_connection","kind":"fwd","target":"jump-ui","ms":12,"bytesIn":5,"bytesOut":7}"#
    );
    assert!(w.ports.has("admin-ui") && !w.ports.has("billing-pg"));
    assert_eq!(w.ports.count(), 2);
    assert_eq!(
        js::stringify(&w.ports.list().into()),
        r#"[{"name":"admin-ui","description":"the admin page","state":"up"},{"name":"jump-ui","description":"","state":"up"}]"#
    );
    within("the close", w.ports.close_all()).await;
    assert_eq!(w.listen.closed.load(Ordering::SeqCst), 2);
    // Nothing opens after close_all.
    w.open_all().await;
    assert_eq!(w.listen.listened.lock().unwrap().len(), 2);
}

fn clusters(ssh: Value) -> Vec<OwnerForward> {
    let dev = json!({"name": "k8s-dev", "kubeconfig": "/home/me/kubeconfig-dev.yaml", "proxyPort": 8011,
        "allow": ["get pods"]});
    let cache = json!({"name": "cache-ui", "target": "k8s-dev", "to": "cache.billing.svc:6379", "localPort": 16379,
        "description": "the cache"});
    owner_forwards(&checked(
        json!({"kubernetes": [dev], "portforwards": {"ssh": [ssh], "kubernetes": [cache]}}),
    ))
}

type Shown = Arc<Mutex<Vec<(Value, bool)>>>;

struct Turns;

impl Exclusive for Turns {
    fn run<'a>(&'a self, work: Box<dyn FnOnce(bool) + Send + 'a>) -> Boxed<'a, ()> {
        Box::pin(async move { work(false) })
    }
}

// The lines that a screen gets, each with whether the route was asked to open by then.
fn screen(forward: OwnerForward, ms: u64, stopped: bool) -> (World, Shown) {
    let shown = Shown::default();
    let masters: Arc<std::sync::OnceLock<Arc<Masters>>> = Arc::default();
    let (lines, asked) = (shown.clone(), masters.clone());
    let opening = Opening {
        show: Arc::new(move |entry| {
            let opened = asked.get().is_some_and(|m| !m.calls().is_empty());
            lines.lock().unwrap().push((entry, opened));
        }),
        ms: Some(ms),
        exclusive: Some(Arc::new(Turns)),
    };
    let extra = Extra {
        opening: Some(opening),
        stopped,
        ..Extra::default()
    };
    let w = made(vec![forward], extra);
    let _ = masters.set(w.masters.clone());
    (w, shown)
}

fn row(target: &str, message: &str) -> Value {
    json!({"event": "target_opening", "kind": "fwd", "target": target, "message": message})
}

#[tokio::test]
async fn the_opening_line_comes_before_a_route_through_ssh_and_late_for_one_through_a_cluster() {
    let both = clusters(admin());
    let (admin, cache) = (both[0].clone(), both[1].clone());
    let (w, shown) = screen(admin.clone(), 0, false);
    w.open_all().await;
    assert_eq!(*shown.lock().unwrap(), [(row("admin-ui", "the admin page"), false)]);
    let (w, shown) = screen(owners()[1].clone(), 0, false);
    w.open_all().await;
    assert_eq!(*shown.lock().unwrap(), [(row("jump-ui", ""), false)]);

    // Nothing asks on the way through a cluster: a quick open has no line, a slow one gets it while it opens.
    let (w, shown) = screen(cache.clone(), 600_000, false);
    w.open_all().await;
    assert!(shown.lock().unwrap().is_empty());
    let (w, shown) = screen(cache.clone(), 1, false);
    let release = w.listen.hold_next();
    let ports = w.ports.clone();
    let opening = tokio::spawn(async move { ports.open_all(&|| false).await });
    until("the late line", || !shown.lock().unwrap().is_empty()).await;
    release.send(()).unwrap();
    within("the open", opening).await.unwrap();
    assert_eq!(*shown.lock().unwrap(), [(row("cache-ui", "the cache"), true)]);
    // A cluster whose proxy opens its own ssh tunnel: that ssh may ask, so the line is there before it.
    let (w, shown) = screen(cache, 600_000, false);
    w.masters.asks.store(true, Ordering::SeqCst);
    w.open_all().await;
    assert_eq!(*shown.lock().unwrap(), [(row("cache-ui", "the cache"), false)]);

    // A stop before the line has its turn: no line, the route is not opened, and nothing more is said.
    let (w, shown) = screen(admin, 0, true);
    w.open_all().await;
    assert!(shown.lock().unwrap().is_empty());
    assert!(w.masters.calls().is_empty());
    assert_eq!(w.texts(), ["fwd admin-ui target_opening the admin page"]);
}

#[tokio::test]
async fn a_stream_that_fails_says_one_warning_and_not_again_within_a_minute() {
    let w = made(first(), Extra::default());
    w.open_all().await;
    w.listen.end((1, 0, 0), None);
    assert!(w.warned().is_empty());
    w.listen.end((1, 0, 0), Some(reasons::NO_POD));
    let pod = "fwd admin-ui target_warn a connection failed: the service has no ready pod";
    assert_eq!(w.warned(), [pod]);
    w.clock.fetch_add(59_999, Ordering::SeqCst);
    w.listen.end((1, 0, 0), Some(reasons::NO_POD));
    assert_eq!(w.warned().len(), 1);
    w.listen.end((1, 0, 0), Some(reasons::REFUSED));
    assert_eq!(w.warned().len(), 2);
    w.clock.fetch_add(1, Ordering::SeqCst);
    w.listen.end((1, 0, 0), Some(reasons::NO_POD));
    assert_eq!(w.warned()[2..], [pod]);
    let records = js::stringify(&w.records.lock().unwrap().clone().into());
    assert_eq!(w.records.lock().unwrap().len(), 5);
    assert!(!records.contains("pod"), "each connection is logged by its sizes alone");
    within("the close", w.ports.close_all()).await;
    w.listen.end((1, 0, 0), Some(reasons::PROTOCOL));
    assert_eq!(w.warned().len(), 3, "a stream that ends at the close says nothing");
}

#[tokio::test]
async fn a_route_that_fails_a_taken_port_and_a_stop_skip_the_port() {
    let skipped = |w: &World| w.texts()[1..].to_vec();
    let w = made(first(), Extra::default());
    w.set(&w.masters.open, Some("the shared connection could not be opened"));
    w.open_all().await;
    assert_eq!(
        skipped(&w),
        ["fwd admin-ui target_skipped the shared connection could not be opened"]
    );
    assert_eq!(w.ports.count(), 0);
    assert_eq!(w.ports.list()[0]["state"], "skipped");
    // A reason that names a host is not said with it.
    let w = made(first(), Extra::default());
    w.set(
        &w.masters.open,
        Some("ssh: connect to host bastion1 port 22: Connection refused"),
    );
    w.open_all().await;
    assert_eq!(
        skipped(&w),
        ["fwd admin-ui target_skipped ssh: connect to <hidden> port 22: Connection refused"]
    );

    let w = made(first(), Extra::default());
    w.set(
        &w.masters.connector,
        Some("its address is not the one of portforward admin-ui"),
    );
    w.open_all().await;
    assert_eq!(
        skipped(&w),
        ["fwd admin-ui target_skipped its address is not the one of portforward admin-ui"]
    );

    for code in ["EADDRINUSE", "busy"] {
        let w = made(first(), Extra::default());
        w.set(&w.listen.fails, Some(code));
        w.open_all().await;
        assert_eq!(
            skipped(&w),
            [format!(
                "fwd admin-ui target_skipped port 15433 could not be opened: {code}"
            )]
        );
    }
    let w = made(first(), Extra::default());
    within("the opens", w.ports.open_all(&|| true)).await;
    assert!(w.texts().is_empty());

    // A stop asked while the port opens: it is closed again, and says stopped.
    let w = made(first(), Extra::default());
    let calls = AtomicUsize::new(0);
    // The first two asks are before the open: at the start of the port and after taken.
    let stopped = || calls.fetch_add(1, Ordering::SeqCst) >= 2;
    within("the opens", w.ports.open_all(&stopped)).await;
    assert_eq!(skipped(&w), ["fwd admin-ui target_skipped stopped"]);
    assert_eq!(w.listen.closed.load(Ordering::SeqCst), 1);
    // close_all while the port opens: the same.
    let w = made(first(), Extra::default());
    let release = w.listen.hold_next();
    let ports = w.ports.clone();
    let opening = tokio::spawn(async move { ports.open_all(&|| false).await });
    within("the listen", w.listen.at_listen.notified()).await;
    within("the close", w.ports.close_all()).await;
    release.send(()).unwrap();
    within("the open", opening).await.unwrap();
    assert_eq!(skipped(&w), ["fwd admin-ui target_skipped stopped"]);
    assert_eq!(w.listen.closed.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn the_health_round_says_down_and_up_and_passes_over_a_skipped_port() {
    let w = made(owners(), Extra::default());
    w.open_all().await;
    w.clear();
    within("a check", w.ports.check()).await;
    assert!(w.texts().is_empty());
    w.masters.down.store(true, Ordering::SeqCst);
    within("a check", w.ports.check()).await;
    let down = |name: &str| {
        format!(
            "fwd {name} target_down its route does not answer: if it stays down, run ksproxy reconnect {name} or ksproxy start again"
        )
    };
    assert_eq!(w.texts(), [down("admin-ui"), down("jump-ui")]);
    assert_eq!(
        w.ports
            .list()
            .iter()
            .map(|one| one["state"].clone())
            .collect::<Vec<_>>(),
        ["down", "down"]
    );
    w.clear();
    w.masters.down.store(false, Ordering::SeqCst);
    within("a check", w.ports.check()).await;
    assert_eq!(
        w.texts(),
        [
            "fwd admin-ui target_recovered its route answers again",
            "fwd jump-ui target_recovered its route answers again"
        ]
    );
    // A close during a check: no line.
    w.clear();
    w.masters.down.store(true, Ordering::SeqCst);
    let release = held_check(&w);
    let ports = w.ports.clone();
    let checking = tokio::spawn(async move { ports.check().await });
    within("the check", w.masters.at_check.notified()).await;
    within("the close", w.ports.close_all()).await;
    release.send(()).unwrap();
    within("the check", checking).await.unwrap();
    within("a check", w.ports.check()).await;
    assert!(w.texts().is_empty());
}

fn held_check(w: &World) -> oneshot::Sender<()> {
    let (release, held) = oneshot::channel();
    *w.masters.during_check.lock().unwrap() = Some(held);
    release
}

// A check that waits while `meanwhile` runs.
async fn check_around(w: &World, meanwhile: impl Future<Output = ()>) {
    let release = held_check(w);
    let ports = w.ports.clone();
    let checking = tokio::spawn(async move { ports.check().await });
    within("the check", w.masters.at_check.notified()).await;
    meanwhile.await;
    release.send(()).unwrap();
    within("the check", checking).await.unwrap();
}

#[tokio::test]
async fn a_port_of_a_cluster_says_the_text_of_its_cluster_and_the_text_given_wins() {
    let ssh = json!({"name": "admin-ui", "to": "db1.example.com:5433", "host": "bastion1", "localPort": 15435});
    let w = made(clusters(ssh.clone()), Extra::default());
    w.open_all().await;
    w.clear();
    w.masters.down.store(true, Ordering::SeqCst);
    within("a check", w.ports.check()).await;
    assert_eq!(
        w.texts(),
        [
            "fwd admin-ui target_down its route does not answer: if it stays down, run ksproxy reconnect admin-ui or ksproxy start again",
            "fwd cache-ui target_down its cluster k8s-dev is down: run ksproxy reconnect k8s-dev",
        ]
    );
    let extra = Extra {
        gone: Some("its own text".into()),
        ..Extra::default()
    };
    let w = made(clusters(ssh), extra);
    w.open_all().await;
    w.clear();
    w.masters.down.store(true, Ordering::SeqCst);
    within("a check", w.ports.check()).await;
    assert_eq!(
        w.texts(),
        [
            "fwd admin-ui target_down its own text",
            "fwd cache-ui target_down its own text"
        ]
    );
}

#[tokio::test]
async fn a_check_says_nothing_of_a_port_that_a_reconnect_overtook() {
    // The reconnect fails.
    let w = made(first(), Extra::default());
    w.open_all().await;
    w.set(&w.masters.open_again, Some("no"));
    w.masters.down.store(true, Ordering::SeqCst);
    w.clear();
    check_around(&w, async {
        w.reconnect().await;
    })
    .await;
    assert_eq!(w.events(), ["target_reconnect", "target_skipped"]);
    // The reconnect opens it again: the answer of the check is old.
    let w = made(first(), Extra::default());
    w.open_all().await;
    w.masters.down.store(true, Ordering::SeqCst);
    w.clear();
    check_around(&w, async {
        w.reconnect().await;
    })
    .await;
    assert_eq!(w.events(), ["target_reconnect", "target_up"]);
    assert_eq!(w.ports.list()[0]["state"], "up");
    // A skipped port is never asked.
    let w = made(first(), Extra::default());
    w.set(&w.masters.open, Some("no"));
    w.open_all().await;
    within("a check", w.ports.check()).await;
    assert!(!w.masters.calls().iter().any(|call| call.starts_with("check")));
}

#[tokio::test]
async fn each_change_of_a_state_is_told_as_its_line_is_said() {
    let w = made(owners(), Extra::default());
    let states = || w.states.lock().unwrap().clone();
    w.open_all().await;
    assert_eq!(states(), ["up,skipped", "up,up"]);
    w.masters.down.store(true, Ordering::SeqCst);
    within("a check", w.ports.check()).await;
    assert_eq!(states()[2..], ["down,up", "down,down"]);
    within("a check", w.ports.check()).await;
    assert_eq!(states().len(), 4, "no change, nothing told");
    w.masters.down.store(false, Ordering::SeqCst);
    within("a check", w.ports.check()).await;
    assert_eq!(states()[4..], ["up,down", "up,up"]);
    w.reconnect().await;
    assert_eq!(states()[6..], ["skipped,up", "up,up"]);
    w.set(&w.masters.open_again, Some("no"));
    w.reconnect().await;
    assert_eq!(states()[8..], ["skipped,up", "skipped,up"]);
}

#[tokio::test]
async fn a_stop_that_comes_while_taken_is_asked_says_nothing_more() {
    let reason = "port 15433 could not be opened: EADDRINUSE";
    let stopped = Arc::new(AtomicBool::new(false));
    let flag = stopped.clone();
    let taken: Taken = Arc::new(move |_, _| {
        flag.store(true, Ordering::SeqCst);
        Box::pin(ready(Some(reason.to_owned())))
    });
    let extra = Extra {
        taken: Some(taken),
        ..Extra::default()
    };
    let w = made(first(), extra);
    within("the opens", w.ports.open_all(&|| stopped.load(Ordering::SeqCst))).await;
    assert_eq!(w.events(), ["target_opening"]);
    assert!(w.masters.calls().is_empty() && w.listen.listened.lock().unwrap().is_empty());

    // At a reconnect.
    let stop: Arc<std::sync::OnceLock<watch::Sender<bool>>> = Arc::default();
    let sender = stop.clone();
    let taken: Taken = Arc::new(move |_, again| {
        if again {
            sender.get().unwrap().send_replace(true);
        }
        Box::pin(ready(again.then(|| reason.to_owned())))
    });
    let extra = Extra {
        taken: Some(taken),
        ..Extra::default()
    };
    let w = made(first(), extra);
    stop.set(w.stop.clone()).unwrap();
    w.open_all().await;
    w.clear();
    assert_eq!(w.reconnect().await, result("SKIPPED stopped", false));
    assert_eq!(
        w.texts(),
        ["fwd admin-ui target_reconnect the owner asked to connect this port again"]
    );
    assert!(!w.masters.calls().iter().any(|call| call.starts_with("openAgain")));
}

#[tokio::test]
async fn a_port_that_another_project_names_by_a_reconnect_is_skipped_and_its_route_left() {
    let reason: Arc<Mutex<Option<String>>> = Arc::default();
    let asked: Arc<Mutex<Vec<(u16, bool)>>> = Arc::default();
    let (why, seen) = (reason.clone(), asked.clone());
    let taken: Taken = Arc::new(move |port, again| {
        seen.lock().unwrap().push((port, again));
        Box::pin(ready(why.lock().unwrap().clone()))
    });
    let extra = Extra {
        taken: Some(taken),
        ..Extra::default()
    };
    let w = made(first(), extra);
    w.open_all().await;
    let other = "port 15433 is also used by project ops; give each project its own port";
    w.set(&reason, Some(other));
    w.clear();
    assert_eq!(w.reconnect().await, result(&format!("SKIPPED {other}"), false));
    assert_eq!(
        w.texts(),
        [
            "fwd admin-ui target_reconnect the owner asked to connect this port again".to_owned(),
            format!("fwd admin-ui target_skipped {other}"),
        ]
    );
    assert!(!w.masters.calls().iter().any(|call| call.starts_with("openAgain")));
    assert_eq!(w.listen.closed.load(Ordering::SeqCst), 1);
    assert_eq!(*asked.lock().unwrap(), [(15433, false), (15433, true)]);
}

#[tokio::test]
async fn a_reconnect_closes_the_port_and_opens_it_again_one_at_a_time() {
    let w = made(first(), Extra::default());
    w.open_all().await;
    w.clear();
    assert_eq!(w.reconnect().await, result("UP on 127.0.0.1:15433", true));
    assert_eq!(
        w.texts(),
        [
            "fwd admin-ui target_reconnect the owner asked to connect this port again",
            "fwd admin-ui target_up the admin page 127.0.0.1:15433",
        ]
    );
    assert_eq!(w.listen.closed.load(Ordering::SeqCst), 1);
    assert!(
        w.masters
            .calls()
            .contains(&"openAgain bastion1 admin-ui false".to_owned())
    );

    // A second reconnect while one runs; a check passes over the busy port.
    let release = w.listen.hold_next();
    let (ports, stop) = (w.ports.clone(), w.stop.subscribe());
    let running = tokio::spawn(async move { ports.reconnect("admin-ui", stop, None).await });
    within("the listen", w.listen.at_listen.notified()).await;
    assert_eq!(
        w.reconnect().await,
        [
            Message::Error("admin-ui is being connected again already".into()),
            Message::End(false)
        ]
    );
    w.masters.down.store(true, Ordering::SeqCst);
    let checks = |w: &World| w.masters.calls().iter().filter(|c| c.starts_with("check")).count();
    let before = checks(&w);
    within("a check", w.ports.check()).await;
    assert_eq!(checks(&w), before);
    release.send(()).unwrap();
    assert_eq!(
        within("the first", running).await.unwrap(),
        result("UP on 127.0.0.1:15433", true)
    );

    w.set(&w.masters.open_again, Some("the shared connection could not be opened"));
    assert_eq!(
        w.reconnect().await,
        result("SKIPPED the shared connection could not be opened", false)
    );
    let closed = w.listen.closed.load(Ordering::SeqCst);
    w.set(&w.masters.open_again, None);
    w.stop.send_replace(true);
    assert_eq!(w.reconnect().await, result("SKIPPED stopped", false));
    assert_eq!(
        w.listen.closed.load(Ordering::SeqCst),
        closed,
        "a port that is not open closes nothing"
    );
    w.stop.send_replace(false);
    within("the close", w.ports.close_all()).await;
    assert_eq!(w.reconnect().await, result("SKIPPED stopped", false));
}

#[tokio::test]
async fn a_reconnect_that_is_dropped_leaves_the_port_free_for_the_next() {
    let w = made(first(), Extra::default());
    w.open_all().await;
    let _release = w.listen.hold_next();
    {
        let mut running = Box::pin(w.ports.reconnect("admin-ui", w.stop.subscribe(), None));
        tokio::select! {
            _ = &mut running => panic!("it is held"),
            () = w.listen.at_listen.notified() => {}
        }
    }
    assert_eq!(w.reconnect().await, result("UP on 127.0.0.1:15433", true));
    // A name that is no port of this run.
    let none = w.ports.reconnect("nope", w.stop.subscribe(), None).await;
    assert_eq!(none, [Message::End(false)]);
}

// test/portforward-texts.test.js: every fixed reason of a stream stays as it is in what may be shown.
#[test]
fn the_fixed_reasons_of_a_stream_are_shown_as_they_are() {
    for reason in reasons::ALL {
        let text = format!("the forwards of k8s-dev: {reason}");
        assert_eq!(hide_route(&text), text);
    }
}

// A port that another project holds when the run starts: the reason is said, and its route is not opened.
#[tokio::test]
async fn a_port_that_may_not_open_is_skipped_at_the_start() {
    let taken: Taken = Arc::new(|port, _| Box::pin(ready((port == 15433).then(|| "port 15433 is taken".to_owned()))));
    let extra = Extra {
        taken: Some(taken),
        ..Extra::default()
    };
    let w = made(owners(), extra);
    w.open_all().await;
    assert_eq!(w.texts()[1], "fwd admin-ui target_skipped port 15433 is taken");
    assert_eq!(w.ports.count(), 1);
    assert!(!w.masters.calls().iter().any(|call| call.contains("admin-ui")));
}

// A connect that throws closes its own connection only, as in Node.
#[tokio::test]
async fn a_connect_that_panics_closes_its_connection_and_the_port_goes_on() {
    let port = free_port().await;
    let (_, ended) = ends();
    let calls = Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    let connect = connect_with(move || match count.fetch_add(1, Ordering::SeqCst) {
        0 => panic!("made-up fault"),
        _ => Ok(echo(None)),
    });
    let listener = listening(port, 2, connect, ended).await;
    let mut first = connected(port).await;
    closed(&mut first).await;
    let mut second = connected(port).await;
    asked(&mut second, b"x").await;
    within("the close", listener.close()).await;
}

// The sizes go the way that each names: what came from the program that connected, and what went to it.
#[tokio::test]
async fn the_bytes_in_are_what_was_sent_to_the_port_and_the_bytes_out_what_came_back() {
    let port = free_port().await;
    let (seen, ended) = ends();
    let other = Arc::new(Mutex::new(None));
    let keep = other.clone();
    let connect = connect_with(move || {
        let (inner, far) = tokio::io::duplex(64);
        *keep.lock().unwrap() = Some(far);
        let end = Arc::new(EchoEnd {
            reason: Mutex::default(),
            broken: watch::Sender::new(false),
            destroyed: AtomicBool::new(false),
        });
        Ok(Box::new(Echo { inner, end }) as Box<dyn RouteStream>)
    });
    let listener = listening(port, 2, connect, ended).await;
    let mut socket = connected(port).await;
    socket.write_all(b"12345").await.unwrap();
    until("the stream", || other.lock().unwrap().is_some()).await;
    let mut far: DuplexStream = other.lock().unwrap().take().unwrap();
    let mut got = [0; 5];
    within("what was sent", far.read_exact(&mut got)).await.unwrap();
    far.write_all(b"abc").await.unwrap();
    let mut back = [0; 3];
    within("what came back", socket.read_exact(&mut back)).await.unwrap();
    // The close is done once every connection has told its end.
    within("the close", listener.close()).await;
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 1, "close waits for the connections");
    assert_eq!((seen[0].0.bytes_in, seen[0].0.bytes_out), (5, 3));
}

// The route's own words, which may name a host or a path, are not shown.
#[tokio::test]
async fn a_connector_that_fails_gives_a_skipped_line_without_its_words() {
    let w = made(owners(), Extra::default());
    *w.masters.connector.lock().unwrap() = Some("cannot read /home/alice/key for bastion1.example.com".into());
    w.open_all().await;
    let lines = format!("{:?}", w.lines.lock().unwrap());
    assert!(lines.contains("target_skipped"), "{lines}");
    assert!(
        !lines.contains("alice") && !lines.contains("bastion1.example.com"),
        "{lines}"
    );
}

// A reconnect that is dropped while the old port closes leaves no port that says it is up.
#[tokio::test]
async fn a_reconnect_dropped_while_the_old_port_closes_leaves_the_port_skipped() {
    let w = made(owners(), Extra::default());
    w.open_all().await;
    assert_eq!(w.ports.list()[0]["state"], "up");
    let (release, held) = oneshot::channel();
    *w.listen.close_waits.lock().unwrap() = Some(held);
    let mut reconnect = Box::pin(w.ports.reconnect("admin-ui", w.stop.subscribe(), None));
    let waited = tokio::time::timeout(Duration::from_millis(50), &mut reconnect).await;
    assert!(waited.is_err(), "the close is held");
    // Node lists it as up while the old port closes.
    assert_eq!(w.ports.list()[0]["state"], "up");
    drop(reconnect);
    assert_eq!(w.ports.list()[0]["state"], "skipped");
    // The record of the session is told.
    assert_eq!(w.states.lock().unwrap().last().map(String::as_str), Some("skipped,up"));
    drop(release);
}

const NO_DESCRIPTOR: &str = "KSP_TEST_NO_DESCRIPTOR";

// The limit of open files counts for the whole process, so this runs in one of its own.
#[tokio::test]
async fn a_port_with_no_descriptor_for_a_connection_takes_it_once_there_is_one() {
    if std::env::var_os(NO_DESCRIPTOR).is_none() {
        let program = std::env::current_exe().unwrap();
        let name = "owner_ports::tests::a_port_with_no_descriptor_for_a_connection_takes_it_once_there_is_one";
        let mut command = ksp_base::exec::command(program.to_str().unwrap(), &ksp_base::Env::from_process());
        command.args(["--exact", name, "--nocapture"]).env(NO_DESCRIPTOR, "1");
        let output = started::spawn_alone(|| command.stdout(std::process::Stdio::piped()).spawn())
            .unwrap()
            .wait_with_output()
            .unwrap();
        let said = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success() && said.contains("1 passed"), "{said}");
        return;
    }
    let port = free_port().await;
    let (_, ended) = ends();
    let listener = listening(port, 2, echoes(), ended).await;
    // Its descriptor is made before there is no other.
    let client = tokio::net::TcpSocket::new_v4().unwrap();
    // SAFETY: getrlimit writes one rlimit, and setrlimit reads it.
    unsafe {
        let mut limit: libc::rlimit = std::mem::zeroed();
        assert_eq!(libc::getrlimit(libc::RLIMIT_NOFILE, &raw mut limit), 0);
        limit.rlim_cur = limit.rlim_cur.min(256);
        assert_eq!(libc::setrlimit(libc::RLIMIT_NOFILE, &raw const limit), 0);
    }
    let mut held = Vec::new();
    while let Ok(file) = std::fs::File::open("/dev/null") {
        held.push(file);
    }
    let address = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let mut socket = within("a connection", client.connect(address)).await.unwrap();
    socket.write_all(b"x").await.unwrap();
    let mut back = [0; 1];
    let early = tokio::time::timeout(Duration::from_millis(300), socket.read(&mut back)).await;
    // A Mac takes such a connection from the queue and resets it (XNU, as the trick of Node for it does on purpose):
    // what matters there is that the next one is served, with no wake-up of the listener lost.
    let reset = cfg!(target_os = "macos")
        && matches!(&early, Ok(Err(error)) if error.kind() == std::io::ErrorKind::ConnectionReset);
    assert!(reset || early.is_err(), "the connection waits: {early:?}");
    held.clear();
    if reset {
        socket = within("the next connection", TcpStream::connect(address))
            .await
            .unwrap();
        socket.write_all(b"x").await.unwrap();
    }
    within("the answer", socket.read_exact(&mut back)).await.unwrap();
    assert_eq!(&back, b"x");
    within("the close", listener.close()).await;
}

// A port that is picked, freed and only later taken by the program must be none that the system gives to another test
// meanwhile: to a listener of port 0 or to a connection. Those begin at 32768 on Linux and at 49152 on a Mac.
#[tokio::test]
async fn a_port_picked_for_the_program_is_none_that_the_system_hands_out() {
    let picked: Vec<u16> = [free_port().await, free_port().await, free_port().await].to_vec();
    assert!(picked.iter().all(|port| *port < 32768), "{picked:?}");
    assert!(
        picked[0] != picked[1] && picked[1] != picked[2] && picked[0] != picked[2],
        "{picked:?}"
    );
}
