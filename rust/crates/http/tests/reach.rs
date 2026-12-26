//! reach.js, the doctor check of the http kind, against small servers of the test itself. A handshake that passes, and one
//! that fails on a certificate, need a TLS server: they are listed in CASES.md.

mod common;
#[path = "../../start/tests/support/ports.rs"]
mod ports;

use common::{Tunneled, object, opened};
use ksp_base::traits::{Boxed, CheckCtx, Checkup, Duplex, Kind, Tunnel};
use ksp_base::{Env, answers, js};
use ksp_http::http::Http;
use ksp_http::reach::{code_of, host_answers};
use std::io;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt, ReadBuf};
use tokio::net::TcpListener;
use tokio::sync::watch;

const LONG: Duration = Duration::from_secs(20);
const TIMED_OUT: &str = "in time, or the check was stopped";

fn stop() -> (watch::Sender<bool>, watch::Receiver<bool>) {
    watch::channel(false)
}

async fn listen() -> (TcpListener, u16) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
    let port = listener.local_addr().expect("an address").port();
    (listener, port)
}

/// Every byte that one connection gets until it ends.
fn read_all(listener: TcpListener) -> tokio::task::JoinHandle<Vec<u8>> {
    tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.expect("a connection");
        let mut got = Vec::new();
        let _ = socket.read_to_end(&mut got).await;
        got
    })
}

/// Reads the request of one connection, writes the pieces, and ends it when `end` is set; gives the request.
fn answer(listener: TcpListener, pieces: Vec<&'static [u8]>, end: bool) -> tokio::task::JoinHandle<String> {
    tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.expect("a connection");
        let mut request = Vec::new();
        let mut byte = [0];
        while !request.ends_with(b"\r\n\r\n") && socket.read(&mut byte).await.unwrap_or(0) == 1 {
            request.push(byte[0]);
        }
        for piece in pieces {
            let _ = socket.write_all(piece).await;
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        if end {
            let _ = socket.shutdown().await;
        }
        let _ = socket.read_to_end(&mut Vec::new()).await;
        String::from_utf8_lossy(&request).into_owned()
    })
}

async fn check(url: &str, limit: Duration, tunnel: Option<&Tunneled>) -> Checkup {
    let (_send, stop) = stop();
    let tunnel = tunnel.map(|t| t as &dyn ksp_base::traits::Tunnel);
    host_answers(url, limit, stop, tunnel).await
}

fn ok(checkup: &Checkup) -> (bool, &str) {
    (checkup.ok, checkup.detail.as_str())
}

#[test]
fn a_code_is_shown_only_in_its_plain_form() {
    answers::check("kinds.http.reach", "codeOf", |a| {
        Ok(code_of(a[0].get("code").and_then(serde_json::Value::as_str)).into())
    });
}

#[tokio::test]
async fn a_host_that_answers_on_its_port_and_no_request_is_sent() {
    let (listener, port) = listen().await;
    let got = read_all(listener);
    let checkup = check(&format!("http://127.0.0.1:{port}/api/"), LONG, None).await;
    assert_eq!(ok(&checkup), (true, "host answers"));
    assert_eq!(got.await.expect("the server"), b"");
}

#[tokio::test]
async fn an_ipv6_host() {
    // A machine without IPv6 has nothing to answer; the unit test of reach.rs holds the brackets.
    let Ok(listener) = TcpListener::bind("[::1]:0").await else {
        return;
    };
    let port = listener.local_addr().expect("an address").port();
    let checkup = check(&format!("http://[::1]:{port}/"), LONG, None).await;
    assert_eq!(ok(&checkup), (true, "host answers"));
}

#[tokio::test]
async fn a_host_that_is_down_and_a_name_that_does_not_resolve() {
    let port = ports::free_port();
    let checkup = check(&format!("http://127.0.0.1:{port}/"), LONG, None).await;
    let down = format!("the host did not answer on port {port} (ECONNREFUSED)");
    assert_eq!(ok(&checkup), (false, down.as_str()));
    for (url, port) in [
        ("http://no-such-host.invalid/", 80),
        ("https://no-such-host.invalid/", 443),
    ] {
        let checkup = check(url, LONG, None).await;
        let start = format!("the host did not answer on port {port} (");
        assert!(!checkup.ok && checkup.detail.starts_with(&start), "{}", checkup.detail);
    }
}

