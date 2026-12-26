use super::*;
use crate::js;
use serde_json::Value;
use std::sync::Mutex;
use std::time::Duration;
use tokio::io::AsyncReadExt;
use tokio::net::{TcpListener, TcpStream};

// One copy for each test file that asks for a port: the locks keep them apart.
#[allow(clippy::duplicate_mod)]
#[path = "../../../../../start/tests/support/ports.rs"]
mod ports;

async fn head_of(socket: &mut TcpStream) -> String {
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

fn request<'a>(url: &'a str, headers: &'a [(String, String)]) -> FetchRequest<'a> {
    FetchRequest {
        method: "GET",
        url,
        headers,
        body: None,
    }
}

/// Serves one connection: takes the request, writes `reply`, then closes when `ends`, else waits for the client.
async fn once(reply: &[u8], ends: bool) -> (String, tokio::task::JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://127.0.0.1:{}/p", listener.local_addr().unwrap().port());
    let reply = reply.to_vec();
    let task = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let got = head_of(&mut socket).await;
        let _ = socket.write_all(&reply).await;
        if !ends {
            let mut rest = Vec::new();
            let _ = socket.read_to_end(&mut rest).await;
        }
        got
    });
    (url, task)
}

async fn all(mut reply: Reply) -> Result<String, FetchError> {
    let mut out = Vec::new();
    while let Some(piece) = reply.body.next().await? {
        out.extend(piece);
    }
    Ok(String::from_utf8_lossy(&out).into_owned())
}

async fn get(url: &str) -> Result<Reply, FetchError> {
    NodeFetch.fetch(request(url, &[])).await
}

/// Random requests with what Node puts on the wire: tests/data/make-fetch-cases.mjs.
#[tokio::test]
async fn random_requests_go_on_the_wire_as_fetch_sends_them() {
    use std::io::Read as _;
    let file = std::env::var("KSP_FETCH_CASES")
        .unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/fetch-cases.json.gz").to_owned());
    let mut text = String::new();
    flate2::read::GzDecoder::new(std::fs::File::open(file).unwrap())
        .read_to_string(&mut text)
        .unwrap();
    let cases = js::parse(&text).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = Arc::new(Mutex::new(None));
    let server = tokio::spawn({
        let seen = seen.clone();
        async move {
            loop {
                let (mut socket, _) = listener.accept().await.unwrap();
                *seen.lock().unwrap() = Some(head_of(&mut socket).await);
                let _ = socket
                    .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 0\r\nconnection: close\r\n\r\n")
                    .await;
            }
        }
    });
    let text = |v: &Value| v.as_str().unwrap().to_owned();
    let (mut odd, mut count) = (Vec::new(), 0);
    for case in cases.as_array().unwrap() {
        count += 1;
        let headers: Vec<(String, String)> = case[2]
            .as_array()
            .unwrap()
            .iter()
            .map(|pair| (text(&pair[0]), text(&pair[1])))
            .collect();
        let body = case[3].as_str().map(str::as_bytes);
        let url = format!("http://127.0.0.1:{port}{}", text(&case[1]));
        *seen.lock().unwrap() = None;
        let method = text(&case[0]);
        let asked = FetchRequest {
            method: &method,
            url: &url,
            headers: &headers,
            body,
        };
        let got = match NodeFetch.fetch(asked).await {
            Ok(reply) => {
                let _ = all(reply).await;
                seen.lock()
                    .unwrap()
                    .take()
                    .map(|got| got.replace(&port.to_string(), "PORT"))
            }
            Err(_) => None,
        };
        if got.as_deref() != case[4].as_str() {
            odd.push(format!("{case} gave {got:?}"));
        }
    }
    server.abort();
    assert!(count >= 1500);
    assert!(odd.is_empty(), "{} differ: {:#?}", odd.len(), &odd[..odd.len().min(6)]);
}

