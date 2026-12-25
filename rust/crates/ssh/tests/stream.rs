//! One stream of a tunnel and its loopback port, against a stand-in ssh: the cases of test/tunnel-stream.test.js.

use ksp_base::session::pid_gone;
use ksp_base::traits::{Boxed, RouteStream, StreamEnd};
use ksp_base::{Env, exec, js, session, started};
use ksp_ssh::listener::{Connect, HOST, Listener, MAX_LISTENER_CONNECTIONS};
use ksp_ssh::stream::{STDERR_CAP, TunnelStream};
use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, DuplexStream, ReadBuf};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, watch};
use tokio::time::{sleep, timeout};

mod common;
#[path = "../../start/tests/support/ports.rs"]
mod ports;
#[path = "../../start/tests/support/room.rs"]
mod room;
#[path = "common/tunnels.rs"]
mod tunnels;
#[path = "common/world.rs"]
mod world;
use ports::Listening;
use tunnels::{LINGER, Service, all_gone, last_call, many_bytes, pids, words};
use world::{Fake, Soon, env_of, until, without_shell};

#[test]
fn relay_process() {
    tunnels::relay_process();
}

async fn rest(stream: &mut TunnelStream) -> Vec<u8> {
    let mut got = Vec::new();
    stream.read_to_end(&mut got).soon().await.expect("the end");
    got
}

fn open(fake: &Fake) -> TunnelStream {
    TunnelStream::open(&words(fake, &[]), &fake.env)
}

/// Waits for the pid of the one ssh.
async fn pid_of(fake: &Fake) -> i32 {
    until("the ssh", || pids(fake).len() == 1).await;
    pids(fake)[0]
}

#[tokio::test]
async fn a_mebibyte_passes_both_ways_with_jumps() {
    let service = Service::echo().soon().await;
    let fake = streams(Some(&service), &[]);
    let words = words(
        &fake,
        &["ssh -i .ssh/k1 u1@192.0.2.10", "ssh -o Port=2222 u2@192.0.2.20"],
    );
    let stream = TunnelStream::open(&words, &fake.env);
    let handle = stream.handle();
    let data = many_bytes();
    let (mut from, mut to) = tokio::io::split(stream);
    let mut got = Vec::new();
    let (wrote, read) = tokio::join!(
        async {
            to.write_all(&data).soon().await?;
            to.shutdown().soon().await
        }
        .soon(),
        from.read_to_end(&mut got).soon()
    );
    wrote.unwrap();
    read.unwrap();
    assert!(got == data);
    // Both sides ended: it closes itself.
    handle.closed().soon().await;
    assert_eq!(handle.exited().soon().await, None);
    assert_eq!(last_call(&fake), words);
    assert!(all_gone(&fake));
}

#[tokio::test]
async fn a_reader_that_is_slow_holds_the_ssh_back_and_loses_nothing() {
    let service = Service::echo().soon().await;
    let fake = streams(Some(&service), &[]);
    let data = many_bytes().repeat(48);
    let (mut from, mut to) = tokio::io::split(open(&fake));
    let sent = Arc::new(AtomicUsize::new(0));
    let (count, whole) = (sent.clone(), data.clone());
    let writing = tokio::spawn(async move {
        for part in whole.chunks(65536) {
            to.write_all(part).soon().await.unwrap();
            count.fetch_add(part.len(), Ordering::SeqCst);
        }
        to.shutdown().soon().await.unwrap();
    });
    // Nobody reads yet: the pipes and the sockets fill, and no more is taken.
    let mut before = usize::MAX;
    while before != sent.load(Ordering::SeqCst) {
        before = sent.load(Ordering::SeqCst);
        sleep(Duration::from_millis(200)).await;
    }
    assert!(before < data.len(), "{before}");
    let mut got = Vec::new();
    from.read_to_end(&mut got).soon().await.unwrap();
    writing.soon().await.unwrap();
    assert!(got == data);
}

#[tokio::test]
async fn half_close_passes_both_ways() {
    let service = Service::new(|mut socket| async move {
        socket.write_all(b"hello ").soon().await.unwrap();
        let mut seen = String::new();
        socket.read_to_string(&mut seen).soon().await.unwrap();
        socket.write_all(format!("got {seen}").as_bytes()).soon().await.unwrap();
    })
    .soon()
    .await;
    let fake = streams(Some(&service), &[]);
    let mut stream = open(&fake);
    let mut first = [0; 6];
    stream.read_exact(&mut first).soon().await.unwrap();
    assert_eq!(&first, b"hello ");
    stream.write_all(b"ab").soon().await.unwrap();
    stream.write_all(b"c").soon().await.unwrap();
    stream.flush().soon().await.unwrap();
    stream.shutdown().soon().await.unwrap();
    assert_eq!(rest(&mut stream).soon().await, b"got abc");
    assert_eq!(
        stream.write(b"x").soon().await.unwrap_err().to_string(),
        "the stream is closed"
    );
    stream.handle().closed().soon().await;
}

#[tokio::test]
async fn what_is_written_after_the_other_side_ended_still_arrives() {
    let heard = Arc::new(std::sync::Mutex::new(String::new()));
    let keep = heard.clone();
    let service = Service::new(move |mut socket| {
        let keep = keep.clone();
        async move {
            socket.write_all(b"bye").soon().await.unwrap();
            socket.shutdown().soon().await.unwrap();
            let mut seen = String::new();
            socket.read_to_string(&mut seen).soon().await.unwrap();
            *keep.lock().unwrap() = seen;
        }
    })
    .soon()
    .await;
    let fake = streams(Some(&service), &[]);
    let mut stream = open(&fake);
    assert_eq!(rest(&mut stream).soon().await, b"bye");
    stream.write_all(b"late words").soon().await.unwrap();
    stream.shutdown().soon().await.unwrap();
    stream.handle().closed().soon().await;
    until("the late words", || *heard.lock().unwrap() == "late words").await;
}

