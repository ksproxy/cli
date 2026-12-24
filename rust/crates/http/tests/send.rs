//! `perform` of the three kinds and `doctor` of the two service kinds, against small servers of the test itself: what goes
//! on the wire, where the credential goes, and the limits of a reply.

mod common;

#[path = "../../start/tests/support/ports.rs"]
mod ports;

use common::{Tunneled, object, opened};
use ksp_base::traits::{CallCtx, CheckCtx, Checkup, Kind, Opened, Performed};
use ksp_base::{Env, js};
use ksp_http::elasticsearch::ELASTICSEARCH;
use ksp_http::http::Http;
use ksp_http::rabbitmq::RABBITMQ;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, watch};

const LONG: Duration = Duration::from_secs(20);
const USER: &str = "user-MARKER-17aa";
const SECRET: &str = "pw-MARKER-91c4";

/// What a server does after it read a request.
#[derive(Clone)]
enum Then {
    /// Writes and ends.
    Reply(Vec<u8>),
    /// Says nothing and keeps the connection.
    Silent,
    /// Writes the start, then a byte now and then, without end.
    Drip(Vec<u8>),
}

struct Server {
    port: u16,
    /// Every request that came: head and body.
    requests: mpsc::UnboundedReceiver<String>,
    connections: Arc<AtomicUsize>,
    /// One for each connection that the client ended.
    ended: mpsc::UnboundedReceiver<()>,
}

fn head_end(bytes: &[u8]) -> Option<usize> {
    bytes.windows(4).position(|w| w == b"\r\n\r\n").map(|at| at + 4)
}

/// The request with its body, by the length that its head names.
async fn read_request(socket: &mut TcpStream) -> String {
    let mut got = Vec::new();
    let mut piece = [0; 4096];
    loop {
        if let Some(end) = head_end(&got) {
            let head = String::from_utf8_lossy(&got[..end]).to_ascii_lowercase();
            let length = head
                .lines()
                .find_map(|l| l.strip_prefix("content-length: ")?.parse().ok())
                .unwrap_or(0_usize);
            if got.len() >= end + length {
                break;
            }
        }
        match socket.read(&mut piece).await {
            Ok(0) | Err(_) => break,
            Ok(n) => got.extend_from_slice(&piece[..n]),
        }
    }
    String::from_utf8_lossy(&got).into_owned()
}

async fn serve(then: Then) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
    let port = listener.local_addr().expect("an address").port();
    let (seen, requests) = mpsc::unbounded_channel();
    let (end, ended) = mpsc::unbounded_channel();
    let connections = Arc::new(AtomicUsize::new(0));
    let count = connections.clone();
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            count.fetch_add(1, Ordering::SeqCst);
            let (then, seen, end) = (then.clone(), seen.clone(), end.clone());
            tokio::spawn(async move {
                let request = read_request(&mut socket).await;
                let _ = seen.send(request);
                match then {
                    Then::Reply(reply) => {
                        let _ = socket.write_all(&reply).await;
                        let _ = socket.shutdown().await;
                    }
                    Then::Silent => {}
                    Then::Drip(start) => {
                        let _ = socket.write_all(&start).await;
                        while socket.write_all(b"x").await.is_ok() {
                            tokio::time::sleep(Duration::from_millis(20)).await;
                        }
                    }
                }
                let _ = socket.read_to_end(&mut Vec::new()).await;
                let _ = end.send(());
            });
        }
    });
    Server {
        port,
        requests,
        connections,
        ended,
    }
}

fn reply(status: &str, more: &str, body: &[u8]) -> Vec<u8> {
    let head = format!(
        "HTTP/1.1 {status}\r\n{more}content-length: {}\r\nconnection: close\r\n\r\n",
        body.len()
    );
    [head.as_bytes(), body].concat()
}

fn json_reply(status: &str, body: &str) -> Then {
    Then::Reply(reply(status, "content-type: application/json\r\n", body.as_bytes()))
}

fn target(text: &str) -> ksp_base::Object {
    object(&js::parse(text).expect("JSON"))
}

fn env(pairs: &[(&str, &str)]) -> Env {
    pairs.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect()
}