#[tokio::test]
async fn the_reply_is_the_status_every_header_and_the_body_and_a_redirect_is_given_as_it_is() {
    let reply = "HTTP/1.1 302 Found\r\nLocation: /q\r\nA-B: 1\r\na-b:  2 \r\nset-cookie: x\r\nx: \u{e9}\r\ncontent-length: 2\r\n\r\nno";
    let bytes: Vec<u8> = reply.chars().map(|c| u8::try_from(c).unwrap()).collect();
    let (url, server) = once(&bytes, true).await;
    let got = get(&url).await.unwrap();
    assert_eq!(got.status, 302);
    assert_eq!(got.header("a-b").as_deref(), Some("1, 2"));
    assert_eq!(got.header("x").as_deref(), Some("\u{e9}"));
    assert_eq!(got.header("none"), None);
    let names: Vec<&str> = got.headers.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["location", "a-b", "a-b", "set-cookie", "x", "content-length"]);
    assert_eq!(all(got).await.unwrap(), "no");
    server.await.unwrap();
}

#[tokio::test]
async fn what_fetch_takes_for_no_reply_is_a_failure_with_its_reason() {
    let closed = Some("the connection was closed by the other side");
    let long = format!(
        "HTTP/1.1 200 OK\r\nx: {}\r\ncontent-length: 0\r\n\r\n",
        "v".repeat(16_369 - 1)
    );
    for (reply, reason) in [
        ("HTTP/1.1 101 S\r\nupgrade: x\r\nconnection: upgrade\r\n\r\n", closed),
        (
            "HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 200 OK\r\ncontent-length: 0\r\n\r\n",
            closed,
        ),
        ("HTTP/1.1 407 No\r\ncontent-length: 0\r\n\r\n", None),
        (
            "HTTP/1.1 200 OK\r\ncontent-encoding: gzip,gzip,gzip,gzip,gzip,gzip\r\ncontent-length: 0\r\n\r\n",
            None,
        ),
        ("nonsense\r\n\r\n", None),
        ("", closed),
        (&long, None),
    ] {
        let (url, _server) = once(reply.as_bytes(), true).await;
        assert_eq!(
            get(&url).await.err(),
            Some(FetchError { reason }),
            "{}",
            &reply[..reply.len().min(60)]
        );
    }
    // The status text does not count, and a name and its value may be 16383 bytes.
    let most = format!("HTTP/1.1 200 {}\r\nx: {}\r\n\r\n", "s".repeat(9000), "v".repeat(16_382));
    let (url, _server) = once(most.as_bytes(), true).await;
    assert_eq!(get(&url).await.map(|r| r.status), Ok(200));
    let port = ports::free_port();
    let refused = get(&format!("http://127.0.0.1:{port}/")).await.err().unwrap();
    assert_eq!(refused.reason, Some("the connection was refused"));
    for url in ["ftp://web1/", "http://u:p@web1/", "http://web1:25/", "no address"] {
        assert_eq!(get(url).await.err(), Some(REFUSED), "{url}");
    }
}

#[tokio::test]
async fn the_body_comes_as_it_arrives_and_a_break_is_said_after_what_came() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://127.0.0.1:{}/", listener.local_addr().unwrap().port());
    let (go, mut told) = tokio::sync::mpsc::channel::<&str>(1);
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        head_of(&mut socket).await;
        let head = "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ntransfer-encoding: chunked\r\n\r\n";
        socket.write_all(head.as_bytes()).await.unwrap();
        while let Some(event) = told.recv().await {
            let chunk = format!("{:x}\r\n{event}\r\n", event.len());
            socket.write_all(chunk.as_bytes()).await.unwrap();
        }
    });
    let mut reply = get(&url).await.unwrap();
    for event in ["data: 1\n\n", "data: 2\n\n"] {
        go.send(event).await.unwrap();
        assert_eq!(reply.body.next().await, Ok(Some(event.as_bytes().to_vec())));
    }
    // Asked, given up and asked again: nothing is lost.
    assert!(
        tokio::time::timeout(Duration::from_millis(50), reply.body.next())
            .await
            .is_err()
    );
    go.send("data: 3\n\n").await.unwrap();
    assert_eq!(reply.body.next().await, Ok(Some(b"data: 3\n\n".to_vec())));
    drop(go);
    server.await.unwrap();
    let closed = Err(FetchError {
        reason: Some("the connection was closed by the other side"),
    });
    assert_eq!(reply.body.next().await, closed);
    assert_eq!(reply.body.next().await, Ok(None));
}

