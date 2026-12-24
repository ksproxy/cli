//! The shared connections of the tunnels against a stand-in ssh: the cases of sharedMasters in
//! test/tunnel-stream.test.js, test/tunnel-open.test.js, test/tunnel-run.test.js, test/identity-file.test.js,
//! test/ssh-password-routes.test.js and test/private-files-errors.test.js.

use ksp_base::command::Output;
use ksp_base::password_login::{Found, NotFound};
use ksp_base::rules_id::sha256;
use ksp_base::session::{command_line, pid_alive, pid_gone, signal};
use ksp_base::traits::OwnerTerminal;
use ksp_base::traits::{AskLogin, Askpass, Boxed, PlaceFile, SecretFiles};
use ksp_base::{Object, js, paths};
use ksp_secrets::cleared::Cleared;
use ksp_secrets::terminal::{Console, Keys, Terminal};
use ksp_ssh::master::{Login, master_args};
use ksp_ssh::shared::{
    Access, Again, Connector, MAX_JUMP_CONNECTIONS, MAX_TARGET_JUMP_CONNECTIONS, Opening, Passwords, RUN_FAILED,
    RunEnd, RunOptions, Runner, SharedMasters, TunnelRoute,
};
use ksp_ssh::stream::TunnelStream;
use ksp_ssh::tunnel::{run_args, stream_args};
use std::fs;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::watch;
use tokio::time::sleep;

mod common;
#[path = "common/tunnels.rs"]
mod tunnels;
#[path = "common/world.rs"]
mod world;
use tunnels::{Service, all_gone, last_call, pids, streams};
use world::{Fake, Helper, NAME, Soon, VALUE, helper_process as helper, until};

#[test]
fn relay_process() {
    tunnels::relay_process();
}

#[tokio::test]
async fn helper_process() {
    helper().await;
}

const JUMP1: &str = "ssh -i .ssh/app_key opsuser@192.0.2.10";
const JUMP2: &str = "ssh -i .ssh/key2 -p 2222 user2@192.0.2.20";
const NOT_OPEN: &str = "the shared connection is not open";
const STAYS: &str = "while :; do sleep 0.05; done";

fn ok() -> Opening {
    Opening::default()
}

fn failed(why: &str) -> Opening {
    Opening {
        error: Some(why.into()),
        ..Opening::default()
    }
}

fn closed() -> Opening {
    failed("the shared connections are closed")
}

fn route(host: &str, jumps: &[&str]) -> TunnelRoute {
    TunnelRoute {
        host: host.into(),
        jumps: jumps.iter().map(|jump| (*jump).to_owned()).collect(),
        ..TunnelRoute::default()
    }
}

fn first() -> TunnelRoute {
    route("bastion1", &[])
}

/// The connections of a stand-in ssh. The switches of the stand-in are files: `failing`, `exitwait`, `masterwait`,
/// `held` and `checkonce`.
struct World {
    fake: Fake,
    masters: SharedMasters,
}

impl World {
    fn new(service: Option<&Service>, settings: &[(&str, &str)]) -> Self {
        Self::with(streams(service, settings), None)
    }

    fn with(mut fake: Fake, passwords: Option<Arc<dyn Passwords>>) -> Self {
        for name in ["FAILING", "EXITWAIT", "MASTERWAIT", "HELD", "CHECKONCE"] {
            fake.set(name, &fake.dir.at(&js::lower(name)));
        }
        paths::ensure_dir(&paths::socket_dir(&fake.env).unwrap()).unwrap();
        let masters = SharedMasters::new(fake.env.clone(), passwords);
        World { fake, masters }
    }

    fn switch(&self, name: &str, text: &str) {
        fs::write(self.fake.dir.at(name), text).unwrap();
    }

    fn off(&self, name: &str) {
        fs::remove_file(self.fake.dir.at(name)).unwrap();
    }

    fn is(&self, name: &str, text: &str) -> bool {
        fs::read_to_string(self.fake.dir.at(name)).is_ok_and(|now| now == text)
    }

    fn socket(&self, host: &str) -> String {
        self.masters.socket_for(host).unwrap()
    }

    /// The pid of the process of the connection to bastion1.
    fn pid(&self) -> i32 {
        fs::read_to_string(self.socket("bastion1")).unwrap().parse().unwrap()
    }

    /// What each ssh of a connection did, from `count` on: `check bastion1`, `-M bastion1`.
    fn seen(&self, count: usize) -> Vec<String> {
        let steps = self.fake.steps().into_iter().zip(self.fake.calls());
        let steps = steps.filter(|(step, _)| step != "other");
        let steps = steps.map(|(step, words)| format!("{step} {}", words.last().unwrap()));
        steps.skip(count).collect()
    }

    /// The end of the connection as a crash leaves it: no process and no socket.
    fn kill(&self) -> i32 {
        let pid = self.pid();
        signal(pid, libc::SIGKILL).unwrap();
        fs::remove_file(self.socket("bastion1")).unwrap();
        pid
    }

    fn connector(&self, route: &TunnelRoute) -> Connector {
        self.masters.connector(route, "10.0.0.5:5432").unwrap()
    }

    fn refuses(&self, route: &TunnelRoute, why: &str) {
        assert_eq!(why_not(&self.connector(route)), why);
    }

    fn connects(&self) {
        self.connector(&first()).connect().expect("a stream");
    }
}

fn why_not(connector: &Connector) -> String {
    connector.connect().err().expect("no stream")
}

async fn echoed(connector: &Connector, text: &str) -> String {
    let mut stream = connector.connect().expect("a stream");
    stream.write_all(text.as_bytes()).soon().await.unwrap();
    stream.shutdown().soon().await.unwrap();
    let mut got = String::new();
    stream.read_to_string(&mut got).soon().await.unwrap();
    got
}

async fn drop_all(streams: Vec<TunnelStream>) {
    let handles: Vec<_> = streams.iter().map(TunnelStream::handle).collect();
    drop(streams);
    for handle in handles {
        handle.closed().soon().await;
    }
}

// ---- the connections ----

// The name of the socket: the first 8 hex digits of the SHA-256 of the host. The names are those of Node.
#[tokio::test]
async fn the_socket_is_named_by_a_hash_of_the_host() {
    let fake = streams(None, &[]);
    let masters = SharedMasters::new(fake.env.clone(), None);
    for (host, name) in [
        ("bastion1", "fd65cf69"),
        ("ops@bastion1.example.com", "2ea04bd5"),
        ("192.0.2.10", "6d99cbd0"),
        ("ssh.bücher.example", "5211fe8a"),
        ("Bastion1", "6239293f"),
        ("h", "aaa94026"),
    ] {
        assert_eq!(
            masters.socket_for(host),
            paths::socket_path("tnl", name, &fake.env),
            "{host}"
        );
    }
}

#[tokio::test]
async fn one_connection_per_first_server() {
    let service = Service::echo().soon().await;
    let w = World::new(Some(&service), &[]);
    let socket = w.socket("bastion1");
    let name = socket.strip_prefix(&format!("{}/tnl-", paths::socket_dir(&w.fake.env).unwrap()));
    assert!(name.is_some_and(|name| name.len() == 8 && name.bytes().all(|b| b.is_ascii_hexdigit())));
    let (one, two) = (w.masters.open(&first(), None), w.masters.open(&first(), None));
    assert_eq!((one.soon().await, two.soon().await), (ok(), ok()));
    assert_eq!(w.masters.open(&first(), None).soon().await, ok());
    assert_eq!(
        w.fake.masters(),
        [master_args(&socket, "bastion1", &[], Login::default())]
    );
    assert!(w.masters.check("bastion1").soon().await && w.masters.answers("bastion1").soon().await);
    assert!(!w.masters.check("never-opened").soon().await);

    let connector = w.connector(&first());
    assert_eq!(echoed(&connector, "through it").soon().await, "through it");
    assert_eq!(last_call(&w.fake), stream_args(&socket, &[], "10.0.0.5:5432").unwrap());
    w.masters.close_all().soon().await;
    assert!(fs::metadata(&socket).is_err());
    assert_eq!(why_not(&connector), NOT_OPEN);
    assert!(!w.masters.check("bastion1").soon().await);
}

#[tokio::test]
async fn the_open_goes_on_when_its_caller_waits_no_more() {
    let w = World::new(None, &[]);
    drop(w.masters.open(&first(), None));
    until("the connection", || fs::metadata(w.socket("bastion1")).is_ok()).await;
    assert_eq!(w.masters.open(&first(), None).soon().await, ok());
    assert_eq!(w.fake.masters().len(), 1);
}

