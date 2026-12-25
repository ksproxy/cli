use super::*;
use crate::answers::{self, Thrown};
use crate::http::request::{RequestOptions, read_request};
use crate::js;
use crate::traits::{Boxed, Duplex};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tokio::task::JoinHandle;

// One copy for each test file that asks for a port: the locks keep them apart.
#[allow(clippy::duplicate_mod)]
#[path = "../../../../start/tests/support/ports.rs"]
mod ports;

const MODULE: &str = "kinds.engines.http";

/// What a server does after it read a request.
#[derive(Clone, Copy)]
enum Then {
    /// Writes these bytes and waits for the client to close.
    Stays(&'static str),
    /// Writes these bytes and closes.
    Ends(&'static str),
}

struct Server {
    port: u16,
    /// Each request as it came, one char per byte.
    requests: Arc<Mutex<Vec<String>>>,
    /// The connections that the client closed.
    closed: Arc<Mutex<usize>>,
    task: JoinHandle<()>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn read_one(socket: &mut TcpStream) -> String {
    let mut got: Vec<u8> = Vec::new();
    let mut piece = [0; 4096];
    loop {
        let text: String = got.iter().map(|&b| char::from(b)).collect();
        if let Some((head, body)) = text.split_once("\r\n\r\n") {
            let length = head
                .split("\r\n")
                .find_map(|line| line.strip_prefix("content-length: "));
            if body.len() >= length.map_or(0, |n| n.parse().unwrap()) {
                return text;
            }
        }
        match socket.read(&mut piece).await {
            Ok(n) if n > 0 => got.extend(&piece[..n]),
            _ => return text,
        }
    }
}

async fn server(then: Then) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let requests = Arc::new(Mutex::new(Vec::new()));
    let closed = Arc::new(Mutex::new(0));
    let (seen, done) = (requests.clone(), closed.clone());
    let task = tokio::spawn(async move {
        let mut connections = tokio::task::JoinSet::new();
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let (seen, done) = (seen.clone(), done.clone());
            connections.spawn(async move {
                let request = read_one(&mut socket).await;
                seen.lock().unwrap().push(request);
                let (reply, ends) = match then {
                    Then::Stays(reply) => (reply, false),
                    Then::Ends(reply) => (reply, true),
                };
                let bytes: Vec<u8> = reply.chars().map(|c| u8::try_from(c).unwrap()).collect();
                let _ = socket.write_all(&bytes).await;
                if !ends {
                    let mut rest = Vec::new();
                    let _ = socket.read_to_end(&mut rest).await;
                    *done.lock().unwrap() += 1;
                }
            });
        }
    });
    Server {
        port,
        requests,
        closed,
        task,
    }
}

async fn until(check: impl Fn() -> bool, what: &str) {
    for _ in 0..500 {
        if check() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("not in time: {what}");
}

fn request(value: Value) -> Request {
    read_request(&value, RequestOptions::default()).unwrap()
}

fn headers(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter().map(|(n, v)| ((*n).to_owned(), (*v).to_owned())).collect()
}

struct Options {
    base: String,
    headers: Vec<(String, String)>,
    timeout: Duration,
    max_bytes: usize,
    stop: Option<Stop>,
}

fn options(port: u16) -> Options {
    Options {
        base: format!("http://127.0.0.1:{port}/p/"),
        headers: Vec::new(),
        timeout: Duration::from_secs(5),
        max_bytes: 262_144,
        stop: None,
    }
}

async fn run(options: &Options, input: Value) -> Sent {
    let request = request(input);
    let call = Call {
        base_url: &options.base,
        headers: &options.headers,
        request: &request,
        timeout: options.timeout,
        max_bytes: options.max_bytes,
        stop: options.stop.clone(),
        tunnel: None,
    };
    send(call).await.unwrap()
}

fn get() -> Value {
    json!({"method": "GET", "path": "/x"})
}

const OK: &str = "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: 2\r\n\r\n{}";

#[tokio::test]
async fn the_request_on_the_wire_has_the_headers_of_fetch_in_their_order() {
    let server = server(Then::Stays(OK)).await;
    let host = format!("host: 127.0.0.1:{}", server.port);
    let head = |first: &str, more: &[&str]| {
        let tail = [
            "accept-language: *",
            "sec-fetch-mode: cors",
            "user-agent: node",
            "accept-encoding: gzip, deflate",
        ];
        let mut lines = vec![first, &host, "connection: close"];
        lines.extend(more);
        lines.extend(tail);
        lines.join("\r\n")
    };
    let accept = "accept: application/json, */*";
    let last = || server.requests.lock().unwrap().last().unwrap().clone();
    let mut to = options(server.port);

    to.headers = headers(&[("authorization", "Bearer tok-1")]);
    run(&to, json!({"method": "GET", "path": "/x", "query": {"q": "a b"}})).await;
    let want = head("GET /p/x?q=a+b HTTP/1.1", &["authorization: Bearer tok-1", accept]);
    assert_eq!(last(), format!("{want}\r\n\r\n"));

    to.headers = headers(&[("x-api-key", "  k-1 \t")]);
    run(&to, json!({"method": "POST", "path": "/x", "body": {"a": "é"}})).await;
    let want = head(
        "POST /p/x HTTP/1.1",
        &["x-api-key: k-1", accept, "content-type: application/json"],
    );
    let body: String = r#"{"a":"é"}"#.bytes().map(char::from).collect();
    assert_eq!(last(), format!("{want}\r\ncontent-length: 10\r\n\r\n{body}"));

    // A token with spaces at its ends loses those of the end of the header only; a value of spaces only is sent empty.
    to.headers = headers(&[("authorization", "Bearer  tok-2 ")]);
    run(&to, get()).await;
    let want = head("GET /p/x HTTP/1.1", &["authorization: Bearer  tok-2", accept]);
    assert_eq!(last(), format!("{want}\r\n\r\n"));
    to.headers = headers(&[("x-api-key", "   ")]);
    run(&to, get()).await;
    let want = head("GET /p/x HTTP/1.1", &["x-api-key: ", accept]);
    assert_eq!(last(), format!("{want}\r\n\r\n"));

    to.headers = Vec::new();
    for method in ["POST", "PUT", "PATCH"] {
        run(&to, json!({"method": method, "path": "/x"})).await;
        let want = head(&format!("{method} /p/x HTTP/1.1"), &[accept]);
        assert_eq!(last(), format!("{want}\r\ncontent-length: 0\r\n\r\n"), "{method}");
    }
    for method in ["DELETE", "HEAD", "OPTIONS"] {
        run(&to, json!({"method": method, "path": "/x"})).await;
        let want = head(&format!("{method} /p/x HTTP/1.1"), &[accept]);
        assert_eq!(last(), format!("{want}\r\n\r\n"), "{method}");
    }
    for method in ["DELETE", "GET"] {
        run(&to, json!({"method": method, "path": "/x", "body": [1]})).await;
        let want = head(
            &format!("{method} /p/x HTTP/1.1"),
            &[accept, "content-type: application/json"],
        );
        assert_eq!(last(), format!("{want}\r\ncontent-length: 3\r\n\r\n[1]"), "{method}");
    }
    // A header of the target takes the place of the one that fetch added, and is not sent twice.
    to.headers = headers(&[("accept", "text/plain"), ("user-agent", "mine")]);
    run(&to, get()).await;
    let text = last();
    assert_eq!(text.matches("user-agent:").count(), 1);
    assert!(
        text.contains("connection: close\r\naccept: text/plain\r\nuser-agent: mine\r\naccept-language: *\r\n"),
        "{text}"
    );
}

fn answer(sent: &Sent) -> (Option<i32>, &str, &str, Option<u16>) {
    let p = &sent.performed;
    (p.exit_code, &p.stdout, &p.stderr, p.http_status)
}

async fn reply_to(then: Then, method: &str) -> Sent {
    let server = server(then).await;
    run(&options(server.port), json!({"method": method, "path": "/x"})).await
}

const NO_REPLY: (Option<i32>, &str, &str, Option<u16>) = (Some(1), "", "the service could not be reached\n", None);

#[tokio::test]
async fn the_reply_is_the_status_the_content_type_and_the_body() {
    let sent = reply_to(Then::Stays(OK), "GET").await;
    assert_eq!(
        answer(&sent),
        (Some(0), "HTTP 200\ncontent-type: application/json\n\n{}", "", Some(200))
    );
    assert!(sent.performed.own_stderr && !sent.performed.truncated && !sent.performed.cut_off);

    let two = "HTTP/1.1 404 Not Found\r\nContent-Type: a\t\u{85}\u{e9}/b\r\ncontent-type: c\r\nset-cookie: S\r\ncontent-length: 2\r\n\r\nno";
    let sent = reply_to(Then::Stays(two), "GET").await;
    assert_eq!(
        answer(&sent),
        (Some(1), "HTTP 404\ncontent-type: a\u{e9}/b, c\n\nno", "", Some(404))
    );

    let sent = reply_to(Then::Stays(OK), "HEAD").await;
    assert_eq!(
        answer(&sent),
        (Some(0), "HTTP 200\ncontent-type: application/json\n\n", "", Some(200))
    );

    let plain = "HTTP/1.1 200 OK\r\n\r\nto the end";
    let sent = reply_to(Then::Ends(plain), "GET").await;
    assert_eq!(
        answer(&sent),
        (Some(0), "HTTP 200\ncontent-type: (none)\n\nto the end", "", Some(200))
    );

    let early = "HTTP/1.1 102 Processing\r\n\r\nHTTP/1.1 201 Made\r\ncontent-length: 1\r\n\r\n.";
    let sent = reply_to(Then::Stays(early), "GET").await;
    assert_eq!(
        answer(&sent),
        (Some(0), "HTTP 201\ncontent-type: (none)\n\n.", "", Some(201))
    );
}

#[tokio::test]
async fn a_redirect_is_not_followed_and_its_body_not_shown() {
    let moved =
        "HTTP/1.1 302 Found\r\nlocation: http://192.0.2.9/\r\ncontent-type: t\r\ncontent-length: 5\r\n\r\nthere";
    let sent = reply_to(Then::Stays(moved), "GET").await;
    assert_eq!(
        answer(&sent),
        (
            Some(1),
            "HTTP 302\ncontent-type: t\n\n",
            "the service answered with a redirect, which is not followed\n",
            Some(302)
        )
    );
    assert!(!sent.performed.own_stderr);
}

#[tokio::test]
async fn a_reply_that_is_no_answer_counts_as_no_reply() {
    for reply in [
        "HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 200 OK\r\ncontent-length: 0\r\n\r\n",
        "HTTP/1.1 101 Switching\r\nconnection: upgrade\r\nupgrade: x\r\n\r\n",
        "HTTP/1.1 099 Low\r\ncontent-length: 0\r\n\r\n",
        "nonsense\r\n\r\n",
        "HTTP/1.1 200 OK\r\ncontent-type: a\x01\r\ncontent-length: 0\r\n\r\n",
    ] {
        assert_eq!(answer(&reply_to(Then::Stays(reply), "GET").await), NO_REPLY, "{reply}");
    }
    let sent = reply_to(Then::Ends(""), "GET").await;
    assert_eq!(answer(&sent), NO_REPLY);
    assert_eq!(sent.reason, Some("the connection was closed by the other side"));

    let port = ports::free_port();
    let sent = run(&options(port), get()).await;
    assert_eq!(answer(&sent), NO_REPLY);
    assert_eq!(sent.reason, Some("the connection was refused"));
}

#[tokio::test]
async fn a_head_of_a_reply_has_a_limit_and_many_headers_are_taken() {
    let many: &'static str = String::leak(format!(
        "HTTP/1.1 200 OK\r\n{}content-length: 0\r\n\r\n",
        "a: b\r\n".repeat(500)
    ));
    assert_eq!(reply_to(Then::Stays(many), "GET").await.performed.exit_code, Some(0));
    let long: &'static str = String::leak(format!(
        "HTTP/1.1 200 OK\r\nx: {}\r\ncontent-length: 0\r\n\r\n",
        "v".repeat(17_000)
    ));
    assert_eq!(answer(&reply_to(Then::Stays(long), "GET").await), NO_REPLY);
}

