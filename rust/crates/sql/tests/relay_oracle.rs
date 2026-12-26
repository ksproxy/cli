//! test/oracle-relay.test.js: the second TLS handshake of an Oracle TCPS listener, on the relay of a run with the choice
//! of the kind oracle. The stand-in does what the listener does: it takes the first bytes of the client, answers with a
//! RESEND packet and starts a new TLS session on the same TCP connection.

mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

use ksp_base::traits::{Kind, Opened};
use ksp_base::{Env, Object};
use ksp_sql::engines::sql_service::relay::{self, Relay};
use ksp_sql::oracle::{Oracle, second_handshake};
use rustls::ServerConfig;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use serde_json::{Value, json};
use std::os::unix::fs::PermissionsExt;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_rustls::TlsAcceptor;
use tokio_rustls::server::TlsStream;

#[path = "common/client.rs"]
mod standing;

const RESEND: [u8; 8] = [0, 8, 0, 0, 11, 8, 0, 0];
const ACCEPT: [u8; 8] = [0, 8, 0, 0, 2, 0, 0, 0];

fn pem(name: &str, part: &str) -> String {
    let cases = ksp_base::js::parse(include_str!("../../base/tests/data/tls-cases.json")).expect("JSON");
    cases["certificates"][name][part]
        .as_str()
        .map(str::to_owned)
        .expect("a PEM")
}

fn acceptor(name: &str) -> TlsAcceptor {
    let chain = vec![CertificateDer::from_pem_slice(pem(name, "pem").as_bytes()).unwrap()];
    let key = PrivateKeyDer::from_pem_slice(pem(name, "key").as_bytes()).unwrap();
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(chain, key)
        .unwrap();
    TlsAcceptor::from(Arc::new(config))
}

/// What the listener does after the first bytes of the client.
#[derive(Clone)]
struct Script {
    /// Written one by one on the first session.
    first: Vec<Vec<u8>>,
    /// The certificate of a second handshake, if it starts one.
    again: Option<&'static str>,
    /// Written on the second session after its first bytes, in place of "pong " and them.
    then: Option<Vec<u8>>,
}

/// The number of handshakes of the last connection, and what the server got.
#[derive(Default)]
struct Seen {
    handshakes: AtomicUsize,
    data: std::sync::Mutex<Vec<String>>,
}

async fn take(session: &mut TlsStream<TcpStream>, seen: &Seen) -> Option<Vec<u8>> {
    let mut buffer = vec![0; 1024];
    let n = session.read(&mut buffer).await.ok().filter(|n| *n > 0)?;
    buffer.truncate(n);
    seen.data
        .lock()
        .unwrap()
        .push(String::from_utf8_lossy(&buffer).into_owned());
    Some(buffer)
}

async fn serve(socket: TcpStream, script: Script, seen: Arc<Seen>) -> Option<()> {
    let mut session = acceptor("address").accept(socket).await.ok()?;
    seen.handshakes.store(1, Ordering::SeqCst);
    take(&mut session, &seen).await?;
    for packet in &script.first {
        session.write_all(packet).await.ok()?;
        session.flush().await.ok()?;
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    if let Some(certificate) = script.again {
        let (socket, _) = session.into_inner();
        session = acceptor(certificate).accept(socket).await.ok()?;
        seen.handshakes.store(2, Ordering::SeqCst);
    }
    while let Some(said) = take(&mut session, &seen).await {
        let answer = script.then.clone().unwrap_or_else(|| [b"pong ", &said[..]].concat());
        session.write_all(&answer).await.ok()?;
        session.flush().await.ok()?;
    }
    Some(())
}

async fn listener(script: Script) -> (u16, Arc<Seen>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = Arc::new(Seen::default());
    let held = seen.clone();
    tokio::spawn(async move {
        loop {
            let (socket, _) = listener.accept().await.unwrap();
            tokio::spawn(serve(socket, script.clone(), held.clone()));
        }
    });
    (port, seen)
}

/// A relay with the CA of the test, and a client of it.
async fn client(port: u16, name: &str) -> (Relay, TcpStream) {
    let ca = std::env::temp_dir().join(format!("ksp-ora-ca-{}-{name}.pem", tmp_names::tag()));
    std::fs::write(&ca, pem("root", "pem")).unwrap();
    let (_send, stop) = tokio::sync::watch::channel(false);
    let opened = relay::open(relay::Server {
        address: "127.0.0.1",
        port,
        name: "127.0.0.1",
        checked: true,
        ca_file: ca.to_str(),
        second_handshake: Some(second_handshake),
        time: Duration::from_secs(10),
        stop,
    })
    .await
    .expect("a relay");
    std::fs::remove_file(&ca).ok();
    let socket = TcpStream::connect((relay::HOST, opened.port())).await.unwrap();
    (opened, socket)
}

async fn said(socket: &mut TcpStream, text: &str) {
    socket.write_all(text.as_bytes()).await.unwrap();
}

async fn get(socket: &mut TcpStream, length: usize) -> Vec<u8> {
    let mut got = vec![0; length];
    tokio::time::timeout(Duration::from_secs(10), socket.read_exact(&mut got))
        .await
        .expect("in time")
        .expect("the bytes");
    got
}

/// All that comes until the connection ends, which it must.
async fn rest(socket: &mut TcpStream) -> Vec<u8> {
    let mut got = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(10), socket.read_to_end(&mut got))
        .await
        .expect("the connection ends");
    got
}

