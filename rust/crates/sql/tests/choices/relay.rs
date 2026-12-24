//! test/sql-service-relay.test.js: the local relay of a kind whose client cannot check a certificate, with a TLS server
//! of the certificates of `ksp-base`.

use super::*;
use rustls::ServerConfig;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use std::sync::Arc;
use std::time::Instant;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_rustls::TlsAcceptor;

fn pinged(target: &Object, statement: &str, run: &Run<'_>) -> Invocation {
    let port = target.get("port").and_then(Value::as_u64).unwrap_or_default();
    let (host, port) = run.relay.map_or_else(
        || (text(target, "host"), port.to_string()),
        |(host, port)| (host.to_owned(), port.to_string()),
    );
    Invocation {
        fixed_args: vec!["--host".into(), host, "--port".into(), port],
        input: Some(statement.as_bytes().to_vec()),
        ..Invocation::default()
    }
}

const RELAYED: Test = Test {
    relayed: true,
    invocation: pinged,
    ..PLAIN
};

fn certificates() -> Value {
    ksp_base::js::parse(include_str!("../../../base/tests/data/tls-cases.json")).expect("JSON")
}

fn pem(name: &str, part: &str) -> String {
    certificates()["certificates"][name][part]
        .as_str()
        .expect("a PEM")
        .to_owned()
}

/// A TLS server with the certificate `name` that answers the first bytes with "pong " and them, and closes.
async fn server(name: &str) -> u16 {
    let chain = vec![CertificateDer::from_pem_slice(pem(name, "pem").as_bytes()).unwrap()];
    let key = PrivateKeyDer::from_pem_slice(pem(name, "key").as_bytes()).unwrap();
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(chain, key)
        .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let acceptor = TlsAcceptor::from(Arc::new(config));
    tokio::spawn(async move {
        loop {
            let (socket, _) = listener.accept().await.unwrap();
            let acceptor = acceptor.clone();
            tokio::spawn(async move {
                let Ok(mut tls) = acceptor.accept(socket).await else {
                    return;
                };
                let mut said = [0; 4];
                if tls.read_exact(&mut said).await.is_ok() {
                    tls.write_all(&[b"pong ", &said[..]].concat()).await.ok();
                    tls.shutdown().await.ok();
                }
            });
        }
    });
    port
}

/// A server that speaks no TLS: it answers the first bytes of any client in plain text and closes.
async fn plain_server() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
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
    port
}

/// A server that takes a connection and says nothing.
async fn silent_server() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        let mut held = Vec::new();
        loop {
            held.push(listener.accept().await.unwrap().0);
        }
    });
    port
}

struct World {
    client: Client,
    secrets: Env,
}

impl World {
    fn new() -> World {
        let (client, secrets) = setup();
        client.put("root.pem", &pem("root", "pem"));
        World { client, secrets }
    }

    fn ca(&self) -> String {
        format!("{}/root.pem", self.client.dir)
    }

    /// A target of the kind with the host `host`, the port `port` and the CA of the test.
    fn target(&self, host: &str, port: u16, more: Value) -> Object {
        let mut all = json!({"host": host, "port": port, "caFile": self.ca()});
        for (key, value) in more.as_object().cloned().unwrap_or_default() {
            if value.is_null() {
                all.as_object_mut().unwrap().shift_remove(&key);
            } else {
                all[key] = value;
            }
        }
        plain_target(RELAYED, all)
    }

    async fn perform(
        &self,
        target: &Object,
        input: &str,
        tunnel: Option<u16>,
        time: Duration,
    ) -> ksp_base::traits::Performed {
        let mut with = opened(&self.client, target, json!({}));
        with.tunnel = tunnel.map(|port| Arc::new(At(port)) as Arc<dyn ksp_base::traits::Tunnel>);
        let input = Value::from(input);
        let decided = kind(RELAYED).decide(&with.target, &json!("select 1"), &Env::new());
        let mut ctx = self.client.call_ctx(&self.secrets, &input, &with);
        ctx.time_limit = time;
        kind(RELAYED).perform(&with.target, &decided, ctx).await.expect("a run")
    }

    async fn call(&self, target: &Object, input: &str) -> ksp_base::traits::Performed {
        self.perform(target, input, None, Duration::from_secs(20)).await
    }

    /// Open, its lines, and the doctor check.
    async fn open_and_doctor(
        &self,
        target: &Object,
    ) -> (Result<Opened, String>, Vec<String>, ksp_base::traits::Checkup) {
        self.client.said.lock().unwrap().clear();
        let open = kind(RELAYED)
            .open(target, self.client.open_ctx(&self.secrets))
            .await
            .map_err(|e| e.error);
        let said = self.client.said.lock().unwrap().clone();
        let entry = opened(&self.client, target, json!({"program": self.client.program}));
        let check = kind(RELAYED).doctor(self.client.check_ctx(&self.secrets, &entry)).await;
        (open, said, check)
    }