#[tokio::test]
async fn a_server_that_fails_stays_failed_and_a_dead_connection_stays_down() {
    let w = World::new(None, &[("FAIL", "badhost")]);
    let bad = route("badhost", &[]);
    for _ in 0..2 {
        assert_eq!(
            w.masters.open(&bad, None).soon().await,
            failed("ssh exited with code 255")
        );
    }
    assert_eq!(w.fake.masters().len(), 1);
    w.refuses(&bad, NOT_OPEN);
    assert!(!w.masters.check("badhost").soon().await);
    assert_eq!(w.masters.open(&first(), None).soon().await, ok());
    let connector = w.connector(&first());
    fs::remove_file(w.socket("bastion1")).unwrap();
    for _ in 0..2 {
        assert!(!w.masters.check("bastion1").soon().await);
        assert_eq!(why_not(&connector), NOT_OPEN);
    }
    assert!(fs::metadata(w.socket("bastion1")).is_err());
}

#[tokio::test]
async fn a_check_that_fails_once_is_undone_by_a_later_one() {
    let service = Service::echo().soon().await;
    let w = World::new(Some(&service), &[]);
    assert_eq!(w.masters.open(&first(), None).soon().await, ok());
    let connector = w.connector(&first());
    // An answer that is only given closes nothing.
    w.switch("checkonce", "");
    assert!(!w.masters.answers("bastion1").soon().await);
    assert_eq!(echoed(&connector, "still").soon().await, "still");
    w.switch("checkonce", "");
    assert!(!w.masters.check("bastion1").soon().await);
    assert_eq!(why_not(&connector), NOT_OPEN);
    assert!(w.masters.check("bastion1").soon().await);
    assert_eq!(echoed(&connector, "back again").soon().await, "back again");
    assert_eq!(w.fake.masters().len(), 1);
}

#[tokio::test]
async fn a_connection_that_never_opened_or_is_closed_is_not_asked() {
    let w = World::new(None, &[("FAIL", "badhost")]);
    assert_eq!(w.masters.open(&first(), None).soon().await, ok());
    assert!(!w.masters.open(&route("badhost", &[]), None).soon().await.is_ok());
    // The stand-in would answer for this socket.
    fs::write(w.socket("badhost"), "").unwrap();
    let before = w.seen(0).len();
    for host in ["badhost", "never-seen"] {
        assert!(!w.masters.check(host).soon().await && !w.masters.answers(host).soon().await);
    }
    assert_eq!(w.seen(before), [""; 0]);
    w.masters.close_all().soon().await;
    fs::write(w.socket("bastion1"), "").unwrap();
    let before = w.seen(0).len();
    assert!(!w.masters.check("bastion1").soon().await && !w.masters.answers("bastion1").soon().await);
    // Nothing opens any more, for a host that was seen or a new one.
    w.masters.socket_for("seen").unwrap();
    for host in ["bastion1", "seen", "brand-new"] {
        assert_eq!(w.masters.open(&route(host, &[]), None).soon().await, closed());
        assert_eq!(
            w.masters.open_again(&route(host, &[]), None, None).soon().await,
            closed()
        );
        w.refuses(&route(host, &[]), NOT_OPEN);
    }
    assert_eq!(w.seen(before), [""; 0]);
}

#[tokio::test]
async fn the_close_stops_a_connection_by_its_pid_when_the_exit_hangs() {
    let w = World::new(None, &[("PROCESS", STAYS)]);
    assert_eq!(w.masters.open(&first(), None).soon().await, ok());
    let (pid, socket) = (w.pid(), w.socket("bastion1"));
    assert!(pid_alive(pid) && command_line(pid).unwrap().contains(&socket));
    w.switch("exitwait", "");
    w.masters.close_all().soon().await;
    assert!(pid_gone(pid) && fs::metadata(&socket).is_err());
}

#[tokio::test]
async fn a_check_that_ends_after_the_close_began_brings_nothing_back() {
    let w = World::new(None, &[]);
    assert_eq!(w.masters.open(&first(), None).soon().await, ok());
    w.switch("held", "hold");
    let masters = w.masters.clone();
    let asking = tokio::spawn(async move { masters.check("bastion1").soon().await });
    until("the check", || w.is("held", "held")).await;
    let closing = w.masters.close_all();
    w.off("held");
    assert!(!asking.soon().await.unwrap());
    w.refuses(&first(), NOT_OPEN);
    closing.soon().await;
}

#[tokio::test]
async fn once_the_close_began_no_connection_gives_a_stream() {
    let service = Service::echo().soon().await;
    let w = World::new(Some(&service), &[]);
    let second = route("bastion2", &[]);
    assert_eq!(w.masters.open(&first(), None).soon().await, ok());
    assert_eq!(w.masters.open(&second, None).soon().await, ok());
    let connector = w.connector(&second);
    assert_eq!(echoed(&connector, "before").soon().await, "before");
    w.switch("exitwait", "");
    let count = w.seen(0).len();
    let closing = tokio::spawn(w.masters.close_all());
    until("the close of the first", || w.seen(count) == ["exit bastion1"]).await;
    // The second is not closed yet.
    assert!(fs::metadata(w.socket("bastion2")).is_ok());
    assert_eq!(why_not(&connector), NOT_OPEN);
    w.refuses(&first(), NOT_OPEN);
    w.off("exitwait");
    closing.soon().await.unwrap();
    assert_eq!(w.seen(count), ["exit bastion1", "exit bastion2"]);
    assert!(fs::metadata(w.socket("bastion2")).is_err());
}

#[tokio::test]
async fn an_open_that_ends_after_the_close_began_is_closed_again() {
    let w = World::new(None, &[("PROCESS", STAYS)]);
    let opening = w.masters.open(&first(), None);
    let closing = w.masters.close_all();
    assert_eq!(opening.soon().await, ok());
    let pid = w.pid();
    w.refuses(&first(), NOT_OPEN);
    closing.soon().await;
    until("its end", || pid_gone(pid)).await;
    assert!(fs::metadata(w.socket("bastion1")).is_err());
}

#[tokio::test]
async fn the_words_of_a_route_are_checked_when_the_connector_is_made() {
    let w = World::new(None, &[]);
    let why = |route: &TunnelRoute, to: &str| w.masters.connector(route, to).err().unwrap();
    assert_eq!(
        why(&route("b", &["ssh h"]), "[::1]:5432"),
        "an IPv6 service address cannot be used with jumps"
    );
    assert_eq!(
        why(&route("b", &[]), "/tmp/hunter2"),
        "the service address must be host:port or [IPv6]:port"
    );
    assert!(why(&route("b", &["ssh h;id"]), "db1:1").contains("is not allowed"));
    let mut forward = route("b", &[]);
    forward.forward = Some("reports".into());
    forward.expect = Some("DB1:5432".into());
    assert_eq!(
        why(&forward, "db2:5432"),
        "its address is not the one of portforward reports"
    );
    assert!(w.masters.connector(&forward, "db1:5432").is_ok());
    assert_eq!(w.fake.calls().len(), 0);
}

#[tokio::test]
async fn at_most_eight_streams_with_jumps_and_six_for_one_target() {
    let service = Service::quiet().soon().await;
    let w = World::new(Some(&service), &[]);
    assert_eq!(w.masters.open(&first(), None).soon().await, ok());
    assert_eq!((MAX_JUMP_CONNECTIONS, MAX_TARGET_JUMP_CONNECTIONS), (8, 6));
    let jumped = route("bastion1", &["ssh u@192.0.2.10"]);
    let (x, y, plain) = (w.connector(&jumped), w.connector(&jumped), w.connector(&first()));
    let target = "at most 6 connections with jumps may be open at once for one target";
    let shared = "at most 8 connections with jumps may be open at once over one shared connection";
    let mut streams: Vec<_> = (0..6).map(|_| x.connect().unwrap()).collect();
    assert_eq!(why_not(&x), target);
    streams.extend((0..2).map(|_| y.connect().unwrap()));
    assert_eq!(why_not(&y), shared);
    // One without jumps is never counted.
    streams.extend((0..3).map(|_| plain.connect().unwrap()));
    until("eleven connections", || service.open() == 11).await;
    drop_all(vec![streams.remove(0)]).soon().await;
    streams.push(x.connect().unwrap());
    assert_eq!((why_not(&x), why_not(&y)), (target.into(), shared.into()));
    until("eleven again", || service.open() == 11).await;
    drop_all(streams).soon().await;
    assert!(y.connect().is_ok());
    w.masters.close_all().soon().await;
}