#[tokio::test]
async fn a_dropped_fetch_or_reply_closes_the_connection() {
    for reply in ["", "HTTP/1.1 200 OK\r\ncontent-length: 9\r\n\r\npart"] {
        let (url, server) = once(reply.as_bytes(), false).await;
        let given = tokio::time::timeout(Duration::from_millis(200), get(&url)).await;
        drop(given);
        // The server ends only when the client closed.
        tokio::time::timeout(Duration::from_secs(5), server)
            .await
            .unwrap()
            .unwrap();
    }
}

#[tokio::test]
async fn a_compressed_body_is_decoded_piece_by_piece_and_a_bomb_stays_small_in_memory() {
    let cases = js::parse(include_str!("../../../../tests/data/http-decode-cases.json")).unwrap();
    for case in cases.as_array().unwrap() {
        let name = case[0].as_str().unwrap();
        let codings: Vec<&str> = case[1]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c.as_str().unwrap())
            .collect();
        let data = js::base64_decode(case[2].as_str().unwrap());
        let (length, failed) = (case[3].as_u64().unwrap() as usize, case[4] == true);
        let head = format!(
            "HTTP/1.1 200 OK\r\ncontent-encoding: {}\r\ncontent-length: {}\r\n\r\n",
            codings.join(", "),
            data.len()
        );
        let (url, _server) = once(&[head.into_bytes(), data].concat(), true).await;
        let got = all(get(&url).await.unwrap()).await;
        assert_eq!(got.is_err(), failed, "{name}");
        if !failed {
            assert_eq!(got.unwrap().len(), length, "{name}");
        }
    }
    // 1 GiB of zstd in 32 KiB comes in pieces, none of them large.
    let mut data = vec![0x28, 0xb5, 0x2f, 0xfd, 0x00, 0x38];
    for at in 0..8192 {
        let header: u32 = u32::from(at == 8191) | (1 << 1) | ((128 * 1024) << 3);
        data.extend_from_slice(&header.to_le_bytes()[..3]);
        data.push(b'a');
    }
    let head = format!(
        "HTTP/1.1 200 OK\r\ncontent-encoding: zstd\r\ncontent-length: {}\r\n\r\n",
        data.len()
    );
    let (url, _server) = once(&[head.into_bytes(), data].concat(), false).await;
    let mut reply = get(&url).await.unwrap();
    for _ in 0..20 {
        let piece = reply.body.next().await.unwrap().unwrap();
        assert!(piece.len() <= 64 << 20, "{}", piece.len());
    }
}

fn proxies(list: &[(&str, &str)]) -> Proxies {
    let mut env: crate::Env = list.iter().map(|(n, v)| ((*n).to_owned(), (*v).to_owned())).collect();
    env.insert("NODE_USE_ENV_PROXY".into(), "1".into());
    Proxies::from_env(&env)
}

