//! test/sql-service-relay.test.js and test/oracle-relay.test.js, the parts that are the relay's own: here the TLS
//! handshake is a stand-in that says "hello" and reads "ok"; the certificate is checked by the connection of `ksp-base`.

use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

/// The stand-in handshake; `fails` from that one on, counted from 1.
fn hello(count: Arc<AtomicUsize>, fails: usize) -> Connector {
    Arc::new(move |mut stream: Box<dyn Duplex>| {
        let number = count.fetch_add(1, Ordering::SeqCst) + 1;
        Box::pin(async move {
            if number >= fails {
                return Err(io::Error::other("the certificate is refused"));
            }
            stream.write_all(b"hello").await?;
            stream.flush().await?;
            let mut answer = [0; 2];
            stream.read_exact(&mut answer).await?;
            Ok(stream)
        })
    })
}

/// A server that answers each "hello" with "ok" and then runs `after` on the connection.
async fn server<F, Fut>(after: F) -> u16
where
    F: Fn(TcpStream) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = ()> + Send + 'static,
{
    let listener = TcpListener::bind((HOST, 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let after = &after;
            let mut hello = [0; 5];
            if socket.read_exact(&mut hello).await.is_err() {
                continue;
            }
            socket.write_all(b"ok").await.unwrap();
            tokio::spawn(after(socket));
        }
    });
    port
}

fn to(port: u16, stop: watch::Receiver<bool>) -> Server<'static> {
    Server {
        address: HOST,
        port,
        name: "db.example.com",
        checked: false,
        ca_file: None,
        second_handshake: None,
        time: Duration::from_secs(20),
        stop,
    }
}

fn never() -> watch::Receiver<bool> {
    watch::channel(false).1
}

async fn echo(mut socket: TcpStream) {
    let mut line = [0; 4];
    while socket.read_exact(&mut line).await.is_ok() {
        socket.write_all(&[b"pong ", &line[..]].concat()).await.ok();
    }
}

async fn ping(port: u16) -> Vec<u8> {
    let mut client = TcpStream::connect((HOST, port)).await.unwrap();
    // The relay may close before all is written.
    client.write_all(b"ping").await.ok();
    client.shutdown().await.ok();
    let mut answer = Vec::new();
    client.read_to_end(&mut answer).await.ok();
    answer
}

#[tokio::test]
async fn the_client_talks_to_a_loopback_port_and_each_connection_gets_a_session_of_its_own() {
    let count = Arc::new(AtomicUsize::new(0));
    let port = server(echo).await;
    let relay = open_with(to(port, never()), hello(count.clone(), 9))
        .await
        .expect("open");
    assert_eq!(count.load(Ordering::SeqCst), 1);
    assert_eq!(ping(relay.port()).await, b"pong ping");
    assert_eq!(ping(relay.port()).await, b"pong ping");
    assert_eq!(count.load(Ordering::SeqCst), 3);
}

#[tokio::test]
async fn a_dropped_relay_ends_the_connections_of_the_client() {
    let port = server(echo).await;
    let relay = open_with(to(port, never()), hello(Arc::default(), 9))
        .await
        .expect("open");
    let mut client = TcpStream::connect((HOST, relay.port())).await.unwrap();
    client.write_all(b"ping").await.unwrap();
    let mut answer = [0; 9];
    client.read_exact(&mut answer).await.unwrap();
    drop(relay);
    assert_eq!(client.read(&mut answer).await.unwrap_or(0), 0);
}