#[tokio::test]
async fn no_handshake_in_time_and_a_stop() {
    let (listener, port) = listen().await;
    // The connection is taken and the handshake is never answered.
    let silent = tokio::spawn(async move {
        let mut taken = Vec::new();
        while let Ok((socket, _)) = listener.accept().await {
            taken.push(socket);
        }
    });
    let url = format!("https://127.0.0.1:{port}/");
    let timed_out = format!("no answer on port {port} {TIMED_OUT}");
    let checkup = check(&url, Duration::from_secs(2), None).await;
    assert_eq!(ok(&checkup), (false, timed_out.as_str()));

    let (send, stopped) = stop();
    send.send(true).expect("a receiver");
    let checkup = host_answers(&url, LONG, stopped, None).await;
    assert_eq!(ok(&checkup), (false, timed_out.as_str()));
    silent.abort();
}

#[tokio::test]
async fn through_a_tunnel_over_plain_http() {
    let (listener, port) = listen().await;
    let server = answer(listener, vec![b"HTTP/1.1 405 Method Not Allowed\r\n\r\n"], false);
    let tunnel = Tunneled::to(port);
    let checkup = check("http://web1.example.com:8080/api/", LONG, Some(&tunnel)).await;
    assert_eq!(ok(&checkup), (true, "host answers"));
    assert_eq!(
        server.await.expect("the server"),
        "OPTIONS * HTTP/1.1\r\nhost: web1.example.com:8080\r\nconnection: close\r\n\r\n"
    );

    let cases: [(Vec<&'static [u8]>, bool, bool, &str); 4] = [
        (
            vec![b"SSH-2.0-OpenSSH_9.6\r\n"],
            false,
            false,
            "no HTTP answer from port 80 through the tunnel (not HTTP)",
        ),
        (
            vec![],
            true,
            false,
            "no HTTP answer from port 80 through the tunnel (closed)",
        ),
        (
            vec![b"HTT"],
            true,
            false,
            "no HTTP answer from port 80 through the tunnel (closed)",
        ),
        (vec![b"H", b"T", b"T", b"P", b"/", b"1"], false, true, "host answers"),
    ];
    for (pieces, end, good, detail) in cases {
        let (listener, port) = listen().await;
        let server = answer(listener, pieces, end);
        let checkup = check("http://web1.example.com/", LONG, Some(&Tunneled::to(port))).await;
        assert_eq!(ok(&checkup), (good, detail));
        server.await.expect("the server");
    }
}

#[tokio::test]
async fn a_tunnel_with_no_answer_in_time_no_stream_or_a_stop_before_it() {
    let (listener, port) = listen().await;
    let server = answer(listener, vec![], false);
    let started = Instant::now();
    let checkup = check(
        "http://web1.example.com/",
        Duration::from_secs(2),
        Some(&Tunneled::to(port)),
    )
    .await;
    let timed_out = format!("no answer on port 80 {TIMED_OUT}");
    assert_eq!(ok(&checkup), (false, timed_out.as_str()));
    assert!(started.elapsed() < Duration::from_secs(10));
    // The server's read ends: the stream is closed with the check.
    server.await.expect("the server");

    let none = Tunneled::failing();
    let checkup = check("http://web1.example.com/", LONG, Some(&none)).await;
    let failed = "no connection from port 80 through the tunnel (error)";
    assert_eq!(ok(&checkup), (false, failed));

    // Without a port in the URL, https is port 443.
    let checkup = check("https://web1.example.com/", LONG, Some(&Tunneled::failing())).await;
    let failed = "no connection from port 443 through the tunnel (error)";
    assert_eq!(ok(&checkup), (false, failed));

    let unused = Tunneled::to(port);
    let (send, stopped) = stop();
    send.send(true).expect("a receiver");
    let checkup = host_answers("http://web1.example.com/", LONG, stopped, Some(&unused)).await;
    assert!(!checkup.ok);
    assert_eq!(unused.made(), 0);
}

#[tokio::test]
async fn a_check_that_is_dropped_closes_its_socket() {
    let (listener, port) = listen().await;
    let (seen, ready) = tokio::sync::oneshot::channel();
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.expect("a connection");
        let mut first = [0];
        socket.read_exact(&mut first).await.expect("the request");
        seen.send(()).expect("a test");
        let _ = socket.read_to_end(&mut Vec::new()).await;
    });
    let tunnel = Tunneled::to(port);
    let running = check("http://web1.example.com/", LONG, Some(&tunnel));
    tokio::select! {
        _ = running => panic!("the server answers nothing"),
        ready = ready => ready.expect("the server"),
    }
    server.await.expect("the socket ends");
}