#[tokio::test]
async fn an_ssh_that_fails_gives_its_standard_error_which_never_blocks_it() {
    let fails = "say 'channel 0: open failed: connect failed: Connection refused'; head -c 200000 /dev/zero | tr '\\0' x >&2; exit 255";
    let fake = streams(None, &[("STREAM", fails)]);
    let mut stream = open(&fake);
    let handle = stream.handle();
    let why = handle.exited().soon().await.unwrap();
    assert!(why.starts_with("channel 0: open failed: connect failed: Connection refused\nxxx"));
    assert_eq!((STDERR_CAP, why.len()), (4096, 4096));
    // The output ended first, as for Node; then the reason is told.
    assert_eq!(stream.read(&mut [0; 8]).soon().await.unwrap(), 0);
    assert_eq!(stream.read(&mut [0; 8]).soon().await.unwrap_err().to_string(), why);
    assert_eq!(stream.write(b"x").soon().await.unwrap_err().to_string(), why);
    handle.closed().soon().await;
}

#[tokio::test]
async fn what_came_before_a_failure_is_read_first() {
    let fake = streams(None, &[("STREAM", "printf partial; exit 3")]);
    let mut stream = open(&fake);
    assert_eq!(
        stream.handle().exited().soon().await.as_deref(),
        Some("ssh exited with code 3")
    );
    assert_eq!(rest(&mut stream).soon().await, b"partial");
    assert!(stream.read(&mut [0; 8]).soon().await.is_err());
}

#[tokio::test]
async fn an_ssh_that_fails_without_a_word_by_a_signal_or_that_cannot_start_says_so() {
    let service = Service::quiet().soon().await;
    let mut fake = streams(Some(&service), &[]);
    let stream = open(&fake);
    let pid = pid_of(&fake).soon().await;
    // The relay runs by then: a signal in the middle of its exec is another case.
    until("the connection", || service.open() == 1).await;
    session::signal(pid, libc::SIGTERM).unwrap();
    let ended = "ssh ended with signal SIGTERM";
    assert_eq!(stream.handle().exited().soon().await.as_deref(), Some(ended));

    fake.set("STREAM", "exit 255");
    let ended = open(&fake).handle();
    // Dropped at once: the stream killed it, or it was faster. The first is no failure.
    assert!(
        ended
            .exited()
            .soon()
            .await
            .is_none_or(|why| why == "ssh exited with code 255")
    );
    let stream = open(&fake);
    assert_eq!(
        stream.handle().exited().soon().await.as_deref(),
        Some("ssh exited with code 255")
    );

    std::fs::remove_file(&fake.socket).unwrap();
    let stream = open(&fake);
    let why = stream.handle().exited().soon().await.unwrap();
    assert!(why.starts_with("Control socket connect(") && why.ends_with("): No such file or directory"));

    let missing = fake.dir.at("no-such-ssh");
    fake.env.insert("KSPROXY_SSH".into(), missing.clone());
    let mut stream = open(&fake);
    let why = format!("spawn {missing} ENOENT");
    assert_eq!(stream.handle().exited().soon().await, Some(why.clone()));
    assert_eq!(stream.read(&mut [0; 8]).soon().await.unwrap_err().to_string(), why);
    assert_eq!(stream.write(b"x").soon().await.unwrap_err().to_string(), why);
    stream.handle().closed().soon().await;
}

#[tokio::test]
async fn after_an_ssh_that_ended_well_what_is_written_is_dropped() {
    let fake = streams(None, &[("STREAM", "printf 'all done'; exit 0")]);
    let mut stream = open(&fake);
    let handle = stream.handle();
    assert_eq!(handle.exited().soon().await, None);
    assert_eq!(rest(&mut stream).soon().await, b"all done");
    stream.write_all(b"nobody reads this").soon().await.unwrap();
    assert_eq!(stream.read(&mut [0; 8]).soon().await.unwrap(), 0);
    // It is not closed until its user ends it.
    assert!(timeout(Duration::from_millis(100), handle.closed()).await.is_err());
    stream.shutdown().soon().await.unwrap();
    handle.closed().soon().await;
}

#[tokio::test]
async fn what_an_ssh_reads_no_more_is_dropped() {
    let fake = streams(None, &[("STREAM", "exec <&-; printf x; sleep 0.5; exit 0")]);
    let mut stream = open(&fake);
    stream.read_exact(&mut [0]).soon().await.unwrap();
    // More than a pipe holds.
    stream.write_all(&many_bytes()).soon().await.unwrap();
    assert_eq!(stream.handle().exited().soon().await, None);
}

#[tokio::test]
async fn a_stream_that_is_dropped_kills_its_ssh_at_once_and_what_it_started() {
    let fake = streams(
        None,
        &[("STREAM", "sleep 60 & echo $! >> \"$KSPROXY_FAKE_PIDLOG\"; wait")],
    );
    let stream = open(&fake);
    let handle = stream.handle();
    until("both programs", || pids(&fake).len() == 2).await;
    let begun = Instant::now();
    drop(stream);
    handle.closed().soon().await;
    assert!(begun.elapsed() < Duration::from_millis(900));
    assert_eq!(handle.exited().soon().await, None);
    until("the end of both", || all_gone(&fake)).await;
}

/// A stream whose service sent more than fits and that nobody reads, so that every pipe on the way is full.
async fn with_unread_output() -> (Service, Fake, TunnelStream, i32) {
    let service = Service::new(|mut socket| async move {
        let data = many_bytes();
        for _ in 0..4 {
            if socket.write_all(&data).await.is_err() {
                return;
            }
        }
        sleep(Duration::from_secs(60)).await;
    })
    .soon()
    .await;
    let fake = streams(Some(&service), &[]);
    let stream = open(&fake);
    let pid = pid_of(&fake).soon().await;
    until("the connection", || service.open() == 1).await;
    sleep(Duration::from_millis(500)).await;
    (service, fake, stream, pid)
}

#[tokio::test]
async fn a_stream_destroyed_with_much_output_that_nobody_read_closes() {
    let (_service, _fake, stream, pid) = with_unread_output().await;
    let handle = stream.handle();
    handle.destroy();
    handle.closed().soon().await;
    assert_eq!(handle.exited().soon().await, None);
    until("the end of the ssh", || pid_gone(pid)).await;
}