#[tokio::test]
async fn nothing_of_the_client_is_sent_to_a_connection_that_does_not_verify() {
    let got = Arc::new(Mutex::new(Vec::new()));
    let seen = got.clone();
    let port = server(move |mut socket: TcpStream| {
        let seen = seen.clone();
        async move {
            let mut all = Vec::new();
            socket.read_to_end(&mut all).await.ok();
            seen.lock().unwrap().extend(all);
        }
    })
    .await;
    let relay = open_with(to(port, never()), hello(Arc::default(), 2))
        .await
        .expect("open");
    assert_eq!(ping(relay.port()).await, b"");
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(got.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_first_connection_that_does_not_verify_opens_no_relay_and_a_server_that_is_not_there_is_named() {
    let port = server(echo).await;
    let failed = open_with(to(port, never()), hello(Arc::default(), 1)).await.map(drop);
    assert_eq!(
        failed,
        Err(Failed::Refused {
            error: "the certificate is refused".to_owned(),
            no_tls: false
        })
    );
    // Port 1 is no port that a test takes.
    let Err(Failed::Refused { error, no_tls }) = open_with(to(1, never()), hello(Arc::default(), 9)).await else {
        panic!("open");
    };
    assert_eq!((error.as_str(), no_tls), ("connect ECONNREFUSED 127.0.0.1:1", false));
}

/// A server that takes a connection and says nothing.
async fn silent() -> u16 {
    let listener = TcpListener::bind((HOST, 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        let mut held = Vec::new();
        loop {
            held.push(listener.accept().await.unwrap().0);
        }
    });
    port
}

#[tokio::test]
async fn a_server_that_never_answers_ends_at_the_time_limit_or_at_a_stop() {
    let port = silent().await;
    let mut slow = to(port, never());
    slow.time = Duration::from_millis(100);
    let done = open_with(slow, hello(Arc::default(), 9)).await.map(drop);
    assert_eq!(done, Err(Failed::TimedOut));
    let (send, stop) = watch::channel(false);
    let began = std::time::Instant::now();
    let later = async {
        tokio::time::sleep(Duration::from_millis(100)).await;
        send.send_replace(true);
    };
    let (done, ()) = tokio::join!(open_with(to(port, stop.clone()), hello(Arc::default(), 9)), later);
    assert_eq!(done.map(drop), Err(Failed::TimedOut));
    assert!(began.elapsed() < Duration::from_secs(10));
    let already = open_with(to(port, stop), hello(Arc::default(), 9)).await;
    assert_eq!(already.map(drop), Err(Failed::TimedOut));
}

#[test]
fn a_ca_file_that_is_gone_is_named() {
    let server = Server {
        checked: true,
        ca_file: Some("/no/such/ca.pem"),
        ..to(1, never())
    };
    let Err(Failed::Refused { error, .. }) = connector(&server).map(drop) else {
        panic!("made");
    };
    assert_eq!(error, "ENOENT: no such file or directory, open '/no/such/ca.pem'");
}

#[test]
fn a_certificate_that_is_refused_is_said_in_the_words_of_node() {
    let coded = |code| io::Error::other(code);
    assert_eq!(words(&coded("x"), "db1"), "x");
}

/// "A" asks for a second handshake, "P" passes, "W" waits for more.
fn choose(bytes: &[u8]) -> Choice {
    match bytes.first() {
        Some(b'A') if bytes.len() < 2 => Choice::Wait,
        Some(b'A') => Choice::Again,
        Some(b'P') => Choice::Pass,
        _ => Choice::Refuse,
    }
}

/// What the server of `renegotiation` does: it waits for the client, sends `first` in two parts, and, when a second
/// handshake comes, answers it and sends `second`.
async fn asking(mut socket: TcpStream, first: &'static [u8], second: &'static [u8], speaks_first: bool) {
    let mut ping = [0; 4];
    if !speaks_first && socket.read_exact(&mut ping).await.is_err() {
        return;
    }
    socket.write_all(&first[..1]).await.ok();
    tokio::time::sleep(Duration::from_millis(20)).await;
    socket.write_all(&first[1..]).await.ok();
    let mut hello = [0; 5];
    if socket.read_exact(&mut hello).await.is_ok() && &hello == b"hello" {
        socket.write_all(b"ok").await.ok();
        socket.write_all(second).await.ok();
    }
}

async fn renegotiation(
    first: &'static [u8],
    second: &'static [u8],
    speaks_first: bool,
    fails: usize,
) -> (Vec<u8>, usize) {
    let count = Arc::new(AtomicUsize::new(0));
    let port = server(move |socket| asking(socket, first, second, speaks_first)).await;
    let mut to = to(port, never());
    to.second_handshake = Some(choose);
    let relay = open_with(to, hello(count.clone(), fails)).await.expect("open");
    let mut client = TcpStream::connect((HOST, relay.port())).await.unwrap();
    if !speaks_first {
        client.write_all(b"ping").await.unwrap();
    }
    let mut answer = Vec::new();
    let read = tokio::time::timeout(Duration::from_secs(1), client.read_to_end(&mut answer)).await;
    read.map(Result::ok).ok();
    (answer, count.load(Ordering::SeqCst))
}

#[tokio::test]
async fn a_second_handshake_comes_on_the_same_connection_and_the_bytes_that_asked_for_it_follow_it() {
    let (answer, count) = renegotiation(b"AA", b"Pdone", false, 9).await;
    // The first check, the session of the client and its second one.
    assert_eq!((answer.as_slice(), count), (&b"AAPdone"[..], 3));
}

#[tokio::test]
async fn a_second_handshake_is_not_started_before_the_client_wrote() {
    let (answer, count) = renegotiation(b"AA", b"Pdone", true, 9).await;
    assert_eq!((answer.as_slice(), count), (&b""[..], 2));
}

#[tokio::test]
async fn a_second_handshake_that_fails_ends_the_connection_and_the_client_gets_nothing() {
    let (answer, count) = renegotiation(b"AA", b"Pdone", false, 3).await;
    assert_eq!((answer.as_slice(), count), (&b""[..], 3));
}

#[tokio::test]
async fn there_is_no_third_handshake_and_what_the_kind_refuses_ends_the_connection() {
    let (answer, count) = renegotiation(b"AA", b"AA", false, 9).await;
    assert_eq!((answer.as_slice(), count), (&b"AA"[..], 3));
    let (answer, count) = renegotiation(b"XX", b"", false, 9).await;
    assert_eq!((answer.as_slice(), count), (&b""[..], 2));
}

#[tokio::test]
async fn after_the_first_bytes_passed_nothing_is_looked_at() {
    let (answer, count) = renegotiation(b"PA", b"", false, 9).await;
    assert_eq!((answer.as_slice(), count), (&b"PA"[..], 2));
}

#[tokio::test]
async fn at_most_sixteen_connections_are_open_at_once_and_any_other_is_closed_at_once() {
    let port = server(echo).await;
    let relay = open_with(to(port, never()), hello(Arc::default(), 99))
        .await
        .expect("open");
    let mut held = Vec::new();
    for _ in 0..16 {
        let mut client = TcpStream::connect((HOST, relay.port())).await.unwrap();
        client.write_all(b"ping").await.unwrap();
        let mut answer = [0; 9];
        client.read_exact(&mut answer).await.unwrap();
        held.push(client);
    }
    assert_eq!(ping(relay.port()).await, b"");
    held.pop();
    // The place is free once the relay saw the end of that connection; until then it closes each new one at once.
    let again = async {
        while ping(relay.port()).await != b"pong ping" {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(20), again)
        .await
        .expect("a place is free again");
}

#[tokio::test]
async fn a_server_that_answers_no_tls_is_said_to_offer_none() {
    let listener = TcpListener::bind((HOST, 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut first = [0; 1];
            socket.read_exact(&mut first).await.ok();
            socket.write_all(b"HTTP/1.1 400 Bad Request\r\n\r\n").await.ok();
            let mut rest = Vec::new();
            socket.read_to_end(&mut rest).await.ok();
        }
    });
    for checked in [false, true] {
        let server = Server {
            checked,
            ..to(port, never())
        };
        let Err(Failed::Refused { no_tls, .. }) = open(server).await else {
            panic!("open");
        };
        assert!(no_tls);
    }
}

/// Both ways are read and written at once: a server that answers sixteen times what it is sent, while the client still
/// sends, stands still otherwise.
#[tokio::test]
async fn a_relay_that_may_renegotiate_passes_much_both_ways_at_once() {
    const SENT: usize = 30 << 20;
    let port = server(|mut socket: TcpStream| async move {
        socket.write_all(b"P").await.ok();
        let mut chunk = vec![0; 64 * 1024];
        while let Ok(n @ 1..) = socket.read(&mut chunk).await {
            for _ in 0..16 {
                if socket.write_all(&chunk[..n]).await.is_err() {
                    return;
                }
            }
        }
    })
    .await;
    let mut to = to(port, never());
    to.second_handshake = Some(choose);
    let relay = open_with(to, hello(Arc::default(), 9)).await.expect("open");
    let client = TcpStream::connect((HOST, relay.port())).await.unwrap();
    let (mut from, mut into) = client.into_split();
    let send = async move {
        let chunk = vec![b'x'; 64 * 1024];
        for _ in 0..SENT / chunk.len() {
            into.write_all(&chunk).await.unwrap();
        }
        into.shutdown().await.unwrap();
    };
    let receive = async move {
        let mut got = 0;
        let mut chunk = vec![0; 64 * 1024];
        while let Ok(n @ 1..) = from.read(&mut chunk).await {
            got += n;
        }
        got
    };
    let (got, ()) = tokio::time::timeout(Duration::from_secs(60), async { tokio::join!(receive, send) })
        .await
        .expect("it stands still");
    assert_eq!(got, 1 + 16 * SENT);
}

/// The client ends what it sends before the first bytes of the server: the whole answer still reaches it.
#[tokio::test]
async fn a_client_that_ended_before_the_first_bytes_passed_gets_the_whole_answer() {
    let port = server(|mut socket: TcpStream| async move {
        let mut all = Vec::new();
        socket.read_to_end(&mut all).await.ok();
        socket.write_all(b"P").await.ok();
        tokio::time::sleep(Duration::from_millis(50)).await;
        socket.write_all(&all).await.ok();
    })
    .await;
    let mut to = to(port, never());
    to.second_handshake = Some(choose);
    let relay = open_with(to, hello(Arc::default(), 9)).await.expect("open");
    assert_eq!(ping(relay.port()).await, b"Pping");
}

/// A server that takes the first bytes of the client and ends: with `reset`, by a reset of the connection.
async fn ending(reset: bool) -> u16 {
    let listener = TcpListener::bind((HOST, 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            if reset {
                // What is not read when the socket closes makes the system reset the connection.
                socket.read_exact(&mut [0; 1]).await.ok();
                tokio::time::sleep(Duration::from_millis(50)).await;
            } else {
                assert!(socket.read(&mut [0; 16 * 1024]).await.is_ok_and(|read| read > 0));
                socket.shutdown().await.ok();
                socket.read_to_end(&mut Vec::new()).await.ok();
            }
        }
    });
    port
}

#[tokio::test]
async fn a_connection_that_is_cut_in_the_handshake_is_said_in_the_words_of_node() {
    for (reset, said) in [
        (
            false,
            "Client network socket disconnected before secure TLS connection was established",
        ),
        (true, "read ECONNRESET"),
    ] {
        let failed = open(to(ending(reset).await, never())).await.map(drop);
        assert_eq!(
            failed,
            Err(Failed::Refused {
                error: said.to_owned(),
                no_tls: false
            })
        );
    }
}

#[test]
fn a_server_that_is_not_reached_is_named_by_its_address_as_node_names_it() {
    let ip = |text: &str| text.parse::<IpAddr>().unwrap();
    let said = |code, addresses: &[IpAddr]| not_reached(code, "db1.example.com", addresses, 9042);
    let one = [ip("192.0.2.1")];
    assert_eq!(
        said(Some("ECONNREFUSED"), &one).as_deref(),
        Some("connect ECONNREFUSED 192.0.2.1:9042")
    );
    assert_eq!(
        said(Some("ETIMEDOUT"), &[one[0], one[0]]).as_deref(),
        Some("connect ETIMEDOUT 192.0.2.1:9042")
    );
    let two = [ip("192.0.2.1"), ip("192.0.2.2")];
    assert_eq!(said(Some("ECONNREFUSED"), &two).as_deref(), Some("ECONNREFUSED"));
    assert_eq!(
        said(Some("ENOTFOUND"), &[]).as_deref(),
        Some("getaddrinfo ENOTFOUND db1.example.com")
    );
    assert_eq!(said(None, &one), None);
}