// A place is free only once the stream is closed: its ssh is gone, and its user ended it.
#[tokio::test]
async fn a_stream_keeps_its_place_until_it_is_closed() {
    let w = World::new(None, &[("STREAM", "exit 0")]);
    assert_eq!(w.masters.open(&first(), None).soon().await, ok());
    let connector = w.connector(&route("bastion1", &["ssh u@192.0.2.10"]));
    let mut streams: Vec<_> = (0..6).map(|_| connector.connect().unwrap()).collect();
    for stream in &mut streams {
        assert_eq!(stream.handle().exited().soon().await, None);
        assert_eq!(stream.read(&mut [0; 8]).soon().await.unwrap(), 0);
    }
    assert!(connector.connect().is_err());
    streams[0].shutdown().soon().await.unwrap();
    streams.push(connector.connect().unwrap());
    assert!(connector.connect().is_err());

    // One that cannot start takes no place.
    let w = World::new(None, &[]);
    assert_eq!(w.masters.open(&first(), None).soon().await, ok());
    fs::remove_file(w.fake.dir.at("ssh")).unwrap();
    let connector = w.connector(&route("bastion1", &["ssh u@192.0.2.10"]));
    let held: Vec<_> = (0..9).map(|_| connector.connect().unwrap()).collect();
    assert!(held[8].handle().exited().soon().await.unwrap().ends_with("ENOENT"));
}

#[tokio::test]
async fn a_socket_path_that_is_too_long_or_taken_is_an_error_before_anything_opens() {
    let mut fake = streams(None, &[]);
    let long = fake.dir.at(&"d".repeat(80));
    fake.env.insert("KSPROXY_STATE_DIR".into(), long);
    let masters = SharedMasters::new(fake.env.clone(), None);
    let why = masters.socket_for("bastion1").unwrap_err();
    assert!(why.starts_with("socket path too long (") && why.ends_with("set KSPROXY_STATE_DIR to a shorter directory"));
    assert_eq!(masters.open(&first(), None).soon().await, failed(&why));
    masters.close_all().soon().await;
    let w = World::new(None, &[]);
    // Two hosts whose hashes begin alike, looked for as in the JavaScript.
    let mut seen = std::collections::HashMap::new();
    let (one, two) = (0..)
        .find_map(|i| {
            let host = format!("h{i}");
            let hash = sha256(host.as_bytes()).unwrap();
            let earlier = seen.insert([hash[0], hash[1], hash[2], hash[3]], host.clone());
            earlier.map(|earlier| (earlier, host))
        })
        .unwrap();
    let why = format!(
        "the shared connections to {one} and {two} would use the same socket; write one of them in another form"
    );
    assert!(w.masters.socket_for(&one).is_ok());
    let taken = route(&two, &[]);
    assert_eq!(w.masters.socket_for(&two), Err(why.clone()));
    assert_eq!(w.masters.open(&taken, None).soon().await, failed(&why));
    assert_eq!(w.masters.open_again(&taken, None, None).soon().await, failed(&why));
    assert_eq!(w.masters.connector(&taken, "db1:1").err(), Some(why.clone()));
    assert_eq!(w.masters.runner(&taken).err(), Some(why));
    assert_eq!(fake.calls().len() + w.fake.calls().len(), 0);
}

#[tokio::test]
async fn the_connection_opens_with_the_fields_of_its_first_open() {
    let w = World::new(None, &[]);
    let key = w.fake.dir.at("key");
    fs::write(&key, "").unwrap();
    let with = TunnelRoute {
        identity_file: Some(key.clone()),
        options: vec!["Port=2222".into()],
        ..first()
    };
    assert_eq!(w.masters.open(&with, None).soon().await, ok());
    assert_eq!(w.masters.open(&first(), None).soon().await, ok());
    assert_eq!(w.masters.open(&route("bastion2", &[]), None).soon().await, ok());
    let login = Login {
        identity_file: Some(&key),
        options: &with.options,
        ..Login::default()
    };
    let want = [
        master_args(&w.socket("bastion1"), "bastion1", &[], login),
        master_args(&w.socket("bastion2"), "bastion2", &[], Login::default()),
    ];
    assert_eq!(w.fake.masters(), want);
    let gone = TunnelRoute {
        identity_file: Some(w.fake.dir.at("gone")),
        ..route("bastion3", &[])
    };
    let why = format!("identity file not found: {}", w.fake.dir.at("gone"));
    assert_eq!(w.masters.open(&gone, None).soon().await, failed(&why));
}

// Node has no such end: here an error on the way can drop them before `close_all`.
#[tokio::test]
async fn connections_that_are_dropped_without_their_close_are_closed() {
    let fake = streams(None, &[("PROCESS", STAYS)]);
    let run = Run::new(None, Ok(("", "")));
    let w = World::with(fake, Some(run.clone()));
    assert_eq!(w.masters.open(&first(), None).soon().await, ok());
    let (pid, socket) = (w.pid(), w.socket("bastion1"));
    let World { fake, masters } = w;
    let copy = masters.clone();
    drop(masters);
    assert!(copy.check("bastion1").soon().await);
    drop(copy);
    until("the end of the connection", || pid_gone(pid)).await;
    until("the end of its socket", || fs::metadata(&socket).is_err()).await;
    assert_eq!(run.told(), ["remove tunnel bastion1"]);
    // What was closed is not closed again: another run can have its socket by then.
    let w = World::with(fake, Some(run.clone()));
    assert_eq!(w.masters.open(&first(), None).soon().await, ok());
    w.masters.close_all().soon().await;
    let count = w.seen(0).len();
    let World { fake, masters } = w;
    drop(masters);
    sleep(Duration::from_millis(200)).await;
    assert_eq!(fake.calls().len(), count);
}

// The next run of the same folder has the same sockets.
#[tokio::test]
async fn connections_that_are_dropped_do_not_end_those_of_the_next_run() {
    let w = World::new(None, &[("PROCESS", STAYS)]);
    assert_eq!(w.masters.open(&first(), None).soon().await, ok());
    let (old, count) = (w.pid(), w.seen(0).len());
    w.switch("exitwait", "");
    let World { fake, masters } = w;
    drop(masters);
    let next = World::with(fake, None);
    let opening = next.masters.open(&first(), None);
    until("the clean-up", || next.seen(count) == ["exit bastion1"]).await;
    sleep(Duration::from_millis(200)).await;
    assert_eq!(next.seen(count), ["exit bastion1"], "the open waits for it");
    next.off("exitwait");
    assert_eq!(opening.soon().await, ok());
    until("the end of the old connection", || pid_gone(old)).await;
    sleep(Duration::from_millis(300)).await;
    assert!(pid_alive(next.pid()) && next.masters.check("bastion1").soon().await);
    next.masters.close_all().soon().await;
}

// ---- the open of a reconnect ----

#[tokio::test]
async fn a_connection_that_answers_is_kept_at_a_reconnect() {
    let w = World::new(None, &[("PROCESS", STAYS)]);
    assert_eq!(w.masters.open(&first(), None).soon().await, ok());
    let (pid, count) = (w.pid(), w.seen(0).len());
    assert_eq!(w.masters.open_again(&first(), None, None).soon().await, ok());
    assert_eq!((w.seen(count), w.pid()), (vec!["check bastion1".to_owned()], pid));
    w.connects();
    // One that a health check found down is open again at once.
    w.switch("checkonce", "");
    assert!(!w.masters.check("bastion1").soon().await);
    w.refuses(&first(), NOT_OPEN);
    let count = w.seen(0).len();
    assert_eq!(w.masters.open_again(&first(), None, None).soon().await, ok());
    assert_eq!(w.seen(count), ["check bastion1"]);
    w.connects();
    w.masters.close_all().soon().await;
}

#[tokio::test]
async fn a_connection_that_does_not_answer_is_closed_by_its_pid_and_opened_again() {
    let w = World::new(None, &[("PROCESS", STAYS)]);
    assert_eq!(w.masters.open(&first(), None).soon().await, ok());
    // The socket is gone, but the process still runs, as one that hangs.
    let old = w.pid();
    fs::remove_file(w.socket("bastion1")).unwrap();
    assert!(!w.masters.check("bastion1").soon().await);
    let count = w.seen(0).len();
    let port = TunnelRoute {
        options: vec!["Port=2222".into()],
        ..first()
    };
    assert_eq!(w.masters.open_again(&port, None, None).soon().await, ok());
    let want = [
        "check bastion1",
        "exit bastion1",
        "exit bastion1",
        "-M bastion1",
        "check bastion1",
    ];
    assert_eq!(w.seen(count), want);
    assert!(pid_gone(old) && pid_alive(w.pid()));
    let last = w.fake.masters().pop().unwrap();
    assert!(last.contains(&"Port=2222".into()) && last.contains(&"BatchMode=yes".into()));
    assert_eq!(w.masters.open(&first(), None).soon().await, ok());
    w.connects();
    assert!(w.masters.check("bastion1").soon().await);
    w.masters.close_all().soon().await;
}