#[tokio::test]
async fn a_stream_whose_ssh_ended_while_its_output_waited_closes_once_destroyed() {
    let (_service, _fake, stream, pid) = with_unread_output().await;
    let handle = stream.handle();
    session::signal(pid, libc::SIGKILL).unwrap();
    until("the end of the ssh", || pid_gone(pid)).await;
    handle.destroy();
    handle.closed().soon().await;
}

#[tokio::test]
async fn an_ssh_whose_output_ended_is_told_that_its_input_ended() {
    let service = Service::new(|mut socket| async move {
        socket.write_all(b"bye").soon().await.unwrap();
        socket.shutdown().soon().await.unwrap();
        socket.read_to_end(&mut Vec::new()).soon().await.ok();
    })
    .soon()
    .await;
    let fake = streams(Some(&service), &[]);
    let mut stream = open(&fake);
    let handle = stream.handle();
    assert_eq!(rest(&mut stream).soon().await, b"bye");
    let begun = Instant::now();
    drop(stream);
    handle.closed().soon().await;
    assert!(
        begun.elapsed() < Duration::from_millis(900),
        "it was not left to the kill"
    );
    assert_eq!(handle.exited().soon().await, None);
}

#[tokio::test]
async fn an_ssh_whose_output_ended_is_killed_after_a_moment() {
    let service = Service::new(|_| async {}).soon().await;
    let fake = streams(Some(&service), &[("STREAM", LINGER)]);
    for shut in [false, true] {
        let mut stream = open(&fake);
        let handle = stream.handle();
        assert_eq!(rest(&mut stream).soon().await, b"");
        assert!(!all_gone(&fake));
        let begun = Instant::now();
        // Without a drop too, once both sides ended.
        if shut {
            stream.shutdown().soon().await.unwrap();
        } else {
            handle.destroy();
        }
        handle.closed().soon().await;
        // The end was read whole before; a stream that was ended says so.
        assert_eq!(stream.read(&mut [0; 8]).soon().await.is_ok(), shut);
        assert!(begun.elapsed() >= Duration::from_millis(900));
        assert!(all_gone(&fake));
        assert_eq!(handle.exited().soon().await, None);
    }
}

// The end of a tunnel ends streams that a kind still has: no reader may take what came so far for a whole answer.
#[tokio::test]
async fn a_stream_that_its_owner_ends_fails_for_its_user() {
    let service = Service::quiet().soon().await;
    let fake = streams(Some(&service), &[("STREAM", "printf part; exec sleep 60")]);
    let mut stream = open(&fake);
    let handle = stream.handle();
    pid_of(&fake).soon().await;
    // Both a read that waits and a write that waits end.
    let (mut from, mut to) = {
        stream.read_exact(&mut [0; 4]).soon().await.unwrap();
        tokio::io::split(stream)
    };
    let reading = tokio::spawn(async move { from.read(&mut [0; 8]).soon().await.map_err(|e| e.to_string()) });
    let writing = tokio::spawn(async move { to.write_all(&many_bytes()).soon().await.map_err(|e| e.to_string()) });
    sleep(Duration::from_millis(100)).await;
    assert!(!reading.is_finished() && !writing.is_finished());
    handle.destroy();
    handle.destroy();
    assert_eq!(reading.soon().await.unwrap(), Err("the stream is closed".into()));
    assert_eq!(writing.soon().await.unwrap(), Err("the stream is closed".into()));
    handle.closed().soon().await;
    assert_eq!(handle.exited().soon().await, None);
}

#[tokio::test]
async fn an_ssh_gets_the_small_environment_and_a_session_of_its_own() {
    let mut fake = streams(None, &[]);
    fake.set("OUT", &fake.dir.at("env"));
    fake.set(
        "STREAM",
        "env > \"$KSPROXY_FAKE_OUT\"; echo ready; cat >/dev/null; exit 0",
    );
    fake.env.insert("PGPASSWORD".into(), "hunter2".into());
    fake.env.insert("SSH_AUTH_SOCK".into(), "/agent".into());
    let mut stream = open(&fake);
    let own = pid_of(&fake).soon().await;
    stream.read_exact(&mut [0; 6]).soon().await.unwrap();
    // SAFETY: getsid only reads the number of the session of a process, which waits for its input here.
    assert_eq!(unsafe { libc::getsid(own) }, own);
    stream.shutdown().soon().await.unwrap();
    assert_eq!(stream.handle().exited().soon().await, None);
    let want = exec::minimal_env(&fake.env, &Env::new(), true);
    assert!(env_of(&fake.dir.at("env")) == without_shell(&want));
    assert!(!want.contains_key("PGPASSWORD") && !want.contains_key("SSH_AUTH_SOCK"));
}

/// Run by the test below in a process of its own, as the end of the list is the end of the process.
#[tokio::test]
async fn a_ksproxy_that_ends() {
    let env = Env::from_process();
    if !env.contains_key("KSP_TEST_ENDING") {
        return;
    }
    exec::at_start();
    let list = started::open_list(&env).unwrap();
    let fake = streams(None, &[("STREAM", "exec sleep 60")]);
    let stream = open(&fake);
    let pid = pid_of(&fake).soon().await;
    let file = format!("{}/started", env["KSPROXY_STATE_DIR"]);
    let listed = |file: &str| std::fs::read_dir(file).map_or(0, Iterator::count);
    assert_eq!(listed(&file), 1);
    let name = world::names(&file).remove(0);
    let kept = js::parse(&world::read(&format!("{file}/{name}"))).unwrap();
    // The end reaches what the ssh started too.
    assert_eq!(
        (&kept["programs"][0]["group"], &kept["programs"][0]["pid"]),
        (&true.into(), &pid.into())
    );
    // One that ended is in the list no more.
    let done = streams(None, &[("STREAM", "exit 0")]);
    open(&done).handle().exited().soon().await;
    assert_eq!(listed(&file), 1);
    drop(list);
    assert_eq!(
        stream.handle().exited().soon().await.as_deref(),
        Some("ssh ended with signal SIGKILL")
    );
    assert!(pid_gone(pid) && listed(&file) == 0);
    let late = open(&fake).handle().exited().soon().await.unwrap();
    assert!(late.ends_with("ksproxy is ending"), "{late}");
}

