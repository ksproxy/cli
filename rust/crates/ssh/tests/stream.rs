//! One stream of a tunnel and its loopback port, against a stand-in ssh: the cases of test/tunnel-stream.test.js.

use ksp_base::session::pid_gone;
use ksp_base::{Env, exec, js, session, started};
use ksp_ssh::listener::{Connect, HOST, Listener, MAX_LISTENER_CONNECTIONS};
use ksp_ssh::stream::{STDERR_CAP, TunnelStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::{sleep, timeout};

mod common;
#[path = "common/tunnels.rs"]
mod tunnels;
#[path = "common/world.rs"]
mod world;
use tunnels::{LINGER, Service, all_gone, last_call, many_bytes, pids, streams, words};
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
    let connect: Arc<Connect> = Arc::new(move || Ok(TunnelStream::open(&args, &env)));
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

/// Waits until nothing answers at the port: another program can have it for a moment, and a drop closes it a little later.
async fn is_shut(port: u16) {
    for _ in 0..1000 {
        if TcpStream::connect((HOST, port)).soon().await.is_err() {
            return;
        }
        sleep(Duration::from_millis(10)).await;
    }
    panic!("port {port} still answers");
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
    is_shut(listener.port()).await;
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
    // The place is free only once the ssh of the one that left is gone.
    let begun = std::time::Instant::now();
    let mut tries = Vec::new();
    while service.open() != 16 && begun.elapsed() < Duration::from_secs(20) {
        let one = std::time::Instant::now();
        let mut new = client(&listener).soon().await;
        let mut refused = false;
        while service.open() != 16 && !refused && one.elapsed() < Duration::from_secs(10) {
            let read = timeout(Duration::from_millis(1), new.read(&mut [0; 64])).await;
            refused = read.is_ok_and(|read| !matches!(read, Ok(1..)));
        }
        tries.push((refused, one.elapsed().as_millis()));
        clients.push(new);
        if refused {
            clients.pop();
            sleep(Duration::from_millis(1)).await;
        }
    }
    let no = tries.iter().filter(|(refused, _)| *refused).count();
    println!("PLACE refused {no} over {} ms, then open after {:?} ms", begun.elapsed().as_millis(), tries.last().map(|t| t.1));
    assert_eq!(service.open(), 16);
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
        Ok(TunnelStream::open(&args, env))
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
    let port = listener.port();
    let hold = listener.hold();
    let mut socket = client(&listener).soon().await;
    says(&mut socket, "ping").soon().await;
    drop(listener);
    is_closed(&mut socket).soon().await;
    until("the end of the ssh", || all_gone(&fake)).await;
    is_shut(port).await;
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
        Ok(stream)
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