#[tokio::test]
async fn two_reconnects_at_once_share_one_open() {
    let w = World::new(None, &[("PROCESS", STAYS)]);
    w.masters.open(&first(), None).soon().await;
    w.kill();
    let count = w.seen(0).len();
    let (one, two) = (
        w.masters.open_again(&first(), None, None),
        w.masters.open_again(&first(), None, None),
    );
    let three = w.masters.open(&first(), None);
    assert_eq!(
        (one.soon().await, two.soon().await, three.soon().await),
        (ok(), ok(), ok())
    );
    let masters = w.seen(count).into_iter().filter(|step| step.starts_with("-M"));
    assert_eq!(masters.count(), 1);
    // Once that open ended, a call checks again.
    let count = w.seen(0).len();
    assert_eq!(w.masters.open_again(&first(), None, None).soon().await, ok());
    assert_eq!(w.seen(count), ["check bastion1"]);
    w.masters.close_all().soon().await;
}

#[tokio::test]
async fn a_first_server_that_failed_is_opened_at_a_reconnect() {
    let w = World::new(None, &[]);
    w.switch("failing", "");
    let why = failed("ssh exited with code 255");
    assert_eq!(w.masters.open(&first(), None).soon().await, why);
    let count = w.seen(0).len();
    assert_eq!(w.masters.open_again(&first(), None, None).soon().await, why);
    // No check and no close of a connection that never opened: the exit is the one before the -M.
    assert_eq!(w.seen(count), ["exit bastion1", "-M bastion1"]);
    assert_eq!(w.masters.open(&first(), None).soon().await, why);
    w.refuses(&first(), NOT_OPEN);
    w.off("failing");
    let count = w.seen(0).len();
    assert_eq!(w.masters.open_again(&first(), None, None).soon().await, ok());
    assert_eq!(w.seen(count), ["exit bastion1", "-M bastion1", "check bastion1"]);
    w.connects();
    // One that was never opened is opened as by `open`.
    assert_eq!(
        w.masters.open_again(&route("bastion2", &[]), None, None).soon().await,
        ok()
    );
}

#[tokio::test]
async fn a_close_during_a_reconnect_opens_nothing_new_and_waits_for_it() {
    let w = World::new(None, &[("PROCESS", STAYS)]);
    w.masters.open(&first(), None).soon().await;
    let old = w.kill();
    w.switch("exitwait", "");
    let count = w.seen(0).len();
    let again = w.masters.open_again(&first(), None, None);
    until("the exit", || w.seen(count).contains(&"exit bastion1".into())).await;
    let closing = tokio::spawn(w.masters.close_all());
    sleep(Duration::from_millis(100)).await;
    assert!(!closing.is_finished());
    w.off("exitwait");
    assert_eq!(again.soon().await, closed());
    closing.soon().await.unwrap();
    assert!(!w.seen(count).iter().any(|step| step.starts_with("-M")));
    until("the end of the old connection", || pid_gone(old)).await;
}

#[tokio::test]
async fn a_stop_during_a_reconnect_opens_nothing_new() {
    let w = World::new(None, &[("PROCESS", STAYS)]);
    w.masters.open(&first(), None).soon().await;
    w.kill();
    w.switch("exitwait", "");
    let count = w.seen(0).len();
    let (send, stop) = watch::channel(false);
    let again = w.masters.open_again(&first(), Some(stop), None);
    until("the exit", || w.seen(count).contains(&"exit bastion1".into())).await;
    send.send_replace(true);
    w.off("exitwait");
    assert_eq!(again.soon().await, closed());
    assert_eq!(w.seen(count), ["check bastion1", "exit bastion1"]);
    w.refuses(&first(), NOT_OPEN);
    // A stop during the -M ends that ssh at once.
    w.switch("masterwait", "");
    let (send, stop) = watch::channel(false);
    let again = w.masters.open_again(&first(), Some(stop), None);
    until("the -M", || pids(&w.fake).len() == 1).await;
    let begun = Instant::now();
    send.send_replace(true);
    assert_eq!(again.soon().await, failed("stopped"));
    assert!(begun.elapsed() < Duration::from_secs(3) && all_gone(&w.fake));
    w.off("masterwait");
    let (_send, stop) = watch::channel(false);
    assert_eq!(w.masters.open_again(&first(), Some(stop), None).soon().await, ok());
    w.masters.close_all().soon().await;
}

#[tokio::test]
async fn a_close_during_the_check_of_a_reconnect_keeps_it_closed() {
    let w = World::new(None, &[("PROCESS", STAYS)]);
    w.masters.open(&first(), None).soon().await;
    w.switch("held", "hold");
    let again = w.masters.open_again(&first(), None, None);
    until("the check", || w.is("held", "held")).await;
    let closing = w.masters.close_all();
    w.off("held");
    assert_eq!(again.soon().await, closed());
    closing.soon().await;
    w.refuses(&first(), NOT_OPEN);
}

#[tokio::test]
async fn a_check_that_began_before_a_reconnect_does_not_undo_it() {
    let w = World::new(None, &[("PROCESS", STAYS)]);
    w.masters.open(&first(), None).soon().await;
    w.kill();
    w.switch("held", "hold");
    let masters = w.masters.clone();
    let slow = tokio::spawn(async move { masters.check("bastion1").soon().await });
    until("the check", || w.is("held", "held")).await;
    assert_eq!(w.masters.open_again(&first(), None, None).soon().await, ok());
    w.off("held");
    assert!(slow.soon().await.unwrap(), "it gives what the reconnect left");
    w.connects();
    w.masters.close_all().soon().await;
}

// The same when the reconnect kept the connection, as it answers again.
#[tokio::test]
async fn a_check_that_began_before_a_reconnect_does_not_undo_a_kept_connection() {
    let w = World::new(None, &[]);
    w.masters.open(&first(), None).soon().await;
    let (socket, aside) = (w.socket("bastion1"), w.fake.dir.at("aside"));
    fs::rename(&socket, &aside).unwrap();
    w.switch("held", "hold");
    let masters = w.masters.clone();
    let slow = tokio::spawn(async move { masters.check("bastion1").soon().await });
    until("the check", || w.is("held", "held")).await;
    fs::rename(&aside, &socket).unwrap();
    // The stand-in waits only for the first check, and writes nothing into the file for this one.
    let again = w.masters.open_again(&first(), None, None);
    let count = w.fake.masters().len();
    assert_eq!((again.soon().await, w.fake.masters().len()), (ok(), count));
    w.off("held");
    assert!(slow.soon().await.unwrap());
    w.connects();
}

#[tokio::test]
async fn a_close_waits_for_the_ssh_of_a_reconnect_and_closes_what_it_made() {
    let w = World::new(None, &[("PROCESS", STAYS)]);
    w.masters.open(&first(), None).soon().await;
    w.kill();
    w.switch("masterwait", "");
    let count = w.seen(0).len();
    let again = w.masters.open_again(&first(), None, None);
    until("the -M", || w.seen(count).contains(&"-M bastion1".into())).await;
    let closing = tokio::spawn(w.masters.close_all());
    sleep(Duration::from_millis(200)).await;
    assert!(!closing.is_finished());
    w.off("masterwait");
    assert_eq!(again.soon().await, ok());
    closing.soon().await.unwrap();
    assert_eq!(w.seen(count).pop().unwrap(), "exit bastion1");
    assert!(fs::metadata(w.socket("bastion1")).is_err() && all_gone(&w.fake));
}

// ---- the runs ----

/// Gives its input back after its words; `hold` waits, and `fail`, `flood` and `loud` do what they say.
const CLIENT: &str = r#"input=$(cat)
case "$last" in
  *hold) while :; do sleep 0.05; done ;;
  *fail) echo 'it failed' >&2; exit 3 ;;
  *flood) exec yes ;;
  *endless) trap 'echo TERM; exit 0' TERM; echo start; sleep 60 & wait; exit 0 ;;
esac
printf '%s' "$input""#;

fn words(last: &str) -> Vec<String> {
    vec!["client".into(), last.into()]
}

fn limits(input: Option<&str>) -> RunOptions {
    RunOptions {
        input: input.map(|input| input.as_bytes().to_vec()),
        timeout: Duration::from_secs(10),
        max_bytes: 65536,
        stop: None,
        kill_at_limit: false,
    }
}