#[tokio::test]
async fn a_body_is_cut_at_the_limit_and_one_that_breaks_off_is_said() {
    let server = server(Then::Stays("HTTP/1.1 200 OK\r\ncontent-length: 9\r\n\r\n123456789")).await;
    let mut to = options(server.port);
    to.max_bytes = 4;
    let sent = run(&to, get()).await;
    assert_eq!(sent.performed.stdout, "HTTP 200\ncontent-type: (none)\n\n1234");
    assert!(sent.performed.truncated && !sent.performed.cut_off);
    assert_eq!(sent.performed.exit_code, Some(0));
    until(
        || *server.closed.lock().unwrap() == 1,
        "the connection of a reply cut at the limit closed",
    )
    .await;

    for short in [
        "HTTP/1.1 200 OK\r\ncontent-length: 9\r\n\r\npart",
        "HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\n4\r\npart\r\n",
    ] {
        let sent = reply_to(Then::Ends(short), "GET").await;
        let want = (
            Some(1),
            "HTTP 200\ncontent-type: (none)\n\npart",
            "the reply was cut off\n",
            Some(200),
        );
        assert_eq!(answer(&sent), want, "{short}");
        assert!(sent.performed.cut_off);
    }
}

#[tokio::test]
async fn the_time_limit_and_the_stop_end_the_wait_and_close_the_connection() {
    let timed_out = |sent: &Sent| {
        let p = &sent.performed;
        assert_eq!((p.exit_code, p.stderr.as_str(), p.timed_out), (None, "", true));
    };
    let silent = server(Then::Stays("")).await;
    let mut to = options(silent.port);
    to.timeout = Duration::from_millis(200);
    let sent = run(&to, get()).await;
    timed_out(&sent);
    assert_eq!((sent.performed.stdout.as_str(), sent.performed.http_status), ("", None));
    until(|| *silent.closed.lock().unwrap() == 1, "closed after the time").await;

    let half = server(Then::Stays("HTTP/1.1 200 OK\r\ncontent-length: 9\r\n\r\npart")).await;
    to = options(half.port);
    to.timeout = Duration::from_millis(300);
    let sent = run(&to, get()).await;
    timed_out(&sent);
    assert_eq!(sent.performed.stdout, "HTTP 200\ncontent-type: (none)\n\npart");
    assert_eq!(sent.performed.http_status, Some(200));

    let waiting = server(Then::Stays("")).await;
    to = options(waiting.port);
    let (end, stop) = watch::channel(false);
    to.stop = Some(stop);
    let seen = waiting.requests.clone();
    let stopper = async {
        until(|| !seen.lock().unwrap().is_empty(), "the request came").await;
        end.send(true).unwrap();
    };
    let (sent, ()) = tokio::join!(run(&to, get()), stopper);
    timed_out(&sent);

    // A stop that came before the start makes no connection.
    let sent = run(&to, get()).await;
    timed_out(&sent);
    assert_eq!(waiting.requests.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_send_that_is_given_up_closes_its_connection() {
    let server = server(Then::Stays("")).await;
    let to = options(server.port);
    let seen = server.requests.clone();
    tokio::select! {
        _ = run(&to, get()) => panic!("no reply comes"),
        () = until(|| !seen.lock().unwrap().is_empty(), "the request came") => {}
    }
    until(
        || *server.closed.lock().unwrap() == 1,
        "closed when the future was dropped",
    )
    .await;
}

struct Fixed(u16, Arc<Mutex<usize>>);

impl Tunnel for Fixed {
    fn connect(&self) -> Boxed<'_, Result<Box<dyn Duplex>, String>> {
        Box::pin(async {
            *self.1.lock().unwrap() += 1;
            let socket = TcpStream::connect(("127.0.0.1", self.0))
                .await
                .map_err(|e| e.to_string())?;
            Ok(Box::new(socket) as Box<dyn Duplex>)
        })
    }
}

#[tokio::test]
async fn a_target_behind_a_tunnel_is_asked_over_a_stream_of_it() {
    let server = server(Then::Stays(OK)).await;
    let tunnel = Fixed(server.port, Arc::default());
    let request = request(get());
    let call = Call {
        base_url: "http://db1.example.com:9200/",
        headers: &[],
        request: &request,
        timeout: Duration::from_secs(5),
        max_bytes: 100,
        stop: None,
        tunnel: Some(&tunnel),
    };
    assert_eq!(send(call).await.unwrap().performed.exit_code, Some(0));
    assert!(server.requests.lock().unwrap()[0].starts_with("GET /x HTTP/1.1\r\nhost: db1.example.com:9200\r\n"));
    assert_eq!(*tunnel.1.lock().unwrap(), 1);
}

#[test]
fn the_url_functions_answer_as_node() {
    let pairs = |v: &Value| -> Vec<(String, String)> {
        let list = v.as_array().unwrap();
        list.iter()
            .map(|p| (p[0].as_str().unwrap().to_owned(), p[1].as_str().unwrap().to_owned()))
            .collect()
    };
    answers::check(MODULE, "buildUrl", |a| {
        let segments: Vec<String> = a[1]
            .as_array()
            .ok_or("no segments")?
            .iter()
            .map(|s| s.as_str().unwrap().to_owned())
            .collect();
        build_url(a[0].as_str().ok_or("no base")?, &segments, &pairs(&a[2]))
            .map(Value::from)
            .map_err(|refusal| Thrown::with_short(refusal.reason, refusal.short))
    });
    answers::check(MODULE, "urlAddress", |a| {
        Ok(url_address(a[0].as_str().ok_or("no url")?).into())
    });
}

/// A kind awaits `send` inside `perform`, whose future must be `Send`.
#[test]
fn the_future_of_a_send_can_move_between_threads() {
    fn movable<T: Send>(_: &T) {}
    let request = request(get());
    let future = send(Call {
        base_url: "http://web1/",
        headers: &[],
        request: &request,
        timeout: Duration::from_secs(1),
        max_bytes: 1,
        stop: None,
        tunnel: None,
    });
    movable(&future);
}

#[test]
fn a_base_url_is_validated_as_node_does() {
    answers::check(MODULE, "validateBaseUrl", |a| {
        validate_base_url(&a[0], a[1].as_str().ok_or("no place")?)
            .map(Value::from)
            .map_err(|error| error.0.into())
    });
}

#[tokio::test]
async fn an_https_target_whose_certificate_is_not_trusted_gets_no_request_and_the_reason_is_said() {
    use rustls::pki_types::pem::PemObject;
    use rustls::pki_types::{CertificateDer, PrivateKeyDer};
    let all = js::parse(include_str!("../../../tests/data/tls-cases.json")).unwrap();
    let part = |part: &str| all["certificates"]["own-leaf"][part].as_str().unwrap().to_owned();
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            vec![CertificateDer::from_pem_slice(part("pem").as_bytes()).unwrap()],
            PrivateKeyDer::from_pem_slice(part("key").as_bytes()).unwrap(),
        )
        .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut to = options(0);
    to.base = format!("https://127.0.0.1:{}/", listener.local_addr().unwrap().port());
    let serve = async {
        let (socket, _) = listener.accept().await.unwrap();
        let tls = tokio_rustls::TlsAcceptor::from(Arc::new(config)).accept(socket).await;
        assert!(tls.is_err(), "the client ended the handshake");
    };
    let (sent, ()) = tokio::join!(run(&to, get()), serve);
    assert_eq!(answer(&sent), NO_REPLY);
    assert!(
        sent.reason
            .unwrap()
            .starts_with("the server's certificate is not trusted")
    );
}