#[tokio::test]
async fn a_plain_request_goes_to_the_proxy_with_the_whole_address_as_node_26_sends_it() {
    let proxy = once(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\nok", true).await;
    let port = proxy.0.rsplit(':').next().unwrap().trim_end_matches("/p").to_owned();
    let used = proxies(&[("http_proxy", &format!("HTTP://us%40er:password1@127.0.0.1:{port}"))]);
    let headers = [("x-a".to_owned(), "1".to_owned())];
    let asked = FetchRequest {
        method: "POST",
        url: "http://web1.invalid:8080/a?",
        headers: &headers,
        body: Some(b"{}"),
    };
    let reply = fetch_through(asked, &used).await.unwrap();
    assert_eq!(all(reply).await.unwrap(), "ok");
    let want = "POST http://web1.invalid:8080/a? HTTP/1.1\r\nhost: web1.invalid:8080\r\nconnection: keep-alive\r\n\
                proxy-authorization: Basic dXNAZXI6cGFzc3dvcmQx\r\nx-a: 1\r\naccept: */*\r\naccept-language: *\r\n\
                sec-fetch-mode: cors\r\nuser-agent: node\r\naccept-encoding: gzip, deflate\r\ncontent-length: 2\r\n\r\n{}";
    assert_eq!(proxy.1.await.unwrap(), want);
    // A login of the caller for a proxy is refused when there is a proxy.
    let mine = [("proxy-authorization".to_owned(), "mine".to_owned())];
    let got = fetch_through(request("http://web1.invalid/", &mine), &used).await;
    assert_eq!(got.err(), Some(REFUSED));
}

#[tokio::test]
async fn a_socks_proxy_is_said_and_never_gone_around() {
    let server = once(b"HTTP/1.1 200 OK\r\ncontent-length: 0\r\n\r\n", true).await;
    for scheme in ["socks5", "socks", "socks4"] {
        let used = proxies(&[("http_proxy", &format!("{scheme}://proxy.example.com:1"))]);
        let got = fetch_through(request(&server.0, &[]), &used).await;
        let reason = Some("the proxy is a SOCKS proxy, which ksproxy cannot use");
        assert_eq!(got.err(), Some(FetchError { reason }), "{scheme}");
    }
    assert!(!server.1.is_finished(), "nothing went to the target");
}

#[tokio::test]
async fn a_205_has_no_body_whatever_it_says() {
    let (url, _server) = once(b"HTTP/1.1 205 Reset Content\r\ncontent-length: 9\r\n\r\nab", true).await;
    let reply = get(&url).await.unwrap();
    assert_eq!(reply.status, 205);
    assert_eq!(all(reply).await, Ok(String::new()));
}

#[test]
fn no_proxy_is_read_as_fetch_reads_it() {
    let direct = |list: &str, host: &str, port: u16| {
        let used = proxies(&[("http_proxy", "http://proxy.example.com:1"), ("no_proxy", list)]);
        used.choose_for_fetch(false, host, port).ok().unwrap().is_none()
    };
    for (list, host) in [
        ("*", "web1"),
        ("example.com", "web1.example.com"),
        ("example.com", "example.com"),
        (".example.com", "example.com"),
        ("*.example.com", "web1.EXAMPLE.com"),
        ("a b,web1.example.com:80", "web1.example.com"),
        ("[::1]", "[::1]"),
        // As Node 26: an address without brackets, and "*" in a list.
        ("::1", "[::1]"),
        ("a *", "web1"),
    ] {
        assert!(direct(list, host, 80), "{list} {host}");
    }
    for (list, host) in [
        ("example.com", "badexample.com"),
        ("web1.example.com:443", "web1.example.com"),
        ("", "web1"),
    ] {
        assert!(!direct(list, host, 80), "{list} {host}");
    }
    // Loopback goes through the proxy too; an address that is no web proxy fails.
    assert!(!direct("", "127.0.0.1", 80));
    let socks = proxies(&[("http_proxy", "socks5://proxy.example.com:1")]);
    assert!(socks.choose_for_fetch(false, "web1", 80).is_err());
}

#[test]
fn the_future_of_a_fetch_and_a_reply_can_move_between_threads() {
    fn movable<T: Send>(_: &T) {}
    let asked = NodeFetch.fetch(request("http://web1/", &[]));
    movable(&asked);
    fn sendable<T: Send>() {}
    sendable::<Reply>();
}

#[tokio::test]
async fn a_zstd_body_that_stops_gives_its_text_and_then_the_failure() {
    let cases = js::parse(include_str!("../../../../tests/data/http-decode-cases.json")).unwrap();
    let case = cases
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case[0] == "zstd, cut")
        .unwrap();
    let data = js::base64_decode(case[2].as_str().unwrap());
    let head = format!(
        "HTTP/1.1 200 OK\r\ncontent-encoding: zstd\r\ncontent-length: {}\r\n\r\n",
        data.len()
    );
    let (url, _server) = once(&[head.into_bytes(), data].concat(), true).await;
    let mut reply = get(&url).await.unwrap();
    let mut got = 0;
    let end = loop {
        match reply.body.next().await {
            Ok(Some(piece)) => got += piece.len(),
            end => break end,
        }
    };
    assert_eq!((got, end), (262_144, Err(REFUSED)));
    assert_eq!(reply.body.next().await, Ok(None));
}