async fn runs(settings: &[(&str, &str)]) -> World {
    let mut all = vec![("STREAM", CLIENT)];
    all.extend(settings);
    let w = World::new(None, &all);
    assert_eq!(w.masters.open(&first(), None).soon().await, ok());
    w
}

fn runner(w: &World, jumps: &[&str]) -> Runner {
    w.masters.runner(&route("bastion1", jumps)).unwrap()
}

async fn run(runner: &Runner, last: &str, options: RunOptions) -> RunEnd {
    let words = words(last);
    runner
        .run(&words, options)
        .expect("a run")
        .soon()
        .await
        .expect("its end")
}

fn refused(runner: &Runner) -> String {
    let refused = runner.run(&words("x"), limits(None)).err();
    refused.expect("no run")
}

/// A run that waits until it is stopped.
struct Holding {
    stop: watch::Sender<bool>,
    done: tokio::task::JoinHandle<std::io::Result<RunEnd>>,
}

fn holding(runner: &Runner) -> Holding {
    let (stop, stops) = watch::channel(false);
    let options = RunOptions {
        stop: Some(stops),
        ..limits(None)
    };
    Holding {
        stop,
        done: tokio::spawn(runner.run(&words("hold"), options).expect("a run")),
    }
}

impl Holding {
    async fn end(self) -> RunEnd {
        self.stop.send_replace(true);
        self.done.soon().await.unwrap().unwrap()
    }
}

#[tokio::test]
async fn a_run_gives_the_result_of_the_client_and_its_text_is_on_no_command_line() {
    let w = runs(&[]).soon().await;
    let statement = "select 'a; $(id) `id` \"b\"' from t\n.shell id";
    for jumps in [&[][..], &[JUMP1], &[JUMP1, JUMP2]] {
        let got = run(&runner(&w, jumps), "stdin", limits(Some(statement))).soon().await;
        let want = Output {
            exit_code: Some(0),
            stdout: statement.into(),
            ..Output::default()
        };
        assert!(got.reason.is_none() && got.result == want, "{got:?}");
        let jumps: Vec<String> = jumps.iter().map(|jump| (*jump).to_owned()).collect();
        let args = run_args(&w.socket("bastion1"), &jumps, &words("stdin")).unwrap();
        assert_eq!(last_call(&w.fake), args);
    }
    let log = fs::read_to_string(w.fake.dir.at("log")).unwrap();
    for part in ["select", "shell", "$(id)", "from t"] {
        assert!(!log.contains(part));
    }
    // Without input the client reads the end of the file at once.
    assert_eq!(
        run(&runner(&w, &[]), "stdin", limits(None)).soon().await.result.stdout,
        ""
    );
}

#[tokio::test]
async fn a_run_gets_the_environment_of_a_stream() {
    let mut fake = streams(None, &[("STREAM", "env; exit 0")]);
    fake.env.insert("PGPASSWORD".into(), "hunter2".into());
    let w = World::with(fake, None);
    w.masters.open(&first(), None).soon().await;
    let got = run(&runner(&w, &[]), "x", limits(None)).soon().await.result.stdout;
    let mut names: Vec<&str> = got.lines().filter_map(|line| Some(line.split_once('=')?.0)).collect();
    names.retain(|name| !name.starts_with("KSPROXY_"));
    let known = [
        "PATH", "HOME", "LANG", "LC_ALL", "TMPDIR", "PWD", "OLDPWD", "SHLVL", "_",
    ];
    assert!(
        names.contains(&"PATH") && names.iter().all(|name| known.contains(name)),
        "{names:?}"
    );
    assert!(got.contains("KSPROXY_FAKE_STREAM=") && !got.contains("hunter2"));
}

#[tokio::test]
async fn a_run_is_refused_before_anything_starts() {
    let w = runs(&[("FAIL", "badhost")]).soon().await;
    let one = runner(&w, &[JUMP1]);
    let before = w.fake.calls().len();
    for (words, why) in [
        (
            vec!["client".to_owned(), "a b".into()],
            "every word of a command on a server must be plain",
        ),
        (
            vec!["client".to_owned(), "x;id".into()],
            "every word of a command on a server must be plain",
        ),
        (vec![], "a command on a server needs at least one word"),
    ] {
        assert!(one.run(&words, limits(None)).err().unwrap().starts_with(why));
    }
    assert_eq!(w.fake.calls().len(), before);
    // Without its connection: one that failed, one that was never opened, one whose check failed, one that is closed.
    w.masters.open(&route("badhost", &[]), None).soon().await;
    for host in ["badhost", "never"] {
        assert_eq!(refused(&w.masters.runner(&route(host, &[])).unwrap()), NOT_OPEN);
    }
    assert_eq!(run(&one, "x", limits(None)).soon().await.result.exit_code, Some(0));
    w.switch("checkonce", "");
    assert!(!w.masters.check("bastion1").soon().await);
    assert_eq!(refused(&one), NOT_OPEN);
    assert!(w.masters.check("bastion1").soon().await);
    w.masters.close_all().soon().await;
    assert_eq!(refused(&one), NOT_OPEN);
}

#[tokio::test]
async fn one_target_holds_at_most_six_runs() {
    let w = runs(&[]).soon().await;
    let (x, y) = (runner(&w, &[]), runner(&w, &[]));
    let mut held: Vec<Holding> = (0..6).map(|_| holding(&x)).collect();
    let target = "at most 6 runs may be open at once for one target";
    assert_eq!(refused(&x), target);
    held.push(holding(&y));
    until("seven runs", || pids(&w.fake).len() == 7).await;
    let ended = held.remove(0).end().soon().await;
    assert!(ended.result.timed_out && ended.reason.is_none());
    held.push(holding(&x));
    assert_eq!(refused(&x), target);
    for one in held {
        one.end().soon().await;
    }
    until("the end of every run", || all_gone(&w.fake)).await;
    assert_eq!(run(&x, "x", limits(None)).soon().await.result.exit_code, Some(0));
    // One that is given up ends too, and gives its place back; so does one that is never awaited.
    let given_up = holding(&x);
    until("the run", || pids(&w.fake).iter().any(|pid| pid_alive(*pid))).await;
    given_up.done.abort();
    until("its end", || all_gone(&w.fake)).await;
    for _ in 0..7 {
        drop(x.run(&words("x"), limits(None)).unwrap());
    }
}

#[tokio::test]
async fn runs_and_streams_with_jumps_share_the_places() {
    let w = runs(&[]).soon().await;
    let (a, b) = (runner(&w, &[]), runner(&w, &[JUMP1]));
    // A stream of this world reads its input to the end, so it waits as well.
    let connector = w.connector(&route("bastion1", &[JUMP1]));
    let plain = w.connector(&first());
    let mut held: Vec<Holding> = (0..3).flat_map(|_| [holding(&a), holding(&b)]).collect();
    let mut streams = vec![connector.connect().unwrap(), connector.connect().unwrap()];
    let shared = "at most 8 runs and connections with jumps may be open at once over one shared connection";
    assert_eq!((refused(&a), refused(&b)), (shared.into(), shared.into()));
    assert!(why_not(&connector).starts_with("at most 8 connections with jumps"));
    let free = plain.connect().unwrap();
    until("nine programs", || pids(&w.fake).len() == 9).await;
    drop_all(vec![streams.remove(0)]).soon().await;
    held.push(holding(&a));
    assert_eq!(refused(&b), shared);
    held.remove(0).end().soon().await;
    streams.push(connector.connect().unwrap());
    assert!(connector.connect().is_err());
    for one in held {
        one.end().soon().await;
    }
    streams.push(free);
    drop_all(streams).soon().await;
    w.masters.close_all().soon().await;
}

#[tokio::test]
async fn a_run_without_its_working_folder_fails_and_gives_its_place_back() {
    let w = runs(&[]).soon().await;
    let one = runner(&w, &[]);
    w.switch("run", "not a folder");
    for _ in 0..7 {
        assert!(one.run(&words("x"), limits(None)).unwrap().soon().await.is_err());
    }
    w.off("run");
    assert_eq!(run(&one, "x", limits(None)).soon().await.result.exit_code, Some(0));
}