fn script(first: &[&[u8]], again: Option<&'static str>) -> Script {
    Script {
        first: first.iter().map(|p| p.to_vec()).collect(),
        again,
        then: None,
    }
}

#[tokio::test]
async fn a_resend_with_the_tls_flag_starts_a_second_handshake_also_when_it_is_cut_in_two() {
    for (name, packets) in [("whole", vec![&RESEND[..]]), ("cut", vec![&RESEND[..3], &RESEND[3..]])] {
        let (port, seen) = listener(script(&packets, Some("address"))).await;
        let (_relay, mut socket) = client(port, name).await;
        said(&mut socket, "connect-1").await;
        assert_eq!(get(&mut socket, 8).await, RESEND);
        said(&mut socket, "connect-2").await;
        assert_eq!(get(&mut socket, 14).await, b"pong connect-2");
        assert_eq!(seen.handshakes.load(Ordering::SeqCst), 2);
        assert_eq!(*seen.data.lock().unwrap(), ["connect-1", "connect-2"]);
    }
}

#[tokio::test]
async fn a_second_handshake_that_shows_another_certificate_ends_the_connection_and_nothing_is_passed_on() {
    for certificate in ["own-leaf", "direct"] {
        let (port, seen) = listener(script(&[&RESEND], Some(certificate))).await;
        let (_relay, mut socket) = client(port, certificate).await;
        said(&mut socket, "connect-1").await;
        assert!(rest(&mut socket).await.is_empty(), "{certificate}");
        assert_eq!(*seen.data.lock().unwrap(), ["connect-1"]);
    }
}

#[tokio::test]
async fn a_resend_after_other_bytes_or_without_the_flag_is_only_bytes() {
    let plain = [0, 8, 0, 0, 11, 0, 0, 0];
    for (name, packets) in [("after", vec![&ACCEPT[..], &RESEND[..]]), ("noflag", vec![&plain[..]])] {
        let (port, seen) = listener(script(&packets, None)).await;
        let (_relay, mut socket) = client(port, name).await;
        said(&mut socket, "connect-1").await;
        assert_eq!(get(&mut socket, packets.concat().len()).await, packets.concat());
        said(&mut socket, "more").await;
        assert_eq!(get(&mut socket, 9).await, b"pong more");
        assert_eq!(seen.handshakes.load(Ordering::SeqCst), 1);
    }
}