#[tokio::test]
async fn the_doctor_of_the_http_kind_asks_the_host_of_its_address() {
    let (listener, port) = listen().await;
    let got = read_all(listener);
    let target = js::parse(&format!(
        r#"{{"kind":"http","name":"g","baseUrl":"http://127.0.0.1:{port}/api/"}}"#
    ));
    let opened = opened(object(&target.expect("JSON")));
    let env = Env::default();
    let (_send, stop) = stop();
    let ctx = CheckCtx {
        env: &env,
        secrets: &env,
        time_limit: LONG,
        stop,
        opened: &opened,
        extra_ca_bundle: None,
    };
    let checkup = Http.doctor(ctx).await;
    assert_eq!(ok(&checkup), (true, "host answers"));
    assert_eq!(got.await.expect("the server"), b"");
}

/// A stream that was reset: every write and read fails so.
struct Reset;

impl tokio::io::AsyncRead for Reset {
    fn poll_read(self: Pin<&mut Self>, _: &mut Context<'_>, _: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Err(io::Error::from_raw_os_error(libc::ECONNRESET)))
    }
}

impl tokio::io::AsyncWrite for Reset {
    fn poll_write(self: Pin<&mut Self>, _: &mut Context<'_>, _: &[u8]) -> Poll<io::Result<usize>> {
        Poll::Ready(Err(io::Error::from_raw_os_error(libc::ECONNRESET)))
    }

    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

struct ResetTunnel;

impl Tunnel for ResetTunnel {
    fn connect(&self) -> Boxed<'_, Result<Box<dyn Duplex>, String>> {
        Box::pin(async { Ok(Box::new(Reset) as Box<dyn Duplex>) })
    }
}

#[tokio::test]
async fn a_stream_that_fails_says_its_code_and_an_address_that_cannot_be_read_is_not_checked() {
    let (_send, stopped) = stop();
    let checkup = host_answers("http://web1.example.com/", LONG, stopped, Some(&ResetTunnel)).await;
    let reset = "no HTTP answer from port 80 through the tunnel (ECONNRESET)";
    assert_eq!(ok(&checkup), (false, reset));
    let (_send, stopped) = stop();
    let checkup = host_answers("https://web1.example.com/", LONG, stopped, Some(&ResetTunnel)).await;
    let start = "no TLS answer from port 443 through the tunnel (";
    assert!(!checkup.ok && checkup.detail.starts_with(start), "{}", checkup.detail);
    let checkup = check("no address", LONG, None).await;
    assert_eq!(ok(&checkup), (false, "the address cannot be read"));
}

#[tokio::test]
async fn a_server_that_speaks_no_tls_fails_the_handshake() {
    let (listener, port) = listen().await;
    let server = answer_at_once(listener, b"HTTP/1.1 400 Bad Request\r\n\r\n");
    let checkup = check(&format!("https://127.0.0.1:{port}/"), LONG, None).await;
    let start = format!("the TLS handshake with port {port} failed (");
    assert!(!checkup.ok && checkup.detail.starts_with(&start), "{}", checkup.detail);
    server.await.expect("the server");

    for (greeting, end) in [(&b"HTTP/1.1 400 Bad Request\r\n\r\n"[..], false), (b"", true)] {
        let (listener, port) = listen().await;
        let server = if end {
            tokio::spawn(async move { drop(listener.accept().await) })
        } else {
            answer_at_once(listener, greeting)
        };
        let checkup = check("https://web1.example.com/", LONG, Some(&Tunneled::to(port))).await;
        let start = "no TLS answer from port 443 through the tunnel (";
        assert!(!checkup.ok && checkup.detail.starts_with(start), "{}", checkup.detail);
        server.await.expect("the server");
    }
}

/// Writes `greeting` to one connection without reading it, and reads until it ends.
fn answer_at_once(listener: TcpListener, greeting: &'static [u8]) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.expect("a connection");
        let _ = socket.write_all(greeting).await;
        let _ = socket.read_to_end(&mut Vec::new()).await;
    })
}