#[tokio::test]
async fn an_ssh_that_fails_on_the_route_gives_its_text_as_the_reason_only() {
    let text = "ssh: connect to host 192.0.2.10 port 22: Connection refused";
    for (script, reason) in [
        (format!("say '{text}'; exit 255"), text),
        ("exit 255".into(), "ssh exited with code 255"),
    ] {
        let w = runs(&[("STREAM", &script)]).soon().await;
        let got = run(&runner(&w, &[JUMP1]), "x", limits(Some("select 1"))).soon().await;
        assert_eq!(got.reason.as_deref(), Some(reason));
        let Output {
            exit_code,
            stdout,
            stderr,
            ..
        } = got.result;
        assert_eq!(
            (exit_code, stdout.as_str(), stderr.as_str()),
            (Some(255), "", RUN_FAILED)
        );
    }
    for part in ["192.0.2.10", "opsuser", "app_key", "bastion1"] {
        assert!(!RUN_FAILED.contains(part));
    }
    let w = runs(&[]).soon().await;
    fs::remove_file(w.socket("bastion1")).unwrap();
    let lost = run(&runner(&w, &[]), "x", limits(None)).soon().await;
    assert!(lost.reason.unwrap().starts_with("Control socket connect(") && lost.result.stderr == RUN_FAILED);
}

#[tokio::test]
async fn a_run_that_is_stopped_gives_the_fixed_text_and_no_reason() {
    let text = "ssh: connect to host 192.0.2.10 port 22: Operation timed out";
    let stall = format!("trap 'exit 255' TERM; say '{text}'; : > \"$socket.said\"; while :; do sleep 0.05; done");
    let w = runs(&[("STREAM", &stall)]).soon().await;
    let one = runner(&w, &[JUMP1]);
    let late = RunOptions {
        timeout: Duration::from_millis(1000),
        ..limits(None)
    };
    let got = run(&one, "x", late).soon().await;
    assert_eq!(
        (got.result.timed_out, got.result.exit_code, got.reason),
        (true, Some(255), None)
    );
    assert_eq!(got.result.stderr, RUN_FAILED);
    let said = format!("{}.said", w.socket("bastion1"));
    fs::remove_file(&said).unwrap();
    let held = holding(&one);
    until("the text", || fs::metadata(&said).is_ok()).await;
    let got = held.end().soon().await;
    assert_eq!(
        (got.result.timed_out, got.result.exit_code, got.reason),
        (true, None, None)
    );
    assert_eq!(got.result.stderr, RUN_FAILED);
    until("the end of both", || all_gone(&w.fake)).await;
}

#[tokio::test]
async fn a_client_that_fails_a_time_limit_and_the_output_limit() {
    let w = runs(&[]).soon().await;
    let one = runner(&w, &[JUMP1]);
    let got = run(&one, "fail", limits(None)).soon().await;
    assert_eq!(
        (got.result.exit_code, got.result.stderr.as_str(), got.reason),
        (Some(3), "it failed\n", None)
    );
    let short = RunOptions {
        timeout: Duration::from_millis(300),
        ..limits(None)
    };
    let got = run(&one, "hold", short).soon().await;
    assert!(got.result.timed_out && got.reason.is_none());
    let small = RunOptions {
        max_bytes: 1000,
        ..limits(None)
    };
    let got = run(&one, "flood", small).soon().await;
    assert!(got.result.truncated && got.result.stdout.len() == 1000 && got.reason.is_none());
    until("the end of every run", || all_gone(&w.fake)).await;
}

// ---- the saved passwords and the keys from a source ----

/// The memory of a run that knows one problem.
struct Remembers(Option<&'static str>);

impl Askpass for Remembers {
    fn login(&self, _: &str, _: &str, _: &str, _: bool) -> Result<Box<dyn AskLogin>, String> {
        Err("the ssh helper is closed".into())
    }
    fn problem(&self, _: &Object, reconnect: bool) -> Option<String> {
        self.0.filter(|_| !reconnect).map(str::to_owned)
    }
    fn worked(&self, _: &Object) {}
    fn failed(&self, _: &Object) {}
}

type Answer = Result<(&'static str, &'static str), (&'static str, bool)>;

/// What a run gives to the connections.
struct Run {
    askpass: Option<Arc<dyn Askpass>>,
    answer: Mutex<Answer>,
    files: Option<Arc<dyn SecretFiles>>,
    stopped: AtomicBool,
    /// What was asked, said, remembered and removed.
    told: Arc<Mutex<Vec<String>>>,
    on_lookup: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    /// The call that panics, once.
    fault: Mutex<Option<&'static str>>,
}

impl Run {
    fn new(askpass: Option<Arc<dyn Askpass>>, answer: Answer) -> Arc<Self> {
        let told: Arc<Mutex<Vec<String>>> = Arc::default();
        let files = Files {
            folder: "/no/folder".into(),
            fails: true,
            told: told.clone(),
            faulty: Arc::default(),
        };
        Arc::new(Run {
            askpass,
            answer: Mutex::new(answer),
            files: Some(Arc::new(files)),
            told,
            stopped: AtomicBool::new(false),
            on_lookup: Mutex::default(),
            fault: Mutex::default(),
        })
    }

    fn with_files(mut files: Files, answer: Answer) -> Arc<Self> {
        let mut run = Arc::into_inner(Run::new(None, answer)).unwrap();
        files.told = run.told.clone();
        run.files = Some(Arc::new(files));
        Arc::new(run)
    }

    fn fault(&self, here: &str) {
        let hit = {
            let mut fault = self.fault.lock().unwrap();
            fault.take_if(|fault| *fault == here).is_some()
        };
        assert!(!hit, "a planted fault in {here}");
    }

    fn tell(&self, what: String) {
        self.told.lock().unwrap().push(what);
    }

    fn told(&self) -> Vec<String> {
        std::mem::take(&mut self.told.lock().unwrap())
    }

    fn again(self: &Arc<Self>) -> Option<Again> {
        Some(Again {
            access: self.clone(),
            name: Some("the tunnel of a".into()),
        })
    }
}

impl Access for Run {
    fn lookup<'a>(&'a self, name: &'a str, label: &'a str) -> Boxed<'a, Result<Found, NotFound>> {
        self.tell(format!("lookup {name} for {label}"));
        if let Some(work) = self.on_lookup.lock().unwrap().take() {
            work();
        }
        let answer = *self.answer.lock().unwrap();
        Box::pin(async move {
            answer
                .map(|(value, from)| Found {
                    value: value.into(),
                    from: from.into(),
                })
                .map_err(|(error, unasked)| NotFound {
                    error: error.into(),
                    unasked,
                })
        })
    }

    fn say(&self, line: &str, label: &str) {
        self.fault("say");
        self.tell(format!("say {line} ({label})"));
    }
}

impl Passwords for Run {
    fn askpass(&self) -> Option<Arc<dyn Askpass>> {
        self.fault("askpass");
        self.askpass.clone()
    }

    fn remember<'a>(&'a self, names: &'a [String]) -> Boxed<'a, ()> {
        Box::pin(async move {
            self.fault("remember");
            self.tell(format!("remember {}", names.join(",")));
        })
    }

    fn stopped(&self) -> bool {
        self.stopped.load(Ordering::SeqCst)
    }

    fn private_files(&self) -> Option<Arc<dyn SecretFiles>> {
        self.files.clone()
    }
}

const NOT_LOOKED_UP: &str = "WEB1_PASSWORD was not looked up for this connection";
const NOT_SET: &str = "WEB1_PASSWORD is not set";

fn with_password() -> TunnelRoute {
    TunnelRoute {
        password_env: Some(NAME.into()),
        ..first()
    }
}