fn proxies(list: &[(&str, &str)]) -> Proxies {
    let mut env: crate::Env = list.iter().map(|(n, v)| ((*n).to_owned(), (*v).to_owned())).collect();
    env.insert("NODE_USE_ENV_PROXY".into(), "1".into());
    Proxies::from_env(&env)
}

async fn through(proxies: &Proxies, base: &str, input: Value) -> Sent {
    let mut to = options(0);
    to.base = base.into();
    to.headers = headers(&[("authorization", "Bearer tok")]);
    let request = request(input);
    let call = Call {
        base_url: &to.base,
        headers: &to.headers,
        request: &request,
        timeout: Duration::from_secs(5),
        max_bytes: 1000,
        stop: None,
        tunnel: None,
    };
    send_through(call, proxies).await.unwrap()
}

const AUTH: &str = "proxy-authorization: Basic dXNAZXI6cGFzc3dvcmQx\r\n";

#[tokio::test]
async fn a_plain_request_goes_to_the_proxy_with_the_whole_address_as_node_sends_it() {
    let proxy = server(Then::Stays(OK)).await;
    let address = format!("http://us%40er:password1@127.0.0.1:{}", proxy.port);
    let used = proxies(&[("http_proxy", &address)]);
    let input = json!({"method": "POST", "path": "/x", "query": {"a": "1"}, "body": {"k": 1}});
    for (base, host) in [
        ("http://web1.invalid/p/", "web1.invalid"),
        ("http://web1.invalid:8080/p/", "web1.invalid:8080"),
        ("http://[2001:db8::1]:90/p/", "[2001:db8::1]:90"),
    ] {
        let sent = through(&used, base, input.clone()).await;
        assert_eq!(sent.performed.exit_code, Some(0), "{base}");
        let want = format!(
            "POST http://{host}/p/x?a=1 HTTP/1.1\r\nhost: {host}\r\nconnection: close\r\nauthorization: Bearer tok\r\n\
             accept: application/json, */*\r\ncontent-type: application/json\r\naccept-language: *\r\n\
             sec-fetch-mode: cors\r\nuser-agent: node\r\naccept-encoding: gzip, deflate\r\ncontent-length: 7\r\n\
             {AUTH}proxy-connection: close\r\n\r\n{{\"k\":1}}"
        );
        assert_eq!(*proxy.requests.lock().unwrap().last().unwrap(), want);
    }
}