#[tokio::test]
async fn the_end_of_ksproxy_ends_every_stream() {
    let folder = world::Scratch::new();
    let mut env = Env::from_process();
    env.insert("KSP_TEST_ENDING".into(), "1".into());
    env.insert("KSPROXY_STATE_DIR".into(), folder.path.clone());
    let own = std::env::current_exe().unwrap();
    let ran = world::run(own.to_str().unwrap(), &["--exact", "a_ksproxy_that_ends"], &env, |_| {})
        .soon()
        .await;
    assert!(ran.code == Some(0) && ran.out.contains("1 passed"), "{}", ran.out);
}

// ---- the loopback port ----

async fn listener(fake: &Fake) -> Listener {
    let (args, env) = (words(fake, &[]), fake.env.clone());
    let connect: Arc<Connect> = Arc::new(move || Ok(Box::new(TunnelStream::open(&args, &env))));
    Listener::open(connect).soon().await.expect("a port")
}

async fn client(listener: &Listener) -> TcpStream {
    TcpStream::connect((HOST, listener.port()))
        .soon()
        .await
        .expect("a connection")
}

/// Waits until the other side closed the connection, with an end or a reset.
async fn is_closed(socket: &mut TcpStream) {
    let closed = async { while matches!(socket.read(&mut [0; 64]).soon().await, Ok(1..)) {} };
    timeout(Duration::from_secs(10), closed)
        .await
        .expect("the end of the connection");
}

/// Waits until the listening socket is closed, which a drop does a little later. Not until nothing answers at its port:
/// the system can give that to another test at once.
async fn is_shut(listened: Listening) {
    until("the port to be closed", || listened.is_shut()).await;
}

async fn says(socket: &mut TcpStream, text: &str) {
    socket.write_all(text.as_bytes()).soon().await.unwrap();
    let mut got = vec![0; text.len()];
    let read = timeout(Duration::from_secs(10), socket.read_exact(&mut got));
    read.soon().await.expect("an answer").unwrap();
    assert_eq!(got, text.as_bytes());
}

#[tokio::test]
async fn the_port_is_closed_while_nobody_holds_it() {
    let calls = Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    let listener = Listener::open(Arc::new(move || {
        count.fetch_add(1, Ordering::SeqCst);
        Err("no".into())
    }))
    .soon()
    .await
    .unwrap();
    is_closed(&mut client(&listener).soon().await).soon().await;
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    // Without a stream the connection is closed too.
    let held = listener.hold();
    is_closed(&mut client(&listener).soon().await).soon().await;
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    let other = Listener::open(Arc::new(|| Err("no".into()))).soon().await.unwrap();
    assert_ne!(other.port(), listener.port());
    drop(held);
    listener.close().soon().await;
}

#[tokio::test]
async fn a_mebibyte_passes_through_the_port_and_nothing_is_left_after_the_close() {
    let service = Service::echo().soon().await;
    let fake = streams(Some(&service), &[]);
    let listener = listener(&fake).soon().await;
    let hold = listener.hold();
    let data = many_bytes();
    let (mut from, mut to) = client(&listener).soon().await.into_split();
    let mut got = Vec::new();
    let (wrote, read) = tokio::join!(
        async {
            to.write_all(&data).soon().await?;
            to.shutdown().soon().await
        }
        .soon(),
        from.read_to_end(&mut got).soon()
    );
    wrote.unwrap();
    read.unwrap();
    assert!(got == data);
    let mut others = Vec::new();
    for _ in 0..3 {
        others.push(client(&listener).soon().await);
    }
    until("three connections", || service.open() == 3).await;
    let listened = Listening::at(listener.port());
    let closing = tokio::spawn(listener.close());
    says(&mut others[0], "x").soon().await;
    assert!(!closing.is_finished(), "it waits for the hold");
    drop(hold);
    closing.soon().await.unwrap();
    assert_eq!(pids(&fake).len(), 4);
    assert!(all_gone(&fake));
    for other in &mut others {
        is_closed(other).soon().await;
    }
    is_shut(listened).await;
    listener.close().soon().await;
}

#[tokio::test]
async fn the_gate_ends_with_its_last_hold_and_no_hold_counts_after_the_close() {
    let service = Service::echo().soon().await;
    let fake = streams(Some(&service), &[]);
    let listener = listener(&fake).soon().await;
    let one = listener.hold();
    let two = listener.hold();
    drop(one);
    let mut socket = client(&listener).soon().await;
    says(&mut socket, "ping").soon().await;
    drop(two);
    is_closed(&mut socket).soon().await;
    until("no connection", || service.open() == 0).await;
    is_closed(&mut client(&listener).soon().await).soon().await;
    let closing = listener.close();
    let late = listener.hold();
    if let Ok(mut refused) = TcpStream::connect((HOST, listener.port())).soon().await {
        is_closed(&mut refused).soon().await;
    }
    closing.soon().await;
    drop(late);
    assert!(pids(&fake).len() == 1 && all_gone(&fake));
}

#[tokio::test]
async fn once_a_close_was_asked_no_connection_is_taken() {
    let service = Service::echo().soon().await;
    let fake = streams(Some(&service), &[]);
    let listener = listener(&fake).soon().await;
    let hold = listener.hold();
    let mut early = client(&listener).soon().await;
    says(&mut early, "one").soon().await;
    let closing = listener.close();
    is_closed(&mut client(&listener).soon().await).soon().await;
    // One that was open goes on until its call ends.
    says(&mut early, "two").soon().await;
    assert_eq!(pids(&fake).len(), 1);
    drop(hold);
    closing.soon().await;
}