    fn starts(&self) -> usize {
        read(&self.client, "starts").lines().count()
    }
}

/// A tunnel whose listener is at this port.
struct At(u16);

impl ksp_base::traits::Tunnel for At {
    fn address(&self) -> Option<(String, u16, Option<String>)> {
        Some(("127.0.0.1".to_owned(), self.0, Some("ring-way".to_owned())))
    }
}

fn relay_port(world: &World) -> u16 {
    let args = read(&world.client, "args");
    let mut lines = args.lines().skip_while(|line| *line != "--port");
    lines.nth(1).and_then(|port| port.parse().ok()).expect("the port")
}

#[tokio::test]
async fn the_client_talks_to_a_loopback_port_of_the_call_which_closes_with_it() {
    let world = World::new();
    let port = server("address").await;
    let done = world.call(&world.target("127.0.0.1", port, json!({})), "ping 2").await;
    assert_eq!(
        (done.exit_code, done.stdout.as_str()),
        (Some(0), "pong ping\npong ping\n"),
        "{}",
        done.stderr
    );
    let relay = relay_port(&world);
    assert!(relay != port);
    assert!(TcpStream::connect(("127.0.0.1", relay)).await.is_err());
}

#[tokio::test]
async fn a_certificate_that_does_not_verify_stops_the_call_before_the_client_starts_and_open_and_doctor_say_so() {
    let world = World::new();
    let port = server("address").await;
    let target = world.target("127.0.0.1", port, json!({"caFile": null, "tls": "verify"}));
    let done = world.call(&target, "ping 1").await;
    assert_eq!((done.exit_code, done.stdout.as_str()), (Some(1), ""));
    assert!(done.stderr.contains("certificate"), "{}", done.stderr);
    let (open, said, check) = world.open_and_doctor(&target).await;
    assert_eq!(
        open.map(drop),
        Err("the server's TLS certificate did not verify".to_owned())
    );
    assert!(
        said[0].starts_with("the certificate was checked against the system's CAs"),
        "{said:?}"
    );
    assert_eq!(check.detail, "the server's TLS certificate did not verify");
    assert_eq!(world.starts(), 0);
}

#[tokio::test]
async fn the_certificate_must_name_the_host_of_the_target_which_the_tunnel_does_not_change() {
    let world = World::new();
    let port = server("direct").await;
    let named = world.target("web1.example.com", 1, json!({}));
    let done = world
        .perform(&named, "ping 1", Some(port), Duration::from_secs(20))
        .await;
    assert_eq!(done.stdout, "pong ping\n", "{}", done.stderr);
    for (host, said) in [
        ("db1.example.com", "Host: db1.example.com"),
        ("192.0.2.10", "IP: 192.0.2.10"),
    ] {
        let other = world.target(host, 1, json!({}));
        let done = world
            .perform(&other, "ping 1", Some(port), Duration::from_secs(20))
            .await;
        assert_eq!(done.exit_code, Some(1));
        assert!(
            done.stderr.contains("certificate") && done.stderr.contains(said),
            "{}",
            done.stderr
        );
    }
    assert_eq!(world.starts(), 1);
}

#[tokio::test]
async fn require_checks_no_certificate() {
    let world = World::new();
    let port = server("direct").await;
    let target = world.target("127.0.0.1", port, json!({"caFile": null, "tls": "require"}));
    let done = world.call(&target, "ping 1").await;
    assert_eq!(done.stdout, "pong ping\n", "{}", done.stderr);
}

#[tokio::test]
async fn the_question_at_open_and_the_doctor_check_go_through_a_relay_of_their_own() {
    let world = World::new();
    let port = server("address").await;
    // The question and the doctor check send their statement, which is no ping: the relay is what is asked for here.
    let (open, _, check) = world.open_and_doctor(&world.target("127.0.0.1", port, json!({}))).await;
    open.expect("open");
    assert!(check.ok, "{}", check.detail);
    assert!(read(&world.client, "args").contains(&format!("--port\n{}\n", relay_port(&world))));
    assert!(relay_port(&world) != port);
}

#[tokio::test]
async fn a_client_that_opens_no_connection_ends_the_call_as_usual() {
    let world = World::new();
    let port = server("address").await;
    let done = world.call(&world.target("127.0.0.1", port, json!({})), "ping 0").await;
    assert_eq!(done.exit_code, Some(0), "{}", done.stderr);
}