#[tokio::test]
async fn a_route_with_a_saved_password_opens_nothing_without_the_helper_or_the_value() {
    let bare = World::new(None, &[]);
    assert_eq!(
        bare.masters.open(&with_password(), None).soon().await,
        failed(NOT_LOOKED_UP)
    );
    let run = Run::new(None, Ok((VALUE, "env")));
    let w = World::with(streams(None, &[]), Some(run.clone()));
    assert_eq!(
        w.masters.open(&with_password(), None).soon().await,
        failed(NOT_LOOKED_UP)
    );
    assert_eq!(run.told(), ["remove tunnel bastion1"]);

    let run = Run::new(Some(Arc::new(Remembers(None))), Err((NOT_SET, false)));
    let w = World::with(streams(None, &[]), Some(run.clone()));
    let label = Some("the tunnel of a");
    assert_eq!(w.masters.open(&with_password(), label).soon().await, failed(NOT_SET));
    let removed = "remove tunnel bastion1";
    assert_eq!(run.told(), ["lookup WEB1_PASSWORD for the tunnel of a", removed]);
    // A reconnect without its own lookup, then with one that finds nothing.
    assert_eq!(
        w.masters.open_again(&with_password(), None, None).soon().await,
        failed(NOT_LOOKED_UP)
    );
    assert_eq!(
        w.masters.open_again(&with_password(), None, run.again()).soon().await,
        failed(NOT_SET)
    );
    assert_eq!(
        run.told(),
        [removed, "lookup WEB1_PASSWORD for the tunnel of a", removed]
    );
    // A stop of the run, after the value came; a helper that is closed. At a reconnect only its own stop counts.
    *run.answer.lock().unwrap() = Ok((VALUE, "env"));
    run.stopped.store(true, Ordering::SeqCst);
    let mut named = route("bastion2", &[]);
    named.password_env = Some(NAME.into());
    named.forward = Some("reports".into());
    assert_eq!(w.masters.open(&named, None).soon().await, failed("stopped"));
    assert_eq!(run.told()[0], "lookup WEB1_PASSWORD for portforward reports");
    let closed = Opening {
        from: Some("env".into()),
        ..failed("the ssh helper is closed")
    };
    let again = Again {
        access: run.clone(),
        name: None,
    };
    assert_eq!(w.masters.open_again(&named, None, Some(again)).soon().await, closed);
    assert_eq!(run.told()[0], "lookup WEB1_PASSWORD for a tunnel");
    assert_eq!(w.fake.masters().len() + bare.fake.masters().len(), 0);
}

/// A world whose ssh asks for the password, with the helper of a run.
fn asking(answer: Answer) -> (World, Arc<Run>, Arc<Helper>) {
    let mut fake = streams(None, &[]);
    let helper = Arc::new(Helper::new(&mut fake, None));
    fake.set("ASK", "password");
    let run = Run::new(Some(helper.clone()), answer);
    (World::with(fake, Some(run.clone())), run, helper)
}

#[tokio::test]
async fn a_right_password_is_remembered_at_the_begin_and_a_refused_one_says_its_way_out() {
    let (w, run, helper) = asking(Ok((VALUE, "store")));
    let from = |from: &str| Opening {
        from: Some(from.into()),
        ..ok()
    };
    let label = Some("the tunnel of a");
    let removed = "remove tunnel bastion1";
    assert_eq!(w.masters.open(&with_password(), label).soon().await, from("store"));
    let looked = "lookup WEB1_PASSWORD for the tunnel of a";
    assert_eq!(run.told(), [looked, "remember WEB1_PASSWORD"]);
    assert_eq!(helper.told(), ["worked the tunnel of a"]);
    // At a reconnect nothing is remembered.
    fs::remove_file(w.socket("bastion1")).unwrap();
    *run.answer.lock().unwrap() = Ok((VALUE, "env"));
    assert_eq!(
        w.masters.open_again(&with_password(), None, run.again()).soon().await,
        from("env")
    );
    assert_eq!(run.told(), [looked]);
    // A refused value: the way out goes with where it came from.
    *run.answer.lock().unwrap() = Ok(("wrong horse 17", "env"));
    fs::remove_file(w.socket("bastion1")).unwrap();
    let refused = w.masters.open_again(&with_password(), None, run.again()).soon().await;
    assert_eq!(
        (refused.gave_secret.as_deref(), refused.from.as_deref()),
        (Some(NAME), Some("env"))
    );
    let way_out = "say WEB1_PASSWORD came from the variable WEB1_PASSWORD: change it and start again (the tunnel of a)";
    assert_eq!(run.told(), [looked, way_out, removed]);
    // A server that lets the key in: the value was not needed.
    w.fake.dir.script("ask", "");
    let mut other = with_password();
    other.host = "bastion2".into();
    let unused = w.masters.open(&other, label).soon().await;
    assert_eq!((unused.is_ok(), unused.unused_secrets), (true, vec![NAME.to_owned()]));
    let not_needed = "say the tunnel of a: WEB1_PASSWORD was not needed: ssh logged in without it (the tunnel of a)";
    assert_eq!(run.told(), [looked, not_needed]);
    w.masters.close_all().soon().await;
    assert_eq!(run.told(), [removed, "remove tunnel bastion2"]);
    let log = fs::read_to_string(w.fake.dir.at("log")).unwrap();
    assert!(!log.contains(VALUE) && !log.contains("wrong horse 17"));
}

#[tokio::test]
async fn without_the_value_a_route_with_a_key_opens_with_the_key_alone() {
    let (w, run, _helper) = asking(Err((NOT_SET, true)));
    let key = w.fake.dir.at("key");
    fs::write(&key, "").unwrap();
    // The server takes the key: no password is asked.
    w.fake.dir.script("ask", "");
    let with_key = TunnelRoute {
        identity_file: Some(key),
        ..with_password()
    };
    let batch = |w: &World| {
        let last = w.fake.masters().pop().unwrap();
        last.contains(&"BatchMode=yes".into()) && !last.contains(&"BatchMode=no".into())
    };
    // A begin that could not ask.
    assert_eq!(w.masters.open(&with_key, None).soon().await, ok());
    assert!(batch(&w));
    // A reconnect whose lookup asked and got nothing.
    *run.answer.lock().unwrap() = Err((NOT_SET, false));
    fs::remove_file(w.socket("bastion1")).unwrap();
    assert_eq!(w.masters.open_again(&with_key, None, run.again()).soon().await, ok());
    assert!(batch(&w));
    fs::remove_file(w.socket("bastion1")).unwrap();
    w.switch("failing", "");
    let why = "ssh exited with code 255; the key alone was tried: WEB1_PASSWORD is not set";
    assert_eq!(
        w.masters.open_again(&with_key, None, run.again()).soon().await,
        failed(why)
    );
    // A question that was answered with nothing is no reason to try the key alone.
    let count = w.fake.masters().len();
    let other = TunnelRoute {
        host: "bastion2".into(),
        ..with_key
    };
    assert_eq!(w.masters.open(&other, None).soon().await, failed(NOT_SET));
    assert_eq!(w.fake.masters().len(), count);
}

/// Private files that are written into a folder.
struct Files {
    folder: String,
    fails: bool,
    told: Arc<Mutex<Vec<String>>>,
    faulty: Arc<AtomicBool>,
}

impl SecretFiles for Files {
    fn place<'a>(&'a self, file: PlaceFile<'a>) -> Boxed<'a, Result<String, String>> {
        Box::pin(async move {
            if self.fails {
                return Err("K is empty".into());
            }
            assert_eq!((file.key, file.value), ("tunnel.identityFile", "secret K"));
            assert_eq!(file.target, "tunnel bastion1");
            let made = format!("{}/private-key", self.folder);
            fs::write(&made, &file.secrets["secret K"]).unwrap();
            Ok(made)
        })
    }
    fn hide(&self, text: &str) -> String {
        text.replace(&self.folder, "[secret K]")
    }
    fn paths(&self) -> Vec<String> {
        Vec::new()
    }
    fn remove_target(&self, target: &str) -> bool {
        self.told.lock().unwrap().push(format!("remove {target}"));
        assert!(!self.faulty.load(Ordering::SeqCst), "a planted fault in remove_target");
        fs::remove_file(format!("{}/private-key", self.folder)).is_ok()
    }
}

fn files(fake: &Fake, fails: bool) -> Files {
    Files {
        folder: fake.dir.path.clone(),
        fails,
        told: Arc::default(),
        faulty: Arc::default(),
    }
}

fn key_from_source() -> TunnelRoute {
    TunnelRoute {
        identity_file: Some("secret K".into()),
        ..first()
    }
}

#[tokio::test]
async fn a_key_from_a_source_opens_nothing_without_its_value() {
    let not_looked_up = "K was not looked up for this connection";
    let bare = World::new(None, &[]);
    assert_eq!(
        bare.masters.open(&key_from_source(), None).soon().await,
        failed(not_looked_up)
    );
    let mut other = key_from_source();
    other.host = "bastion2".into();
    assert_eq!(
        bare.masters.open_again(&other, None, None).soon().await,
        failed(not_looked_up)
    );

    let fake = streams(None, &[]);
    let run = Run::with_files(files(&fake, false), Err(("K is not set", false)));
    let w = World::with(fake, Some(run.clone()));
    assert_eq!(
        w.masters.open(&key_from_source(), None).soon().await,
        failed("K is not set")
    );
    // A reconnect without its lookup, and one that is stopped during it.
    assert_eq!(
        w.masters.open_again(&key_from_source(), None, None).soon().await,
        failed(not_looked_up)
    );
    *run.answer.lock().unwrap() = Ok(("made-up key", "store"));
    let (send, stop) = watch::channel(false);
    *run.on_lookup.lock().unwrap() = Some(Box::new(move || {
        send.send_replace(true);
    }));
    let again = w.masters.open_again(&key_from_source(), Some(stop), run.again());
    // The sender is gone by then, but the stop was on.
    assert_eq!(again.soon().await, failed("stopped"));

    let fake = streams(None, &[]);
    let run = Run::with_files(files(&fake, true), Ok(("", "store")));
    let w = World::with(fake, Some(run));
    assert_eq!(
        w.masters.open(&key_from_source(), None).soon().await,
        failed("K is empty")
    );
    assert_eq!(w.fake.calls().len() + bare.fake.calls().len(), 0);
}