#[tokio::test]
async fn connections_that_another_process_keeps_end_with_the_call() {
    let service = Service::echo().soon().await;
    let fake = streams(Some(&service), &[]);
    let listener = listener(&fake).soon().await;
    let first = listener.hold();
    let mut kept = Vec::new();
    for _ in 0..MAX_LISTENER_CONNECTIONS {
        kept.push(client(&listener).soon().await);
    }
    until("sixteen connections", || service.open() == MAX_LISTENER_CONNECTIONS).await;
    drop(first);
    // The next call has every place at once, although the ssh of the others may still be ending.
    let second = listener.hold();
    let mut socket = client(&listener).soon().await;
    says(&mut socket, "ping").soon().await;
    for socket in &mut kept {
        is_closed(socket).soon().await;
    }
    drop((socket, second));
    listener.close().soon().await;
    assert!(all_gone(&fake));
    until("no connection", || service.open() == 0).await;
}

#[tokio::test]
async fn a_connection_ends_with_the_holds_of_its_time() {
    let service = Service::echo().soon().await;
    let fake = streams(Some(&service), &[]);
    let listener = listener(&fake).soon().await;
    let a = listener.hold();
    let mut early = client(&listener).soon().await;
    says(&mut early, "one").soon().await;
    let b = listener.hold();
    let mut both = client(&listener).soon().await;
    says(&mut both, "two").soon().await;
    drop(a);
    // Made under a and b: it goes on while b is held.
    is_closed(&mut early).soon().await;
    says(&mut both, "three").soon().await;
    let c = listener.hold();
    drop(b);
    is_closed(&mut both).soon().await;
    let mut late = client(&listener).soon().await;
    says(&mut late, "four").soon().await;
    drop(c);
    is_closed(&mut late).soon().await;
    listener.close().soon().await;
    assert!(all_gone(&fake));
}

#[tokio::test]
async fn at_most_sixteen_connections_are_open() {
    let service = Service::quiet().soon().await;
    let fake = streams(Some(&service), &[]);
    let listener = listener(&fake).soon().await;
    let hold = listener.hold();
    let mut clients = Vec::new();
    for _ in 0..16 {
        clients.push(client(&listener).soon().await);
    }
    until("sixteen connections", || service.open() == 16).await;
    is_closed(&mut client(&listener).soon().await).soon().await;
    assert_eq!(pids(&fake).len(), 16);
    drop(clients.remove(0));
    until("one less", || service.open() == 15).await;
    // The place is free only once the ssh of the one that left is gone: a client that is refused is tried again, one
    // that is not is waited for, as the start of its ssh takes its time.
    let limit = Instant::now() + Duration::from_secs(10);
    loop {
        assert!(Instant::now() < limit, "the place was not given back");
        let mut next = client(&listener).soon().await;
        let taken = tokio::select! {
            () = is_closed(&mut next) => false,
            () = until("sixteen again", || service.open() == 16) => true,
        };
        if taken {
            clients.push(next);
            break;
        }
        sleep(Duration::from_millis(10)).await;
    }
    drop(clients);
    until("no connection", || service.open() == 0).await;
    drop(hold);
    listener.close().soon().await;
}

#[tokio::test]
async fn a_client_that_leaves_ends_its_ssh_and_an_ssh_that_fails_closes_its_client() {
    let service = Service::quiet().soon().await;
    let mut fake = streams(Some(&service), &[]);
    let (args, good) = (words(&fake, &[]), fake.env.clone());
    fake.set("STREAM", "sleep 0.1; exit 255");
    let bad = fake.env.clone();
    let failing = Arc::new(AtomicBool::new(false));
    let now = failing.clone();
    let connect = move || {
        let env = if now.load(Ordering::SeqCst) { &bad } else { &good };
        Ok(Box::new(TunnelStream::open(&args, env)) as _)
    };
    let listener = Listener::open(Arc::new(connect)).soon().await.unwrap();
    let hold = listener.hold();
    let socket = client(&listener).soon().await;
    until("the connection", || service.open() == 1).await;
    let pid = pid_of(&fake).soon().await;
    // A reset, not an end.
    socket.set_zero_linger().unwrap();
    drop(socket);
    until("the end of the ssh", || pid_gone(pid)).await;
    failing.store(true, Ordering::SeqCst);
    is_closed(&mut client(&listener).soon().await).soon().await;
    drop(hold);
    listener.close().soon().await;
    assert!(all_gone(&fake));
}

// Not in the JavaScript, which has no such end: the tests and an error on the way to the close.
#[tokio::test]
async fn a_port_that_is_dropped_leaves_nothing() {
    let service = Service::echo().soon().await;
    let fake = streams(Some(&service), &[]);
    let listener = listener(&fake).soon().await;
    let listened = Listening::at(listener.port());
    let hold = listener.hold();
    let mut socket = client(&listener).soon().await;
    says(&mut socket, "ping").soon().await;
    drop(listener);
    is_closed(&mut socket).soon().await;
    until("the end of the ssh", || all_gone(&fake)).await;
    is_shut(listened).await;
    drop(hold);
}

// A client that says nothing after its ssh failed keeps no place.
#[tokio::test]
async fn an_ssh_that_fails_gives_its_place_back_though_its_client_stays() {
    let fake = streams(None, &[("STREAM", "exit 255")]);
    let listener = listener(&fake).soon().await;
    let hold = listener.hold();
    let mut idle = Vec::new();
    for _ in 0..MAX_LISTENER_CONNECTIONS {
        let mut socket = client(&listener).soon().await;
        is_closed(&mut socket).soon().await;
        idle.push(socket);
    }
    sleep(Duration::from_millis(100)).await;
    is_closed(&mut client(&listener).soon().await).soon().await;
    until("one more ssh", || pids(&fake).len() == MAX_LISTENER_CONNECTIONS + 1).await;
    drop(hold);
    listener.close().soon().await;
    drop(idle);
}