#[tokio::test]
async fn a_server_that_is_not_there_fails_the_call_and_one_that_never_answers_ends_at_the_time_limit() {
    let world = World::new();
    let gone = world.target("127.0.0.1", 1, json!({"tls": "require", "caFile": null}));
    let done = world.call(&gone, "ping 1").await;
    assert_eq!(done.exit_code, Some(1));
    assert!(done.stderr.contains("ECONNREFUSED"), "{}", done.stderr);
    let port = silent_server().await;
    let quiet = world.target("127.0.0.1", port, json!({"tls": "require", "caFile": null}));
    let done = world.perform(&quiet, "ping 1", None, Duration::from_millis(300)).await;
    assert_eq!((done.exit_code, done.timed_out), (None, true));
    assert_eq!(world.starts(), 0);
}

#[tokio::test]
async fn a_ca_file_that_is_gone_fails_the_call() {
    let world = World::new();
    let port = server("address").await;
    let done = world
        .call(
            &world.target("127.0.0.1", port, json!({"caFile": "/no/such/ca.pem"})),
            "ping 1",
        )
        .await;
    assert_eq!(done.exit_code, Some(1));
    assert!(done.stderr.contains("/no/such/ca.pem"), "{}", done.stderr);
}

#[tokio::test]
async fn a_kind_that_asks_for_no_relay_gets_none() {
    let world = World::new();
    let port = server("address").await;
    let target = world.target("127.0.0.1", port, json!({"caFile": null, "tls": "prefer"}));
    let done = world.call(&target, "ping 0").await;
    assert_eq!(done.exit_code, Some(0), "{}", done.stderr);
    assert_eq!(relay_port(&world), port);
}

#[tokio::test]
async fn a_server_without_tls_is_named_by_open_the_doctor_check_and_a_call_with_the_way_out() {
    let world = World::new();
    let port = plain_server().await;
    for tls in ["require", "verify"] {
        let target = world.target("127.0.0.1", port, json!({"tls": tls, "caFile": null}));
        let (open, said, check) = world.open_and_doctor(&target).await;
        assert_eq!(open.map(drop), Err("the server does not offer TLS".to_owned()));
        let way = format!("\"tls\" is \"{tls}\", which needs TLS; set \"tls\" to \"prefer\" to connect without it");
        assert_eq!(said, std::slice::from_ref(&way));
        assert_eq!(
            (check.ok, check.detail.as_str(), check.way_out.clone()),
            (false, "the server does not offer TLS", Some(way.clone()))
        );
        let done = world.call(&target, "ping 1").await;
        assert_eq!(
            (done.exit_code, done.stderr),
            (Some(1), format!("the server does not offer TLS; {way}"))
        );
    }
    assert_eq!(world.starts(), 0);
}

#[tokio::test]
async fn a_server_without_tls_has_no_way_out_to_prefer_where_the_kind_has_no_such_mode() {
    let world = World::new();
    let port = plain_server().await;
    let strict = Test {
        tls: Some(Tls {
            modes: &["verify", "require"],
            by_default: "require",
            with_ca_file: "verify",
        }),
        ..RELAYED
    };
    let target = plain_target(strict.clone(), json!({"host": "127.0.0.1", "port": port}));
    let open = kind(strict).open(&target, world.client.open_ctx(&world.secrets)).await;
    assert!(open.is_err());
    assert_eq!(
        *world.client.said.lock().unwrap(),
        ["\"tls\" is \"require\", which needs TLS"]
    );
}

#[tokio::test]
async fn through_a_tunnel_the_way_out_of_a_certificate_that_does_not_verify_names_the_portforward_entry() {
    let world = World::new();
    let port = server("direct").await;
    let target = world.target("web1.example.com", 1, json!({"caFile": null, "tls": "verify"}));
    let mut ctx = world.client.open_ctx(&world.secrets);
    ctx.tunnel = Some(Arc::new(At(port)));
    let failed = kind(RELAYED).open(&target, ctx).await.expect_err("not verified");
    assert_eq!(failed.error, "the server's TLS certificate did not verify");
    let said = world.client.said.lock().unwrap().join("\n");
    assert!(said.contains("the host in \"to\" of portforward ring-way"), "{said}");
}

/// The relay's first connection counts in the time limit of the run: here its handshake takes 2.5 of the 4 seconds, so
/// the client that never ends is stopped 1.5 seconds later.
#[tokio::test]
async fn the_time_that_the_relay_takes_is_taken_off_the_time_limit_of_the_client() {
    let world = World::new();
    let secure = server("address").await;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(2500)).await;
                let mut server = TcpStream::connect(("127.0.0.1", secure)).await.unwrap();
                tokio::io::copy_bidirectional(&mut socket, &mut server).await.ok();
            });
        }
    });
    world.client.put("sleep", "");
    let target = world.target("127.0.0.1", port, json!({"tls": "require", "caFile": null}));
    let began = Instant::now();
    let done = world.perform(&target, "select 1", None, Duration::from_secs(4)).await;
    let took = began.elapsed();
    assert!(done.timed_out);
    assert!(took < Duration::from_millis(5800), "took {took:?}");
}