#[tokio::test]
async fn the_login_of_a_proxy_is_hidden_in_what_comes_back() {
    let shows = "HTTP/1.1 407 No\r\ncontent-type: password1\r\ncontent-length: 29\r\n\r\ngot dXNAZXI6cGFzc3dvcmQx, no.";
    let proxy = server(Then::Stays(shows)).await;
    let address = format!("http://us%40er:password1@127.0.0.1:{}", proxy.port);
    let sent = through(&proxies(&[("http_proxy", &address)]), "http://web1.invalid/", get()).await;
    assert_eq!(
        sent.performed.stdout,
        "HTTP 407\ncontent-type: [hidden]\n\ngot [hidden], no."
    );
}

#[tokio::test]
async fn an_https_request_asks_the_proxy_for_a_tunnel_and_goes_on_only_after_200() {
    for reply in [
        "HTTP/1.1 407 No\r\n\r\n",
        "HTTP/1.1 201 ok\r\n\r\n",
        "nonsense\r\n\r\n",
        "",
    ] {
        let proxy = server(Then::Ends(reply)).await;
        let address = format!("http://us%40er:password1@127.0.0.1:{}", proxy.port);
        let sent = through(&proxies(&[("https_proxy", &address)]), "https://web1.invalid/p/", get()).await;
        assert_eq!(answer(&sent), NO_REPLY, "{reply}");
        let want = format!("CONNECT web1.invalid:443 HTTP/1.1\r\n{AUTH}host: web1.invalid:443\r\n\r\n");
        assert_eq!(*proxy.requests.lock().unwrap(), [want]);
    }
    // The http proxy is used for https when no https proxy is given; without a login there is no header of one.
    let proxy = server(Then::Ends("")).await;
    let address = format!("http://127.0.0.1:{}", proxy.port);
    through(
        &proxies(&[("HTTP_PROXY", &address)]),
        "https://web1.invalid:8443/",
        get(),
    )
    .await;
    let want = "CONNECT web1.invalid:8443 HTTP/1.1\r\nhost: web1.invalid:8443\r\n\r\n";
    assert_eq!(*proxy.requests.lock().unwrap(), [want]);
    // An IPv6 address keeps its brackets.
    let proxy = server(Then::Ends("")).await;
    let address = format!("http://127.0.0.1:{}", proxy.port);
    through(&proxies(&[("https_proxy", &address)]), "https://[::1]/b/", get()).await;
    let want = "CONNECT [::1]:443 HTTP/1.1\r\nhost: [::1]:443\r\n\r\n";
    assert_eq!(*proxy.requests.lock().unwrap(), [want]);
    // Node takes "200" only with a space or the end of the line behind it.
    for reply in [
        "HTTP/1.1 200x\r\n\r\n",
        "HTTP/1.1 2000 ok\r\n\r\n",
        "HTTP/1.1 200\tok\r\n\r\n",
    ] {
        let proxy = server(Then::Stays(reply)).await;
        let address = format!("http://127.0.0.1:{}", proxy.port);
        let sent = through(&proxies(&[("https_proxy", &address)]), "https://web1.invalid/", get()).await;
        assert_eq!(answer(&sent), NO_REPLY, "{reply}");
        assert_eq!(proxy.requests.lock().unwrap().len(), 1, "{reply}");
    }
    for line in ["HTTP/1.1 200\r\n\r\n", "HTTP/1.0 200 ok\r\n\r\n", "HTTP/1.1 200\n\r\n"] {
        assert!(granted_line(line.as_bytes()), "{line}");
    }
}