// The output ended, so the ssh has a moment to go: a writer that waits is told at once, not at the kill.
#[tokio::test]
async fn a_writer_that_waits_is_told_at_once() {
    let fake = streams(None, &[("STREAM", "exec >&-; exec sleep 60")]);
    let mut stream = open(&fake);
    let handle = stream.handle();
    assert_eq!(stream.read(&mut [0; 8]).soon().await.unwrap(), 0);
    let writing = tokio::spawn(async move {
        let wrote = stream.write_all(&many_bytes()).soon().await;
        (wrote.map_err(|error| error.to_string()), stream)
    });
    sleep(Duration::from_millis(100)).await;
    assert!(!writing.is_finished());
    handle.destroy();
    let (wrote, _stream) = writing.soon().await.unwrap();
    assert_eq!(wrote, Err("the stream is closed".into()));
    assert!(
        timeout(Duration::ZERO, handle.closed()).await.is_err(),
        "it was the kill"
    );
    handle.closed().soon().await;
}

// Whoever reaches the port gets to the service: only this machine may. All of 127.0.0.0/8 is this machine, so on Linux
// a port of every address answers at 127.0.0.2.
#[tokio::test]
async fn the_port_is_open_on_the_loopback_address_only() {
    assert_eq!(HOST, "127.0.0.1");
    let listener = Listener::open(Arc::new(|| Err("no".into()))).soon().await.unwrap();
    client(&listener).soon().await;
    for other in ["127.0.0.2", "::1"] {
        let reached = timeout(Duration::from_secs(1), TcpStream::connect((other, listener.port())));
        assert!(!matches!(reached.soon().await, Ok(Ok(_))), "{other}");
    }
    listener.close().soon().await;
}

// The end of a tunnel ends the streams that its port gave, also for a client that says nothing.
#[tokio::test]
async fn a_stream_that_its_owner_ends_gives_its_place_back() {
    let fake = streams(None, &[("STREAM", "exec >&-; cat >/dev/null")]);
    let given: Arc<std::sync::Mutex<Vec<_>>> = Arc::default();
    let (args, env, keep) = (words(&fake, &[]), fake.env.clone(), given.clone());
    let connect = move || {
        let stream = TunnelStream::open(&args, &env);
        keep.lock().unwrap().push(stream.handle());
        Ok(Box::new(stream) as _)
    };
    let listener = Listener::open(Arc::new(connect)).soon().await.unwrap();
    let hold = listener.hold();
    let mut idle = Vec::new();
    for _ in 0..MAX_LISTENER_CONNECTIONS {
        let mut socket = client(&listener).soon().await;
        assert_eq!(socket.read(&mut [0; 8]).soon().await.unwrap(), 0);
        idle.push(socket);
    }
    let handles = given.lock().unwrap().clone();
    for handle in &handles {
        handle.destroy();
        handle.closed().soon().await;
    }
    sleep(Duration::from_millis(100)).await;
    let _late = client(&listener).soon().await;
    until("one more stream", || {
        given.lock().unwrap().len() == MAX_LISTENER_CONNECTIONS + 1
    })
    .await;
    drop(hold);
    listener.close().soon().await;
}

// The number of the ssh stays taken as long as the stream can still end its group: it is waited for last, after what it
// started let go of its standard error.
#[tokio::test]
async fn what_an_ssh_leaves_is_ended_while_its_number_is_taken() {
    let fake = streams(
        None,
        &[("STREAM", "sleep 60 >&- & echo $! >> \"$KSPROXY_FAKE_PIDLOG\"; exit 0")],
    );
    let mut stream = open(&fake);
    let handle = stream.handle();
    // The output ended, so the ssh is ending or ended.
    assert_eq!(stream.read(&mut [0; 8]).soon().await.unwrap(), 0);
    until("both programs", || pids(&fake).len() == 2).await;
    sleep(Duration::from_millis(200)).await;
    let [ssh, left] = pids(&fake)[..] else {
        panic!("two programs");
    };
    assert!(!pid_gone(ssh) && !pid_gone(left));
    handle.destroy();
    handle.closed().soon().await;
    until("the end of both", || pid_gone(ssh) && pid_gone(left)).await;
    assert_eq!(handle.exited().soon().await, None);
}

// ---- the port with a stream that is no ssh, as one through a cluster ----

/// What is behind such a stream: it is gone when the test says so, or at a failure or a destroy.
#[derive(Default)]
struct Far {
    /// Gone, with the reason of a failure.
    gone: watch::Sender<Option<Option<String>>>,
    dropped: watch::Sender<bool>,
    destroyed: watch::Sender<bool>,
}

impl Far {
    fn ends(&self, why: Option<&str>) {
        self.gone.send_if_modified(|gone| {
            let first = gone.is_none();
            if first {
                *gone = Some(why.map(str::to_owned));
            }
            first
        });
    }
}

impl StreamEnd for Far {
    fn destroy(&self) {
        self.destroyed.send_replace(true);
        self.ends(None);
    }

    fn exited(&self) -> Boxed<'_, Option<String>> {
        Box::pin(async {
            let mut gone = self.gone.subscribe();
            gone.wait_for(Option::is_some).await.unwrap().clone().flatten()
        })
    }

    fn closed(&self) -> Boxed<'_, ()> {
        Box::pin(async {
            if self.exited().await.is_none() && !*self.destroyed.borrow() {
                self.dropped.subscribe().wait_for(|dropped| *dropped).await.unwrap();
            }
        })
    }

    fn broken(&self) -> Boxed<'_, ()> {
        Box::pin(async {
            if self.exited().await.is_none() && !*self.destroyed.borrow() {
                std::future::pending::<()>().await;
            }
        })
    }
}

struct Pod {
    near: DuplexStream,
    far: Arc<Far>,
}

impl Drop for Pod {
    fn drop(&mut self) {
        self.far.dropped.send_replace(true);
    }
}

impl RouteStream for Pod {
    fn handle(&self) -> Arc<dyn StreamEnd> {
        self.far.clone()
    }
}

impl AsyncRead for Pod {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.near).poll_read(cx, buf)
    }
}

impl AsyncWrite for Pod {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, bytes: &[u8]) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.near).poll_write(cx, bytes)
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.near).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.near).poll_shutdown(cx)
    }
}