struct Call {
    time_limit: Duration,
    max_bytes: usize,
    stopped: bool,
}

impl Default for Call {
    fn default() -> Call {
        Call {
            time_limit: LONG,
            max_bytes: 100_000,
            stopped: false,
        }
    }
}

/// One call as the core makes it: `decide`, then `perform`.
async fn perform(kind: &dyn Kind, held: &Opened, secrets: &Env, input: &str, call: Call) -> Result<Performed, String> {
    let input = js::parse(input).expect("JSON");
    let record = held.target.clone();
    let decided = kind.decide(&record, &input, &Env::default());
    let env = Env::default();
    let (_send, stop) = watch::channel(call.stopped);
    let ctx = CallCtx {
        env: &env,
        secrets,
        time_limit: call.time_limit,
        max_bytes: call.max_bytes,
        stop,
        input: &input,
        opened: held,
    };
    kind.perform(&record, &decided, ctx).await
}

fn http_target(port: u16, more: &str) -> Opened {
    let text = format!(r#"{{"name":"g","allow":"any","baseUrl":"http://127.0.0.1:{port}/prefix/"{more}}}"#);
    opened(target(&text))
}

fn header<'a>(request: &'a str, name: &str) -> Vec<&'a str> {
    let head = request.split("\r\n\r\n").next().unwrap_or_default();
    head.lines()
        .filter_map(|line| line.split_once(": "))
        .filter(|(n, _)| n.eq_ignore_ascii_case(name))
        .map(|(_, v)| v)
        .collect()
}

/// The auth of a target, its secrets, and the header and value that go on the wire.
type Form = (
    &'static str,
    &'static [(&'static str, &'static str)],
    &'static str,
    String,
);

#[tokio::test]
async fn each_auth_form_is_on_the_wire_as_one_header() {
    let forms: [Form; 5] = [
        (
            r#","auth":{"bearerEnv":"T"}"#,
            &[("T", SECRET)],
            "authorization",
            format!("Bearer {SECRET}"),
        ),
        (
            r#","auth":{"basicUserEnv":"U","basicPasswordEnv":"P"}"#,
            &[("U", "ann"), ("P", "pw")],
            "authorization",
            "Basic YW5uOnB3".to_owned(),
        ),
        (
            r#","auth":{"headerName":"X-Key","headerEnv":"K"}"#,
            &[("K", SECRET)],
            "x-key",
            SECRET.to_owned(),
        ),
        (
            r#","auth":{"scheme":"GenieKey","tokenEnv":"K"}"#,
            &[("K", SECRET)],
            "authorization",
            format!("GenieKey {SECRET}"),
        ),
        (
            r#","auth":{"scheme":"","tokenEnv":"K"}"#,
            &[("K", SECRET)],
            "authorization",
            SECRET.to_owned(),
        ),
    ];
    for (auth, secrets, name, value) in forms {
        let mut server = serve(json_reply("200 OK", "{}")).await;
        let held = http_target(server.port, auth);
        let done = perform(
            &Http,
            &held,
            &env(secrets),
            r#"{"method":"GET","path":"/x"}"#,
            Call::default(),
        )
        .await;
        assert_eq!(done.expect("a reply").exit_code, Some(0));
        let request = server.requests.recv().await.expect("a request");
        assert_eq!(header(&request, name), [value.as_str()], "{request}");
    }
}