#[tokio::test]
async fn inside_the_tunnel_of_a_proxy_the_request_goes_over_tls_without_the_login() {
    use rustls::pki_types::pem::PemObject;
    use rustls::pki_types::{CertificateDer, PrivateKeyDer};
    crate::http::tls::trust_the_test_root();
    let all = js::parse(include_str!("../../../tests/data/tls-cases.json")).unwrap();
    let part = |part: &str| all["certificates"]["direct"][part].as_str().unwrap().to_owned();
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            vec![CertificateDer::from_pem_slice(part("pem").as_bytes()).unwrap()],
            PrivateKeyDer::from_pem_slice(part("key").as_bytes()).unwrap(),
        )
        .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!(
        "http://us%40er:password1@127.0.0.1:{}",
        listener.local_addr().unwrap().port()
    );
    let serve = async {
        let (mut socket, _) = listener.accept().await.unwrap();
        let connect = read_one(&mut socket).await;
        assert!(connect.starts_with("CONNECT web1.example.com:443 "));
        socket.write_all(b"HTTP/1.0 200 ok\r\nx: y\r\n\r\n").await.unwrap();
        let mut tls = tokio_rustls::TlsAcceptor::from(Arc::new(config))
            .accept(socket)
            .await
            .unwrap();
        let mut got = vec![0; 4096];
        let n = tls.read(&mut got).await.unwrap();
        tls.write_all(OK.as_bytes()).await.unwrap();
        tls.flush().await.unwrap();
        String::from_utf8_lossy(&got[..n]).into_owned()
    };
    let used = proxies(&[("https_proxy", &address)]);
    let (sent, got) = tokio::join!(through(&used, "https://web1.example.com/", get()), serve);
    assert_eq!(sent.performed.exit_code, Some(0));
    assert!(
        got.starts_with("GET /x HTTP/1.1\r\nhost: web1.example.com\r\n"),
        "{got}"
    );
    assert!(got.contains("accept-encoding: br, gzip, deflate\r\n"));
    assert!(!got.contains("proxy-"));
}