// Descriptors kept free for each test that runs, under a low limit of open files.
const EACH: u64 = 128;

// As `tunnels::streams`, once this test has its place.
fn streams(service: Option<&Service>, settings: &[(&str, &str)]) -> Fake {
    room::take(EACH);
    tunnels::streams(service, settings)
}

/// A port whose streams end in this process: the other side of each, and what is behind it.
async fn pods() -> (Listener, mpsc::UnboundedReceiver<(DuplexStream, Arc<Far>)>) {
    room::take(EACH);
    let (give, given) = mpsc::unbounded_channel();
    let connect = move || {
        let (near, other) = tokio::io::duplex(4096);
        let far = Arc::new(Far::default());
        give.send((other, far.clone())).unwrap();
        Ok(Box::new(Pod { near, far }) as _)
    };
    (Listener::open(Arc::new(connect)).soon().await.expect("a port"), given)
}

#[tokio::test]
async fn the_port_takes_a_stream_that_is_no_ssh() {
    let (listener, mut given) = pods().soon().await;
    let hold = listener.hold();
    let (mut from, mut to) = client(&listener).soon().await.into_split();
    let (mut other, far) = given.recv().soon().await.unwrap();
    let data = many_bytes();
    let (sent, answer) = (data.clone(), data.clone());
    let writing = tokio::spawn(async move {
        to.write_all(&sent).soon().await.unwrap();
        to.shutdown().soon().await.unwrap();
        to
    });
    // The end of each side is passed on by itself.
    let mut heard = Vec::new();
    other.read_to_end(&mut heard).soon().await.unwrap();
    assert!(heard == data);
    let answering = tokio::spawn(async move {
        other.write_all(&answer).soon().await.unwrap();
        other.shutdown().soon().await.unwrap();
        other
    });
    let mut got = Vec::new();
    from.read_to_end(&mut got).soon().await.unwrap();
    assert!(got == data);
    drop((writing.soon().await.unwrap(), answering.soon().await.unwrap()));
    // Both sides ended, so the stream is let go; the port is closed only once what is behind it is gone too.
    far.dropped
        .subscribe()
        .wait_for(|dropped| *dropped)
        .soon()
        .await
        .unwrap();
    drop(hold);
    let closing = tokio::spawn(listener.close());
    sleep(Duration::from_millis(100)).await;
    assert!(!closing.is_finished());
    far.ends(None);
    closing.soon().await.unwrap();
}

#[tokio::test]
async fn a_failure_or_a_destroy_of_a_stream_that_is_no_ssh_closes_its_client() {
    let (listener, mut given) = pods().soon().await;
    let hold = listener.hold();
    let ends: [fn(&Far); 2] = [|far| far.ends(Some("the pod is gone")), |far| far.destroy()];
    for end in ends {
        let mut idle = Vec::new();
        let mut others = Vec::new();
        for _ in 0..MAX_LISTENER_CONNECTIONS {
            let mut socket = client(&listener).soon().await;
            let (mut other, far) = given.recv().soon().await.unwrap();
            other.write_all(b"part").soon().await.unwrap();
            socket.read_exact(&mut [0; 4]).soon().await.unwrap();
            idle.push(socket);
            others.push((other, far));
        }
        // The other side stays open: only the handle tells of the end.
        for (socket, (_, far)) in idle.iter_mut().zip(&others) {
            end(far.as_ref());
            is_closed(socket).soon().await;
            far.dropped
                .subscribe()
                .wait_for(|dropped| *dropped)
                .soon()
                .await
                .unwrap();
        }
        sleep(Duration::from_millis(50)).await;
    }
    drop(hold);
    listener.close().soon().await;
}

#[tokio::test]
async fn the_release_of_the_port_ends_a_stream_that_is_no_ssh() {
    let (listener, mut given) = pods().soon().await;
    let hold = listener.hold();
    let mut socket = client(&listener).soon().await;
    let (_other, far) = given.recv().soon().await.unwrap();
    drop(hold);
    is_closed(&mut socket).soon().await;
    far.dropped
        .subscribe()
        .wait_for(|dropped| *dropped)
        .soon()
        .await
        .unwrap();
    far.ends(None);
    listener.close().soon().await;
}

// The handle of a stream over ssh, as the owner of any stream has it.
#[tokio::test]
async fn a_stream_over_ssh_is_a_stream_of_a_route() {
    let fake = streams(None, &[("STREAM", "printf part; exec sleep 60")]);
    let boxed = |fake: &Fake| -> Box<dyn RouteStream> { Box::new(open(fake)) };
    let mut stream = boxed(&fake);
    let end = stream.handle();
    stream.read_exact(&mut [0; 4]).soon().await.unwrap();
    end.destroy();
    end.broken().soon().await;
    end.closed().soon().await;
    assert_eq!(end.exited().soon().await, None);
    assert!(stream.read(&mut [0; 4]).soon().await.is_err());
    let failing = streams(None, &[("STREAM", "exit 3")]);
    let end = boxed(&failing).handle();
    end.closed().soon().await;
    // A whole end is not broken.
    let whole = streams(None, &[("STREAM", "exit 0")]);
    let mut stream = boxed(&whole);
    let end = stream.handle();
    assert_eq!(stream.read(&mut [0; 4]).soon().await.unwrap(), 0);
    stream.shutdown().soon().await.unwrap();
    end.closed().soon().await;
    assert!(timeout(Duration::from_millis(100), end.broken()).await.is_err());
    let mut stream = boxed(&failing);
    assert_eq!(
        stream.handle().exited().soon().await.as_deref(),
        Some("ssh exited with code 3")
    );
    assert_eq!(stream.read(&mut [0; 4]).soon().await.unwrap(), 0);
    stream.handle().broken().soon().await;
}

/// A stream that panics at its first read, as a fault in the code of another part would.
struct Faulty(Pod);

impl RouteStream for Faulty {
    fn handle(&self) -> Arc<dyn StreamEnd> {
        self.0.handle()
    }
}