#[tokio::test]
async fn the_request_the_headers_of_the_target_and_the_reply() {
    let mut server = serve(Then::Reply(reply(
        "404 Not Found",
        "content-type: text/plain\r\nset-cookie: sid=1\r\n",
        b"no such thing",
    )))
    .await;
    let held = http_target(
        server.port,
        r#","headers":{"X-Scope-OrgID":"team1","Accept":"application/vnd.test+json"},"secretHeaders":{"DD-API-KEY":"DD"}"#,
    );
    let input = r#"{"method":"POST","path":"/a/b","query":{"q":"a b","n":1},"body":{"size":2}}"#;
    let done = perform(&Http, &held, &env(&[("DD", SECRET)]), input, Call::default()).await;
    let done = done.expect("a reply");
    assert_eq!((done.exit_code, done.http_status), (Some(1), Some(404)));
    assert_eq!(done.stdout, "HTTP 404\ncontent-type: text/plain\n\nno such thing");
    assert_eq!(done.stderr, "");
    let request = server.requests.recv().await.expect("a request");
    assert!(
        request.starts_with("POST /prefix/a/b?q=a+b&n=1 HTTP/1.1\r\n"),
        "{request}"
    );
    assert!(request.ends_with("\r\n\r\n{\"size\":2}"), "{request}");
    assert_eq!(header(&request, "x-scope-orgid"), ["team1"]);
    assert_eq!(header(&request, "accept"), ["application/vnd.test+json"]);
    assert_eq!(header(&request, "dd-api-key"), [SECRET]);
    assert!(header(&request, "authorization").is_empty() && header(&request, "cookie").is_empty());
}