#[tokio::test]
async fn a_host_of_no_proxy_is_asked_direct_and_a_tunnel_never_uses_a_proxy() {
    let server = server(Then::Stays(OK)).await;
    let nowhere = proxies(&[("http_proxy", "http://127.0.0.1:1"), ("no_proxy", "127.0.0.1")]);
    let base = format!("http://127.0.0.1:{}/", server.port);
    assert_eq!(through(&nowhere, &base, get()).await.performed.exit_code, Some(0));
    assert!(server.requests.lock().unwrap()[0].starts_with("GET /x HTTP/1.1\r\n"));

    let used = proxies(&[("http_proxy", "http://u:password99@127.0.0.1:1")]);
    let tunnel = Fixed(server.port, Arc::default());
    let request = request(get());
    let call = Call {
        base_url: "http://db1.example.com/",
        headers: &[],
        request: &request,
        timeout: Duration::from_secs(5),
        max_bytes: 100,
        stop: None,
        tunnel: Some(&tunnel),
    };
    assert_eq!(send_through(call, &used).await.unwrap().performed.exit_code, Some(0));
    let got = server.requests.lock().unwrap().last().unwrap().clone();
    assert!(got.starts_with("GET /x HTTP/1.1\r\n") && !got.contains("proxy-"));
}