impl AsyncRead for Faulty {
    fn poll_read(self: Pin<&mut Self>, _: &mut Context<'_>, _: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        panic!("a planted fault in a stream")
    }
}

impl AsyncWrite for Faulty {
    fn poll_write(self: Pin<&mut Self>, _: &mut Context<'_>, bytes: &[u8]) -> Poll<io::Result<usize>> {
        Poll::Ready(Ok(bytes.len()))
    }
    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

// A fault in the code of a route closes its own client only: each place comes back, and the port still closes.
#[tokio::test]
async fn a_panic_in_a_route_closes_its_client_only() {
    let calls = Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    let fault = 2 * MAX_LISTENER_CONNECTIONS;
    let connect = move || {
        let call = count.fetch_add(1, Ordering::SeqCst);
        assert!(call != 0, "a planted fault in connect");
        let (near, _) = tokio::io::duplex(8);
        let far = Arc::new(Far::default());
        far.ends(None);
        if call <= fault {
            return Ok(Box::new(Faulty(Pod { near, far })) as _);
        }
        let (near, other) = tokio::io::duplex(8);
        tokio::spawn(async move {
            let (mut from, mut to) = tokio::io::split(other);
            tokio::io::copy(&mut from, &mut to).await.ok();
        });
        let far = Arc::new(Far::default());
        far.ends(None);
        Ok(Box::new(Pod { near, far }) as _)
    };
    let listener = Listener::open(Arc::new(connect)).soon().await.unwrap();
    let hold = listener.hold();
    let mut idle = Vec::new();
    for _ in 0..=fault {
        let mut socket = client(&listener).soon().await;
        is_closed(&mut socket).soon().await;
        idle.push(socket);
        // Its place comes back a moment after its client was closed.
        sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(calls.load(Ordering::SeqCst), fault + 1);
    let mut socket = client(&listener).soon().await;
    says(&mut socket, "ping").soon().await;
    drop(hold);
    timeout(Duration::from_secs(10), listener.close())
        .await
        .expect("the port never closes");
    is_closed(&mut socket).soon().await;
}

// The port is free as soon as `close` is done. Another program can take the number of one of them at that moment, so
// one that is free is enough.
#[tokio::test]
async fn the_port_is_free_once_the_close_is_done() {
    let mut free = false;
    for _ in 0..5 {
        let listener = Listener::open(Arc::new(|| Err("no".into()))).soon().await.unwrap();
        listener.close().soon().await;
        free |= std::net::TcpListener::bind((HOST, listener.port())).is_ok();
    }
    assert!(free);
}

// Whoever closes the port in another runtime does not wait for one that is gone.
#[test]
fn a_port_whose_runtime_ended_closes() {
    let runtime = || {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
    };
    for ran in [false, true] {
        let first = runtime();
        let listener = first.block_on(async {
            let (listener, _) = pods().await;
            let hold = listener.hold();
            if ran {
                let _socket = client(&listener).await;
                sleep(Duration::from_millis(50)).await;
            }
            drop(hold);
            listener
        });
        drop(first);
        let closed = runtime().block_on(async { timeout(Duration::from_secs(5), listener.close()).await });
        assert!(closed.is_ok(), "it waits for ever, {ran}");
    }
}

/// Says that it was dropped.
struct Dropped(std::sync::mpsc::Sender<()>);

impl Drop for Dropped {
    fn drop(&mut self) {
        self.0.send(()).ok();
    }
}

// A client that comes while the runtime ends: its task is dropped at the spawn, and gives its place back there. The
// stream is made only once the runtime drops its tasks, so this does not hang on luck. A port that keeps its lock over
// the spawn blocks its thread for ever, so all of it is on a thread that nobody waits for.
#[test]
fn a_client_at_the_end_of_the_runtime_does_not_block_the_port() {
    let limit = Duration::from_secs(20);
    let (done, is_done) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let (calls, called) = std::sync::mpsc::channel();
        let (dropped, ending) = std::sync::mpsc::channel();
        let ending = std::sync::Mutex::new(ending);
        let connect = move || {
            calls.send(()).unwrap();
            ending.lock().unwrap().recv_timeout(limit).expect("the runtime ends");
            let near = tokio::io::duplex(1).0;
            Ok(Box::new(Pod {
                near,
                far: Arc::default(),
            }) as _)
        };
        // One thread for the port, and one that ends the tasks meanwhile.
        let first = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let listener = first.block_on(Listener::open(Arc::new(connect))).expect("a port");
        let sentinel = Dropped(dropped);
        first.spawn(async move {
            let _sentinel = sentinel;
            std::future::pending::<()>().await;
        });
        let hold = listener.hold();
        let _socket = std::net::TcpStream::connect((HOST, listener.port())).unwrap();
        called.recv_timeout(limit).expect("a client");
        first.shutdown_background();
        drop(hold);
        let second = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        second.block_on(listener.close());
        done.send(()).unwrap();
    });
    let closed = is_done.recv_timeout(2 * limit);
    assert!(
        closed.is_ok(),
        "the port does not close after a client at the end of its runtime: {closed:?}"
    );
}

/// How long `start` took while another program was being started for half a second.
fn beside_a_slow_start(start: impl FnOnce()) -> std::time::Duration {
    let (begun, wait) = std::sync::mpsc::channel();
    std::thread::scope(|threads| {
        threads.spawn(move || {
            ksp_base::started::spawn_alone(|| {
                begun.send(()).expect("the test waits");
                std::thread::sleep(std::time::Duration::from_millis(500));
            });
        });
        wait.recv().expect("the slow start");
        let from = std::time::Instant::now();
        start();
        from.elapsed()
    })
}

#[tokio::test]
async fn an_ssh_of_a_stream_is_not_started_while_another_program_is() {
    let env = ksp_base::Env::from([("KSPROXY_SSH".to_owned(), "/usr/bin/true".to_owned())]);
    let took = beside_a_slow_start(|| drop(ksp_ssh::stream::TunnelStream::open(&[], &env)));
    assert!(took >= std::time::Duration::from_millis(400), "{took:?}");
}