#[tokio::test]
async fn a_key_from_a_source_is_written_for_each_open_and_goes_with_the_connection() {
    let fake = streams(None, &[]);
    let run = Run::with_files(files(&fake, false), Ok(("made-up key", "store")));
    let w = World::with(fake, Some(run.clone()));
    assert_eq!(
        w.masters.open(&key_from_source(), Some("the tunnel of a")).soon().await,
        ok()
    );
    assert_eq!(run.told(), ["lookup secret K for the tunnel of a"]);
    let made = w.fake.dir.at("private-key");
    assert_eq!(fs::read_to_string(&made).unwrap(), "made-up key");
    assert!(w.fake.masters()[0].windows(2).any(|two| two == ["-i", &made]));
    w.masters.close_all().soon().await;
    assert_eq!(run.told(), ["remove tunnel bastion1"]);
    // The path is in no text.
    let fake = streams(None, &[]);
    let run = Run::with_files(files(&fake, false), Ok(("made-up key", "store")));
    let w = World::with(fake, Some(run.clone()));
    fs::create_dir(w.fake.dir.at("elsewhere")).unwrap();
    let gone = w.fake.dir.at("elsewhere/key");
    let plain = TunnelRoute {
        identity_file: Some(gone),
        ..first()
    };
    let why = "identity file not found: [secret K]/elsewhere/key";
    assert_eq!(w.masters.open(&plain, None).soon().await, failed(why));
    assert_eq!(run.told(), ["remove tunnel bastion1"]);
}

#[tokio::test]
async fn a_close_during_the_lookup_of_a_key_opens_nothing() {
    let fake = streams(None, &[]);
    let run = Run::with_files(files(&fake, false), Ok(("made-up key", "store")));
    let w = World::with(fake, Some(run.clone()));
    let masters = w.masters.clone();
    *run.on_lookup.lock().unwrap() = Some(Box::new(move || drop(masters.close_all())));
    assert_eq!(w.masters.open(&key_from_source(), None).soon().await, closed());
    assert_eq!(w.fake.calls().len(), 0);
}

// A fault in the code of the run fails that open only: a reconnect tries again, and a connection that was up already
// does not stay behind.
#[tokio::test]
async fn an_open_that_panics_can_be_tried_again() {
    let (w, run, _helper) = asking(Ok((VALUE, "store")));
    let why = failed("the open of the shared connection failed");
    for fault in ["askpass", "remember"] {
        *run.fault.lock().unwrap() = Some(fault);
        let host = route(fault, &[]).host;
        let to = TunnelRoute {
            host: host.clone(),
            ..with_password()
        };
        assert_eq!(w.masters.open(&to, None).soon().await, why, "{fault}");
        w.refuses(&route(&host, &[]), NOT_OPEN);
        until("the end of what it made", || fs::metadata(w.socket(&host)).is_err()).await;
        let again = w.masters.open_again(&to, None, run.again()).soon().await;
        assert!(again.is_ok(), "{fault}: {again:?}");
        assert!(w.masters.check(&host).soon().await);
    }
    w.masters.close_all().soon().await;
    assert_eq!(w.fake.steps().iter().filter(|step| *step == "-M").count(), 3);
}

// The ssh of such an open can be deaf to `-O exit`: it is ended by its pid, before the open says that it failed.
#[tokio::test]
async fn an_open_that_panics_after_its_login_leaves_no_ssh() {
    for (fault, ask) in [("remember", "password"), ("say", "")] {
        let mut fake = streams(None, &[("DEAF", "1")]);
        let own = fake.dir.at("own");
        fake.set("PROCESS", &format!("echo $$ >'{own}'; {STAYS}"));
        fake.set("ASK", ask);
        let helper = Arc::new(Helper::new(&mut fake, None));
        let run = Run::new(Some(helper), Ok((VALUE, "store")));
        *run.fault.lock().unwrap() = Some(fault);
        let w = World::with(fake, Some(run));
        let why = failed("the open of the shared connection failed");
        assert_eq!(w.masters.open(&with_password(), None).soon().await, why, "{fault}");
        let pid: i32 = js::trim(&fs::read_to_string(&own).unwrap()).parse().unwrap();
        until("the end of the ssh", || pid_gone(pid)).await;
        w.masters.close_all().soon().await;
    }
}

// The key of such an open goes at once, and not only with the close of all.
#[tokio::test]
async fn an_open_that_panics_after_its_login_leaves_no_key() {
    for (fault, ask) in [("remember", "password"), ("say", "")] {
        let mut fake = streams(None, &[]);
        fake.set("ASK", ask);
        let helper = Arc::new(Helper::new(&mut fake, None));
        let mut run = Arc::into_inner(Run::with_files(files(&fake, false), Ok((VALUE, "store")))).unwrap();
        run.askpass = Some(helper);
        run.fault = Mutex::new(Some(fault));
        let run = Arc::new(run);
        let w = World::with(fake, Some(run.clone()));
        let made = w.fake.dir.at("private-key");
        let to = TunnelRoute {
            identity_file: Some("secret K".into()),
            ..with_password()
        };
        let why = failed("the open of the shared connection failed");
        assert_eq!(w.masters.open(&to, None).soon().await, why, "{fault}");
        // The key was there for the ssh.
        assert!(
            w.fake.masters()[0].windows(2).any(|two| two == ["-i", &made]),
            "{fault}"
        );
        assert!(fs::metadata(&made).is_err(), "{fault}: the key is still there");
        let told = run.told();
        assert_eq!(
            told.iter().filter(|what| *what == "remove tunnel bastion1").count(),
            1,
            "{told:?}"
        );
        w.masters.close_all().soon().await;
    }
}

#[tokio::test]
async fn a_panic_at_the_removal_of_a_key_leaves_no_connection_open() {
    let fake = streams(None, &[("PROCESS", STAYS)]);
    let keys = files(&fake, false);
    let faulty = keys.faulty.clone();
    let run = Run::with_files(keys, Ok(("", "")));
    let w = World::with(fake, Some(run));
    let hosts = ["bastion1", "bastion2"].map(|host| route(host, &[]));
    let mut pids = Vec::new();
    for host in &hosts {
        assert_eq!(w.masters.open(host, None).soon().await, ok());
        let pid: i32 = fs::read_to_string(w.socket(&host.host)).unwrap().parse().unwrap();
        pids.push(pid);
    }
    faulty.store(true, Ordering::SeqCst);
    w.masters.close_all().soon().await;
    until("the end of both", || pids.iter().all(|pid| pid_gone(*pid))).await;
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
async fn a_password_that_a_reconnect_looks_up_is_asked_inside_the_scope_of_the_reconnect() {
    let run = Run::new(Some(Arc::new(Remembers(None))), Ok((VALUE, "env")));
    let w = World::with(streams(None, &[]), Some(run));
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
    let route = with_password();
    let work = Box::pin(async {
        w.masters.open_again(&route, None, Some(again)).soon().await;
    });
    terminal.ctrl_c_cancels(None, None, work).await;
    assert_eq!(*asks.answered.lock().unwrap(), ["cancelled"]);
    // The Ctrl-C cancelled the question and nothing else.
    assert_eq!(console.interrupts.load(Ordering::SeqCst), 0);
}

// The runner kills the client at the limit when its caller says so, and asks it to end first when not.
#[tokio::test]
async fn a_run_is_killed_at_the_limit_or_asked_to_end_as_its_caller_says() {
    let w = runs(&[]).soon().await;
    for (kill_at_limit, said) in [(true, "start\n"), (false, "start\nTERM\n")] {
        let (_stop, stops) = watch::channel(false);
        let options = RunOptions {
            timeout: Duration::from_secs(2),
            stop: Some(stops),
            kill_at_limit,
            ..limits(None)
        };
        let got = run(&runner(&w, &[]), "endless", options).soon().await;
        assert!(got.result.timed_out, "{got:?}");
        assert_eq!(got.result.stdout, said, "killed at the limit: {kill_at_limit}");
    }
}