#[tokio::test]
async fn a_redirect_is_not_followed_and_no_header_goes_there() {
    let other = serve(json_reply("200 OK", "{}")).await;
    let moved = format!("location: http://127.0.0.1:{}/x\r\n", other.port);
    for status in [
        "301 Moved",
        "302 Found",
        "303 See Other",
        "307 Temporary",
        "308 Permanent",
    ] {
        let server = serve(Then::Reply(reply(status, &moved, b"elsewhere"))).await;
        let held = http_target(server.port, r#","auth":{"bearerEnv":"T"}"#);
        let secrets = env(&[("T", SECRET)]);
        let done = perform(
            &Http,
            &held,
            &secrets,
            r#"{"method":"GET","path":"/x"}"#,
            Call::default(),
        )
        .await;
        let done = done.expect("a reply");
        assert_eq!(
            done.stderr,
            "the service answered with a redirect, which is not followed\n"
        );
        assert_eq!(done.exit_code, Some(1));
        assert!(
            !done.stdout.contains("127.0.0.1") && !done.stdout.contains(SECRET),
            "{}",
            done.stdout
        );
        assert_eq!(server.connections.load(Ordering::SeqCst), 1);
    }
    assert_eq!(other.connections.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn a_large_a_slow_and_a_silent_reply_end_at_their_limits() {
    let server = serve(Then::Reply(reply("200 OK", "", &vec![b'a'; 500_000]))).await;
    let call = Call {
        max_bytes: 1000,
        ..Call::default()
    };
    let done = perform(
        &Http,
        &http_target(server.port, ""),
        &Env::default(),
        r#"{"method":"GET","path":"/x"}"#,
        call,
    )
    .await;
    let done = done.expect("a reply");
    assert!(done.truncated);
    assert_eq!(
        done.stdout,
        format!("HTTP 200\ncontent-type: (none)\n\n{}", "a".repeat(1000))
    );

    let start = b"HTTP/1.1 200 OK\r\ncontent-length: 100000\r\n\r\n".to_vec();
    for then in [
        Then::Silent,
        Then::Drip(start.clone()),
        Then::Drip(b"HTTP/1.1 200 OK\r\nx: ".to_vec()),
    ] {
        let mut server = serve(then).await;
        let call = Call {
            time_limit: Duration::from_secs(2),
            ..Call::default()
        };
        let started = Instant::now();
        let done = perform(
            &Http,
            &http_target(server.port, ""),
            &Env::default(),
            r#"{"method":"GET","path":"/x"}"#,
            call,
        )
        .await;
        let done = done.expect("an end");
        assert!(done.timed_out && done.exit_code.is_none());
        assert!(started.elapsed() < Duration::from_secs(10));
        // The socket does not outlive the call.
        server.ended.recv().await.expect("an end of the connection");
    }

    let server = serve(Then::Silent).await;
    let call = Call {
        stopped: true,
        ..Call::default()
    };
    let done = perform(
        &Http,
        &http_target(server.port, ""),
        &Env::default(),
        r#"{"method":"GET","path":"/x"}"#,
        call,
    )
    .await;
    assert!(done.expect("an end").timed_out);
    assert_eq!(server.connections.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn a_call_that_is_dropped_closes_its_socket() {
    let mut server = serve(Then::Silent).await;
    let held = http_target(server.port, r#","auth":{"bearerEnv":"T"}"#);
    let secrets = env(&[("T", SECRET)]);
    {
        let running = perform(
            &Http,
            &held,
            &secrets,
            r#"{"method":"GET","path":"/x"}"#,
            Call::default(),
        );
        tokio::select! {
            _ = running => panic!("the server answers nothing"),
            request = server.requests.recv() => assert!(request.is_some()),
        }
    }
    server.ended.recv().await.expect("an end of the connection");
}

#[tokio::test]
async fn a_request_that_cannot_be_read_is_not_sent() {
    let server = serve(json_reply("200 OK", "{}")).await;
    let held = http_target(server.port, "");
    for input in [
        r#"{"method":"GET","path":"/a/../b"}"#,
        r#"{"method":"GET","path":"//example.com"}"#,
        r#"{"path":"/x"}"#,
    ] {
        let done = perform(&Http, &held, &Env::default(), input, Call::default()).await;
        assert!(done.is_err(), "{input}");
    }
    assert_eq!(server.connections.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn a_call_through_a_tunnel_names_the_real_host() {
    let mut server = serve(json_reply("200 OK", "{}")).await;
    let mut held = opened(target(
        r#"{"name":"g","allow":"any","baseUrl":"http://web1.example.com:8080/api/"}"#,
    ));
    let tunnel = Arc::new(Tunneled::to(server.port));
    held.tunnel = Some(tunnel.clone());
    let done = perform(
        &Http,
        &held,
        &Env::default(),
        r#"{"method":"GET","path":"/x"}"#,
        Call::default(),
    )
    .await;
    assert_eq!(done.expect("a reply").exit_code, Some(0));
    let request = server.requests.recv().await.expect("a request");
    assert!(request.starts_with("GET /api/x HTTP/1.1\r\n"), "{request}");
    assert_eq!(header(&request, "host"), ["web1.example.com:8080"]);
    assert_eq!(tunnel.made(), 1);
}

fn service_target(kind: &str, port: u16, auth: &str) -> Opened {
    let text =
        format!(r#"{{"kind":"{kind}","name":"s","allow":"any","baseUrl":"http://127.0.0.1:{port}/","auth":{auth}}}"#);
    opened(target(&text))
}

const BASIC: &str = r#"{"basicUserEnv":"U","basicPasswordEnv":"P"}"#;

#[tokio::test]
async fn the_service_kinds_send_their_auth_and_the_path_as_written() {
    let mut server = serve(json_reply("200 OK", "{}")).await;
    let held = service_target("elasticsearch", server.port, r#"{"apiKeyEnv":"K"}"#);
    let input = r#"{"method":"GET","path":"/logs-*/_search"}"#;
    let done = perform(&ELASTICSEARCH, &held, &env(&[("K", SECRET)]), input, Call::default()).await;
    assert_eq!(done.expect("a reply").exit_code, Some(0));
    let request = server.requests.recv().await.expect("a request");
    assert_eq!(header(&request, "authorization"), [format!("ApiKey {SECRET}").as_str()]);

    let held = service_target("rabbitmq", server.port, BASIC);
    let input = r#"{"method":"GET","path":"/api/queues/%2f/orders"}"#;
    let secrets = env(&[("U", "ann"), ("P", "pw")]);
    perform(&RABBITMQ, &held, &secrets, input, Call::default())
        .await
        .expect("a reply");
    let request = server.requests.recv().await.expect("a request");
    assert!(
        request.starts_with("GET /api/queues/%2f/orders HTTP/1.1\r\n"),
        "{request}"
    );
    assert_eq!(header(&request, "authorization"), ["Basic YW5uOnB3"]);
}

async fn doctor(
    kind: &dyn Kind,
    held: &Opened,
    secrets: &Env,
    time_limit: Duration,
    stop: watch::Receiver<bool>,
) -> Checkup {
    let env = Env::default();
    let ctx = CheckCtx {
        env: &env,
        secrets,
        time_limit,
        stop,
        opened: held,
        extra_ca_bundle: None,
    };
    kind.doctor(ctx).await
}

async fn checked(kind: &dyn Kind, name: &str, then: Then, auth: &str) -> (bool, String) {
    let server = serve(then).await;
    let held = service_target(name, server.port, auth);
    let secrets = env(&[("U", USER), ("P", SECRET), ("K", SECRET)]);
    let (_send, stop) = watch::channel(false);
    let checkup = doctor(kind, &held, &secrets, LONG, stop).await;
    for leak in [USER, SECRET] {
        assert!(!checkup.detail.contains(leak), "{}", checkup.detail);
    }
    (checkup.ok, checkup.detail)
}

async fn es(then: Then) -> (bool, String) {
    checked(&ELASTICSEARCH, "elasticsearch", then, BASIC).await
}

async fn mq(then: Then) -> (bool, String) {
    checked(&RABBITMQ, "rabbitmq", then, BASIC).await
}

fn said(ok: bool, detail: &str) -> (bool, String) {
    (ok, detail.to_owned())
}

#[tokio::test]
async fn the_doctor_of_elasticsearch() {
    let mut server = serve(json_reply("200 OK", r#"{"status":"yellow"}"#)).await;
    let held = service_target("elasticsearch", server.port, BASIC);
    let (_send, stop) = watch::channel(false);
    let checkup = doctor(&ELASTICSEARCH, &held, &env(&[("U", "ann"), ("P", "pw")]), LONG, stop).await;
    assert_eq!((checkup.ok, checkup.detail.as_str()), (true, "cluster yellow"));
    let request = server.requests.recv().await.expect("a request");
    assert!(request.starts_with("GET /_cluster/health HTTP/1.1\r\n"), "{request}");
    assert_eq!(header(&request, "authorization"), ["Basic YW5uOnB3"]);

    let green = json_reply("200 OK", r#"{"status":"green"}"#);
    let key = checked(&ELASTICSEARCH, "elasticsearch", green, r#"{"apiKeyEnv":"K"}"#).await;
    assert_eq!(key, said(true, "cluster green"));

    let echo = format!("denied {USER} {SECRET}");
    for (status, why) in [
        ("401 Unauthorized", "authentication failed"),
        ("403 Forbidden", "not allowed"),
    ] {
        let code = &status[..3];
        let detail = format!("HTTP {code} from GET /_cluster/health: {why}");
        assert_eq!(es(json_reply(status, &echo)).await, said(false, &detail));
    }
    let failed = "HTTP 503 from GET /_cluster/health";
    assert_eq!(es(json_reply("503 Unavailable", "{}")).await, said(false, failed));
    let moved = Then::Reply(reply("302 Found", "location: http://elsewhere.example.com/\r\n", b""));
    assert_eq!(es(moved).await, said(false, "HTTP 302 from GET /_cluster/health"));
    let odd = "HTTP 200 from GET /_cluster/health, but the answer was not as expected";
    let secret = format!(r#"{{"status":"{SECRET}"}}"#);
    let big = format!(r#"{{"status":"green","pad":"{}"}}"#, "x".repeat(100_000));
    for body in ["not json", "null", &secret, "{}", &big] {
        assert_eq!(es(json_reply("200 OK", body)).await, said(false, odd));
    }
}

#[tokio::test]
async fn the_doctor_of_rabbitmq() {
    let long = "n".repeat(500);
    for name in [USER, SECRET, "ops-reader", &long] {
        let body = format!(r#"{{"name":"{name}"}}"#);
        assert_eq!(mq(json_reply("200 OK", &body)).await, said(true, "the user is known"));
    }
    let odd = "HTTP 200 from GET /api/whoami, but the answer was not as expected";
    for body in [r#"{"name":""}"#, r#"{"name":7}"#, "{}", "null"] {
        assert_eq!(mq(json_reply("200 OK", body)).await, said(false, odd));
    }
    let refused = "HTTP 401 from GET /api/whoami: authentication failed";
    assert_eq!(mq(json_reply("401 Unauthorized", "{}")).await, said(false, refused));
}

#[tokio::test]
async fn a_doctor_with_no_service_no_answer_or_a_stop() {
    // A port that stays without a service: one that the system gave and got back can go to another test at once.
    let port = ports::free_port();
    let secrets = env(&[("U", USER), ("P", SECRET)]);
    for (kind, name) in [(&ELASTICSEARCH, "elasticsearch"), (&RABBITMQ, "rabbitmq")] {
        let held = service_target(name, port, BASIC);
        let (_send, stop) = watch::channel(false);
        let checkup = doctor(kind, &held, &secrets, LONG, stop).await;
        assert_eq!(checkup.detail, "could not connect: the connection was refused");

        let mut server = serve(Then::Silent).await;
        let held = service_target(name, server.port, BASIC);
        let (_send, stop) = watch::channel(false);
        let slow = doctor(kind, &held, &secrets, Duration::from_secs(2), stop).await;
        assert_eq!((slow.ok, slow.detail.as_str()), (false, "timed out"));
        server.requests.recv().await.expect("the first request");

        let (send, stop) = watch::channel(false);
        let running = doctor(kind, &held, &secrets, LONG, stop);
        let stopping = async {
            server.requests.recv().await.expect("the request");
            send.send(true).expect("a receiver");
        };
        let (checkup, ()) = tokio::join!(running, stopping);
        assert_eq!((checkup.ok, checkup.detail.as_str()), (false, "stopped"));
    }
}

/// A target that a hand edited can give one name in `headers`, `secretHeaders` and `auth`, in any letter case: each name
/// goes out once, with the value that Node would send, the auth over the secret one over the plain one.
#[tokio::test]
async fn a_header_name_given_twice_is_sent_once() {
    let cases = [
        (
            r#","auth":{"bearerEnv":"T"},"headers":{"Authorization":"plain","X-A":"1","x-a":"2"},"secretHeaders":{"AUTHORIZATION":"S","X-a":"S"}"#,
            "authorization",
            "Bearer token-value",
            "secret-value",
        ),
        (
            r#","auth":{"headerName":"X-A","headerEnv":"T"},"headers":{"x-a":"plain"},"secretHeaders":{"X-A":"S"}"#,
            "x-a",
            "token-value",
            "token-value",
        ),
    ];
    for (more, name, value, x_a) in cases {
        let mut server = serve(json_reply("200 OK", "{}")).await;
        let held = http_target(server.port, more);
        let secrets = env(&[("T", "token-value"), ("S", "secret-value")]);
        let done = perform(
            &Http,
            &held,
            &secrets,
            r#"{"method":"GET","path":"/x"}"#,
            Call::default(),
        )
        .await;
        assert_eq!(done.expect("a reply").exit_code, Some(0));
        let request = server.requests.recv().await.expect("a request");
        assert_eq!(header(&request, name), [value], "{request}");
        assert_eq!(header(&request, "x-a"), [x_a], "{request}");
    }
}

/// An https target on a port that speaks no TLS: nothing of the request, and no credential, is sent in the clear.
#[tokio::test]
async fn an_https_request_sends_nothing_in_the_clear() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
    let port = listener.local_addr().expect("an address").port();
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.expect("a connection");
        let _ = socket.write_all(b"HTTP/1.1 400 Bad Request\r\n\r\n").await;
        let mut got = Vec::new();
        let _ = socket.read_to_end(&mut got).await;
        String::from_utf8_lossy(&got).into_owned()
    });
    let text =
        format!(r#"{{"name":"g","allow":"any","baseUrl":"https://127.0.0.1:{port}/","auth":{{"bearerEnv":"T"}}}}"#);
    let held = opened(target(&text));
    let secrets = env(&[("T", SECRET)]);
    let input = r#"{"method":"GET","path":"/x"}"#;
    let done = perform(&Http, &held, &secrets, input, Call::default()).await;
    let done = done.expect("an end");
    assert_eq!(done.stderr, "the service could not be reached\n");
    let got = server.await.expect("the server");
    assert!(!got.contains(SECRET) && !got.contains("GET /x"), "{got}");
}