/// A TLS server with a certificate of tests/data/tls-cases.json.
fn acceptor(name: &str) -> tokio_rustls::TlsAcceptor {
    use rustls::pki_types::pem::PemObject;
    use rustls::pki_types::{CertificateDer, PrivateKeyDer};
    let all = js::parse(include_str!("../../../../tests/data/tls-cases.json")).unwrap();
    let part = |part: &str| all["certificates"][name][part].as_str().unwrap().to_owned();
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
    tokio_rustls::TlsAcceptor::from(Arc::new(config))
}

async fn read_some<S: tokio::io::AsyncRead + Unpin>(stream: &mut S) -> String {
    let mut got = vec![0; 4096];
    let n = stream.read(&mut got).await.unwrap();
    String::from_utf8_lossy(&got[..n]).into_owned()
}

// The proxy is asked over TLS, with its own certificate (for 127.0.0.1), and the target behind it over TLS again.
#[tokio::test]
async fn an_https_proxy_and_an_https_target_behind_it() {
    crate::http::tls::trust_the_test_root();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!(
        "https://us%40er:password1@127.0.0.1:{}",
        listener.local_addr().unwrap().port()
    );
    let serve = async {
        let (socket, _) = listener.accept().await.unwrap();
        let mut proxy = acceptor("address").accept(socket).await.unwrap();
        let asked = read_some(&mut proxy).await;
        proxy.write_all(b"HTTP/1.1 200 ok\r\n\r\n").await.unwrap();
        proxy.flush().await.unwrap();
        let mut target = acceptor("direct").accept(proxy).await.unwrap();
        let sent = read_some(&mut target).await;
        let reply = b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\nok";
        target.write_all(reply).await.unwrap();
        target.flush().await.unwrap();
        (asked, sent)
    };
    let used = proxies(&[("https_proxy", &address)]);
    let url = "https://web1.example.com/p";
    let ask = async { all(fetch_through(request(url, &[]), &used).await.unwrap()).await };
    let (got, (asked, sent)) = tokio::join!(ask, serve);
    assert_eq!(got.unwrap(), "ok");
    assert!(
        asked.starts_with("CONNECT web1.example.com:443 HTTP/1.1\r\n"),
        "{asked}"
    );
    assert!(asked.contains("proxy-authorization: Basic "));
    assert!(
        sent.starts_with("GET /p HTTP/1.1\r\nhost: web1.example.com\r\n"),
        "{sent}"
    );
    assert!(sent.contains("accept-encoding: br, gzip, deflate\r\n") && !sent.contains("proxy-"));
}

// A proxy whose certificate is not for its address gets no CONNECT and no login.
#[tokio::test]
async fn a_proxy_over_tls_with_a_certificate_for_another_name_is_not_asked() {
    crate::http::tls::trust_the_test_root();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!(
        "https://u:password1@127.0.0.1:{}",
        listener.local_addr().unwrap().port()
    );
    let serve = async {
        let (socket, _) = listener.accept().await.unwrap();
        assert!(acceptor("direct").accept(socket).await.is_err());
    };
    let used = proxies(&[("http_proxy", &address)]);
    let ask = fetch_through(request("http://web1.invalid/", &[]), &used);
    let (got, ()) = tokio::join!(ask, serve);
    let reason = got.err().unwrap().reason;
    assert_eq!(reason, Some("the server's certificate is for another host name"));
}