#[tokio::test]
async fn a_head_of_16384_bytes_of_status_text_names_and_values_is_too_long() {
    for (value, taken) in [(16_384 - 2 - 1 - 1, true), (16_384 - 2 - 1, false)] {
        // "OK", the name "x" and its value.
        let reply: &'static str = String::leak(format!("HTTP/1.1 200 OK\r\nx: {}\r\n\r\n", "v".repeat(value)));
        let sent = reply_to(Then::Ends(reply), "HEAD").await;
        assert_eq!(sent.performed.exit_code == Some(0), taken, "{value}");
    }
    let reason: &'static str = String::leak(format!("HTTP/1.1 200 {}\r\n\r\n", "s".repeat(16_384)));
    assert_eq!(answer(&reply_to(Then::Ends(reason), "HEAD").await), NO_REPLY);
}

/// Random bases and paths with what Node gives: tests/data/make-http-url-cases.mjs.
#[test]
fn random_addresses_are_built_as_node_builds_them() {
    use std::io::Read as _;
    let file = std::env::var("KSP_HTTP_URL_CASES")
        .unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/http-url-cases.json.gz").to_owned());
    let mut text = String::new();
    flate2::read::GzDecoder::new(std::fs::File::open(file).unwrap())
        .read_to_string(&mut text)
        .unwrap();
    let cases = js::parse(&text).unwrap();
    let text = |v: &Value| v.as_str().unwrap().to_owned();
    let mut odd = Vec::new();
    let mut count = 0;
    for case in cases.as_array().unwrap() {
        count += 1;
        let base = text(&case[0]);
        let segments: Vec<String> = case[1].as_array().unwrap().iter().map(text).collect();
        let query: Vec<(String, String)> = case[2]
            .as_array()
            .unwrap()
            .iter()
            .map(|pair| (text(&pair[0]), text(&pair[1])))
            .collect();
        let built = build_url(&base, &segments, &query).ok();
        let address = url_address(&base);
        if built.as_deref() != case[3].as_str() || Some(address.as_str()) != case[4].as_str() {
            odd.push(format!("{case} gave {built:?} {address}"));
        }
    }
    assert!(count >= 4000);
    assert!(odd.is_empty(), "{} differ: {:#?}", odd.len(), &odd[..odd.len().min(5)]);
}

// Review 41 of send, against Node: a method that is none of GET, HEAD, DELETE, OPTIONS and TRACE says that it sends no
// body, in Node's spelling and as the last header.
#[tokio::test]
async fn a_method_of_an_own_word_without_a_body_says_its_length_as_node_does() {
    let server = server(Then::Stays(OK)).await;
    let to = options(server.port);
    for method in ["PROPFIND", "MKCOL", "REPORT", "SEARCH", "PURGE", "LOCK", "FOO"] {
        run(&to, json!({"method": method, "path": "/x"})).await;
        let got = server.requests.lock().unwrap().last().unwrap().clone();
        assert!(
            got.ends_with("accept-encoding: gzip, deflate\r\nContent-Length: 0\r\n\r\n"),
            "{got}"
        );
    }
    run(&to, json!({"method": "PROPFIND", "path": "/x", "body": [1]})).await;
    let got = server.requests.lock().unwrap().last().unwrap().clone();
    assert!(
        got.ends_with("content-length: 3\r\n\r\n[1]") && !got.contains("Content-Length"),
        "{got}"
    );
    let used = proxies(&[(
        "http_proxy",
        &format!("http://us%40er:password1@127.0.0.1:{}", server.port),
    )]);
    through(&used, "http://web1.invalid/", json!({"method": "PURGE", "path": "/x"})).await;
    let got = server.requests.lock().unwrap().last().unwrap().clone();
    assert!(
        got.ends_with("proxy-connection: close\r\nContent-Length: 0\r\n\r\n"),
        "{got}"
    );
}