#[tokio::test]
async fn a_second_resend_with_the_tls_flag_ends_the_connection() {
    let mut twice = script(&[&RESEND], Some("address"));
    twice.then = Some(RESEND.to_vec());
    let (port, seen) = listener(twice).await;
    let (_relay, mut socket) = client(port, "twice").await;
    said(&mut socket, "connect-1").await;
    get(&mut socket, 8).await;
    said(&mut socket, "connect-2").await;
    assert!(
        rest(&mut socket).await.is_empty(),
        "no second RESEND is passed on, and no third handshake starts"
    );
    assert_eq!(seen.handshakes.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn a_resend_that_is_not_those_8_bytes_and_a_redirect_end_the_connection() {
    let bad: [&[u8]; 6] = [
        &[0, 9, 0, 0, 11, 8, 0, 0, 0],
        &[0, 8, 0, 1, 11, 8, 0, 0],
        &[0, 8, 0, 0, 11, 8, 0, 1],
        &[0, 8, 0, 0, 11, 8, 0, 0, 255],
        &[0, 8, 0, 0, 11, 40, 0, 0],
        &[0, 10, 0, 0, 5, 0, 0, 0, 0, 0],
    ];
    for (i, packet) in bad.into_iter().enumerate() {
        let (port, seen) = listener(script(&[packet], None)).await;
        let (_relay, mut socket) = client(port, &format!("bad{i}")).await;
        said(&mut socket, "connect-1").await;
        assert!(rest(&mut socket).await.is_empty(), "{packet:?}");
        assert_eq!(seen.handshakes.load(Ordering::SeqCst), 1);
    }
}

/// A sqlplus that speaks to the address of its CONNECT line, as sqlplus does: the kind itself must give the relay its
/// choice, or the second handshake of the listener never happens.
#[tokio::test]
async fn a_call_of_the_kind_gets_the_second_handshake() {
    let (port, seen) = listener(script(&[&RESEND], Some("address"))).await;
    let client = standing::Client::new("sqlplus", "KSPROXY_SQLPLUS");
    let stand_in = r#"#!/bin/bash
input=$(cat)
port=$(printf '%s\n' "$input" | sed -n 's/^CONNECT .*@\/\/127\.0\.0\.1:\([0-9]*\)\/.*/\1/p')
mark=$(printf '%s\n' "$input" | sed -n 's/^PROMPT //p')
exec 3<>/dev/tcp/127.0.0.1/$port
printf connect-1 >&3
head -c 8 <&3 > /dev/null
printf connect-2 >&3
printf '"%s"\n%s\n' "$(head -c 14 <&3)" "$mark"
"#;
    std::fs::write(&client.program, stand_in).expect("the stand-in");
    std::fs::set_permissions(&client.program, std::fs::Permissions::from_mode(0o755)).expect("a mode");
    let entry = json!({"name": "ora", "host": "127.0.0.1", "port": port, "service": "X", "user": "agent_ro",
        "passwordEnv": "ERP_PW", "tls": "require", "allow": ["select ..."]});
    let target = standing::target(&Oracle, entry);
    let secrets = Env::from([("ERP_PW".to_owned(), "made-up".to_owned())]);
    let opened = Opened {
        target: target.clone(),
        ..Opened::default()
    };
    let mut record: Object = target;
    record.insert("program".to_owned(), client.program.clone().into());
    let input = Value::from("select 1 from dual");
    let decided = Oracle.decide(&record, &input, &Env::new());
    let done = Oracle
        .perform(&record, &decided, client.call_ctx(&secrets, &input, &opened))
        .await
        .expect("a run");
    assert_eq!(done.stdout, "\"pong connect-2\"\n", "{}", done.stderr);
    assert_eq!(done.exit_code, Some(0));
    assert_eq!(seen.handshakes.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn a_target_with_tls_makes_the_connection_itself_a_server_that_does_not_verify_stops_it_before_sqlplus_starts() {
    let (port, _) = listener(script(&[], None)).await;
    let client = standing::Client::new("sqlplus", "KSPROXY_SQLPLUS");
    let dir = &client.dir;
    let stand_in = format!(
        r#"#!/bin/sh
cat > '{dir}/input'
printf '"1"\n%s\n' "$(sed -n 's/^PROMPT //p' '{dir}/input')"
"#
    );
    std::fs::write(&client.program, stand_in).expect("the stand-in");
    std::fs::set_permissions(&client.program, std::fs::Permissions::from_mode(0o755)).expect("a mode");
    let entry = |tls: &str| {
        json!({"name": "ora", "host": "127.0.0.1", "port": port, "service": "X", "user": "agent_ro",
            "passwordEnv": "ERP_PW", "tls": tls, "allow": ["select ..."]})
    };
    let secrets = Env::from([("ERP_PW".to_owned(), "made-up".to_owned())]);
    let verified = standing::target(&Oracle, entry("verify"));
    let failed = Oracle
        .open(&verified, client.open_ctx(&secrets))
        .await
        .expect_err("not verified");
    assert_eq!(failed.error, "the server's TLS certificate did not verify");
    let said = client.said.lock().expect("the lines").join("\n");
    assert!(said.contains("set \"tls\" to \"require\" to skip the check"), "{said}");
    assert!(
        !std::fs::exists(format!("{dir}/input")).expect("a look"),
        "sqlplus never ran"
    );

    let mut record = standing::target(&Oracle, entry("require"));
    record.insert("program".to_owned(), client.program.clone().into());
    let opened = Opened {
        target: record.clone(),
        ..Opened::default()
    };
    let input = Value::from("select 1 from dual");
    let decided = Oracle.decide(&record, &input, &Env::new());
    let done = Oracle
        .perform(&record, &decided, client.call_ctx(&secrets, &input, &opened))
        .await
        .expect("a run");
    assert_eq!(done.exit_code, Some(0), "{}", done.stderr);
    let sent = std::fs::read_to_string(format!("{dir}/input")).expect("the input");
    assert!(sent.contains("@//127.0.0.1:"), "{sent}");
    assert!(
        !sent.contains(&format!(":{port}/")),
        "not the port of the server: {sent}"
    );
}