#[tokio::test]
async fn the_first_thousand_headers_of_a_reply_are_read_and_no_more() {
    let reply = |before: usize, last: &str, body: &str| -> &'static str {
        String::leak(format!(
            "HTTP/1.1 200 OK\r\n{}{last}\r\n{body}",
            "a: b\r\n".repeat(before)
        ))
    };
    let headers = "content-type: t\r\ncontent-length: 2\r\n";
    let sent = reply_to(Then::Ends(reply(999, headers, "abcd")), "GET").await;
    assert_eq!(sent.performed.stdout, "HTTP 200\ncontent-type: t\n\nab");
    // The length counts wherever it stands.
    let sent = reply_to(Then::Ends(reply(1000, headers, "abcd")), "GET").await;
    assert_eq!(sent.performed.stdout, "HTTP 200\ncontent-type: (none)\n\nab");
    let sent = reply_to(Then::Ends(reply(2500, "content-encoding: gzip\r\n", "plain")), "GET").await;
    assert_eq!(sent.performed.stdout, "HTTP 200\ncontent-type: (none)\n\nplain");
    let long: &'static str = String::leak(format!(
        "HTTP/1.1 200 OK\r\nx: {}\r\ncontent-length: 2\r\n\r\nab",
        "v".repeat(16_366)
    ));
    assert_eq!(answer(&reply_to(Then::Ends(long), "GET").await), NO_REPLY);
}

#[tokio::test]
async fn a_server_that_keeps_sending_early_replies_is_given_up() {
    let reply = |early: usize| -> &'static str {
        let interim = "HTTP/1.1 103 Early Hints\r\nlink: </a>\r\n\r\n".repeat(early);
        String::leak(format!(
            "{interim}HTTP/1.1 200 OK\r\ncontent-type: t\r\ncontent-length: 2\r\n\r\nab"
        ))
    };
    let sent = reply_to(Then::Ends(reply(100)), "GET").await;
    assert_eq!(sent.performed.stdout, "HTTP 200\ncontent-type: t\n\nab");
    assert_eq!(answer(&reply_to(Then::Ends(reply(101)), "GET").await), NO_REPLY);
    assert_eq!(answer(&reply_to(Then::Stays(reply(100_000)), "GET").await), NO_REPLY);
}

// A connection may take a part of the head only.
#[tokio::test]
async fn the_capitals_are_there_however_few_bytes_a_write_takes() {
    let head = b"FOO / HTTP/1.1\r\nhost: h\r\ncontent-length: 0\r\n\r\n";
    for room in [1, 3, 7, 1000] {
        let (near, mut far) = tokio::io::duplex(room);
        let mut stream = watched::Watched::new(Box::new(near), watched::Head::default(), true);
        let write = async {
            stream.write_all(head).await.unwrap();
            drop(stream);
        };
        let mut got = Vec::new();
        let (read, ()) = tokio::join!(far.read_to_end(&mut got), write);
        read.unwrap();
        assert_eq!(got, b"FOO / HTTP/1.1\r\nhost: h\r\nContent-Length: 0\r\n\r\n", "{room}");
    }
}

#[tokio::test]
async fn a_proxy_over_tls_is_sent_a_plain_request_inside_it() {
    use rustls::pki_types::pem::PemObject;
    use rustls::pki_types::{CertificateDer, PrivateKeyDer};
    crate::http::tls::trust_the_test_root();
    let all = js::parse(include_str!("../../../tests/data/tls-cases.json")).unwrap();
    let part = |part: &str| all["certificates"]["address"][part].as_str().unwrap().to_owned();
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            vec![CertificateDer::from_pem_slice(part("pem").as_bytes()).unwrap()],
            PrivateKeyDer::from_pem_slice(part("key").as_bytes()).unwrap(),
        )
        .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!(
        "https://us%40er:password1@127.0.0.1:{}",
        listener.local_addr().unwrap().port()
    );
    let serve = async {
        let (socket, _) = listener.accept().await.unwrap();
        let mut tls = tokio_rustls::TlsAcceptor::from(Arc::new(config))
            .accept(socket)
            .await
            .unwrap();
        let mut got = vec![0; 4096];
        let n = tls.read(&mut got).await.unwrap();
        tls.write_all(OK.as_bytes()).await.unwrap();
        tls.flush().await.unwrap();
        String::from_utf8_lossy(&got[..n]).into_owned()
    };
    let used = proxies(&[("http_proxy", &address)]);
    let (sent, got) = tokio::join!(through(&used, "http://web1.invalid/p/", get()), serve);
    assert_eq!(sent.performed.exit_code, Some(0));
    assert!(got.starts_with("GET http://web1.invalid/p/x HTTP/1.1\r\n"), "{got}");
    assert!(got.contains("proxy-authorization: Basic "));
}
